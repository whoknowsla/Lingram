//! Crash-safe replacement of the small JSON files this client owns.
//!
//! `accounts.json` and `settings.json` are rewritten on every change, and
//! both are read back with "unreadable means start over" semantics: a
//! truncated file silently costs the user their preferences, or the names and
//! active-account choice of every account. Writing a sibling temporary file
//! and renaming it over the target makes the replacement atomic, so a reader
//! only ever sees the whole of one version or the whole of the previous one.

use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Writes `contents` to `path`, replacing it atomically and durably. The
/// parent directory is created if needed. `path` must name a file: one with
/// no file name (`/`, a trailing `..`) is refused as `InvalidInput`, and a
/// bare name is written in the current directory.
///
/// `Err` means the old contents are still there, whole. `Ok` means the new
/// contents replaced them, and normally that they survive a power cut: the
/// file's bytes are synced before the rename, and the directory after it —
/// on ext4 and its kind the new entry is not on disk until its directory is
/// — along with the parent of every directory this call had to create,
/// whose own entries are no safer. A failure of those directory syncs comes
/// after the rename, when every reader already sees the new version, so it
/// is logged rather than returned: answering "not saved" for contents that
/// were saved is the worse lie, and a caller that undoes a refused change
/// would undo one that is in the file.
pub(crate) fn write_atomic(path: &Path, contents: &[u8]) -> io::Result<()> {
    let Some(file_name) = path.file_name() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the path names no file to write",
        ));
    };
    let directory = directory_of(path);
    let created = missing_directories(directory);
    crate::private_files::create_dir_all(directory)?;

    let (temporary, mut file) = create_temporary(directory, file_name)?;
    let write = (|| {
        file.write_all(contents)?;
        // The rename below only orders the directory entry; without this the
        // new name can become visible while its bytes are still in flight.
        file.sync_all()
    })();
    drop(file);
    if let Err(e) = write {
        discard(&temporary);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&temporary, path) {
        discard(&temporary);
        return Err(e);
    }
    sync_directory(directory);
    for created in &created {
        sync_directory(directory_of(created));
    }
    Ok(())
}

/// The directory `path` is in. A bare name's parent is `""` to `Path`,
/// which names no directory to create, sync or open; it is `.`.
fn directory_of(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

/// The directories on the way to `directory`, itself included, that do not
/// exist yet, deepest first: the ones `create_dir_all` is about to make.
fn missing_directories(directory: &Path) -> Vec<PathBuf> {
    directory
        .ancestors()
        .take_while(|ancestor| {
            !ancestor.as_os_str().is_empty() && std::fs::symlink_metadata(ancestor).is_err()
        })
        .map(Path::to_path_buf)
        .collect()
}

/// Puts a directory's entries on disk. Only ever after the rename, so a
/// failure is logged for the reason [`write_atomic`] gives, not returned.
fn sync_directory(directory: &Path) {
    if let Err(error) = std::fs::File::open(directory).and_then(|opened| opened.sync_all()) {
        tracing::warn!(
            directory = %directory.display(),
            %error,
            "a replaced file is in place, but its directory could not be synced to disk"
        );
    }
}

/// Removes the temporary file of a write that failed. One that cannot be
/// removed still holds what was being written — the registry's names and
/// phone numbers, say — so that is logged rather than dropped in silence.
fn discard(temporary: &Path) {
    match std::fs::remove_file(temporary) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => tracing::warn!(
            path = %temporary.display(),
            %error,
            "could not remove the temporary file of a failed write"
        ),
    }
}

/// How many names one write tries. Every name is new, so only a directory
/// where creation keeps answering `AlreadyExists` gets this far, and that is
/// an error to return, not a reason to loop forever.
const TEMPORARY_ATTEMPTS: usize = 16;

/// A fresh temporary sibling of the file `file_name` in `directory`,
/// created for this one write.
///
/// The name is unique per call — the process id and a counter — so two
/// writers in this process never share one, and it is built from the raw
/// file name, so two targets that are not UTF-8 do not share one either.
/// It is created exclusively and owner-only: `accounts.json` carries every
/// signed-in account's display name and phone number, and `rename` gives the
/// target the temporary file's mode.
///
/// A file already at a name is somebody else's — left by a crash in an
/// earlier run whose process id has come round again, or being written by a
/// process in another PID namespace that shares this directory and this id.
/// It is never opened, where its mode would have become the target's, and
/// never removed, which could pull a live writer's file from under it; the
/// next name is tried instead.
fn create_temporary(directory: &Path, file_name: &OsStr) -> io::Result<(PathBuf, std::fs::File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    create_temporary_counting(directory, file_name, &NEXT)
}

/// [`create_temporary`] with the counter passed in, so a test can know the
/// names it will try.
fn create_temporary_counting(
    directory: &Path,
    file_name: &OsStr,
    next: &AtomicU64,
) -> io::Result<(PathBuf, std::fs::File)> {
    let mut taken = None;
    for _ in 0..TEMPORARY_ATTEMPTS {
        let mut name = OsString::from(".");
        name.push(file_name);
        name.push(format!(
            ".{}.{}.tmp",
            std::process::id(),
            next.fetch_add(1, Ordering::Relaxed)
        ));
        let temporary = directory.join(name);
        match crate::private_files::create_new_file(&temporary) {
            Ok(file) => return Ok((temporary, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => taken = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(taken.unwrap_or_else(|| io::Error::from(io::ErrorKind::AlreadyExists)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_a_file_leaves_no_temporary_behind() {
        let dir = std::env::temp_dir().join(format!("lingram-persist-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let path = dir.join("settings.json");

        write_atomic(&path, b"{\"a\":1}").expect("first write");
        write_atomic(&path, b"{\"a\":2}").expect("replacement");

        assert_eq!(std::fs::read_to_string(&path).expect("read"), "{\"a\":2}");
        assert!(
            crate::private_files::is_private(&std::fs::metadata(&path).expect("stat")),
            "the registry and the settings file are owner-only"
        );
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .expect("dir")
            .flatten()
            .map(|e| e.file_name())
            .filter(|name| name != "settings.json")
            .collect();
        assert!(leftovers.is_empty(), "left {leftovers:?} behind");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Two writers of one file in one process each get a temporary file of
    /// their own; whichever renames last wins whole, never a mixture.
    #[test]
    fn concurrent_writers_never_share_a_temporary_file() {
        let dir = std::env::temp_dir().join(format!("lingram-persist-race-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let path = dir.join("accounts.json");
        let writers: Vec<_> = (0..8u8)
            .map(|n| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let contents = vec![b'a' + n; 64 * 1024];
                    for _ in 0..20 {
                        write_atomic(&path, &contents).expect("write");
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().expect("writer");
        }
        let written = std::fs::read(&path).expect("read");
        assert_eq!(written.len(), 64 * 1024);
        assert!(written.iter().all(|b| *b == written[0]), "a mixed file");
        let leftovers = std::fs::read_dir(&dir).expect("dir").count();
        assert_eq!(leftovers, 1, "temporary files were left behind");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A wide file sitting at a temporary name is never what the target
    /// inherits its mode from — and never removed either, since it may be
    /// another writer's, still being written.
    #[test]
    fn a_file_at_a_temporary_name_is_neither_reused_nor_removed() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("lingram-persist-stale-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("dir");
        let stale = dir.join(format!(".settings.json.{}.0.tmp", std::process::id()));
        std::fs::write(&stale, b"somebody else's").expect("leftover");
        std::fs::set_permissions(&stale, std::fs::Permissions::from_mode(0o666)).expect("chmod");

        let counter = AtomicU64::new(0);
        let (fresh, file) = create_temporary_counting(&dir, OsStr::new("settings.json"), &counter)
            .expect("temporary");
        assert_ne!(stale, fresh);
        assert_eq!(
            std::fs::read(&stale).expect("still there"),
            b"somebody else's",
            "the other file was touched"
        );
        let mode = file.metadata().expect("stat").permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{mode:o}");
        assert_eq!(
            file.metadata().expect("stat").len(),
            0,
            "the other file was reused"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A directory where every name is taken is an error after a bounded
    /// number of tries, not a loop that never ends.
    #[test]
    fn running_out_of_temporary_names_is_an_error() {
        let dir =
            std::env::temp_dir().join(format!("lingram-persist-taken-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("dir");
        for n in 0..TEMPORARY_ATTEMPTS {
            let taken = dir.join(format!(".accounts.json.{}.{n}.tmp", std::process::id()));
            // A directory, which not even a remove_file could clear.
            std::fs::create_dir(&taken).expect("taken");
        }
        let counter = AtomicU64::new(0);
        let refused = create_temporary_counting(&dir, OsStr::new("accounts.json"), &counter)
            .expect_err("every name was taken");
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(
            std::fs::read_dir(&dir).expect("dir").count(),
            TEMPORARY_ATTEMPTS,
            "something was created after all"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A path that names no file is refused before anything is written; a
    /// bare name lives in the current directory, not in `""`.
    #[test]
    fn a_path_without_a_file_name_is_refused() {
        for path in ["/", "settings/.."] {
            let refused = write_atomic(Path::new(path), b"{}").expect_err(path);
            assert_eq!(refused.kind(), io::ErrorKind::InvalidInput, "{path}");
        }
        assert_eq!(directory_of(Path::new("settings.json")), Path::new("."));
        assert_eq!(
            directory_of(Path::new("/data/settings.json")),
            Path::new("/data")
        );
    }

    /// The directories a write has to create are known before it creates
    /// them, so their own entries can be synced too.
    #[test]
    fn the_directories_a_write_creates_are_known() {
        let dir =
            std::env::temp_dir().join(format!("lingram-persist-created-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("dir");
        assert_eq!(
            missing_directories(&dir.join("a/b")),
            vec![dir.join("a/b"), dir.join("a")]
        );
        assert!(missing_directories(&dir).is_empty());

        write_atomic(&dir.join("a/b/settings.json"), b"{}").expect("write");
        assert_eq!(
            std::fs::read(dir.join("a/b/settings.json")).expect("read"),
            b"{}"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}

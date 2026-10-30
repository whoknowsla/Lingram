//! Crash-safe replacement of the small JSON files this client owns.
//!
//! `accounts.json` and `settings.json` are rewritten on every change, and
//! both are read back with "unreadable means start over" semantics: a
//! truncated file silently costs the user their preferences, or the names and
//! active-account choice of every account. Writing a sibling temporary file
//! and renaming it over the target makes the replacement atomic, so a reader
//! only ever sees the whole of one version or the whole of the previous one.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Writes `contents` to `path`, replacing it atomically and durably. The
/// parent directory is created if needed.
///
/// `Ok` means the new contents survive a power cut: the file's bytes are
/// synced before the rename, and the directory after it, since on ext4 and
/// its kind the new entry is not on disk until its directory is. Without
/// the second sync the old version could come back after a crash that
/// happened after "saved".
pub(crate) fn write_atomic(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let directory = path.parent().unwrap_or_else(|| Path::new("."));
    crate::private_files::create_dir_all(directory)?;

    let (temporary, mut file) = create_temporary(directory, path)?;
    let write = (|| {
        file.write_all(contents)?;
        // The rename below only orders the directory entry; without this the
        // new name can become visible while its bytes are still in flight.
        file.sync_all()
    })();
    drop(file);
    if let Err(e) = write {
        let _ = std::fs::remove_file(&temporary);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(e);
    }
    std::fs::File::open(directory)?.sync_all()
}

/// A fresh temporary sibling of `path`, created for this one write.
///
/// The name is unique per call — the process id and a counter — so two
/// writers in this process never share one, and it is built from the raw
/// file name, so two targets that are not UTF-8 do not share one either.
/// It is created exclusively and owner-only: `accounts.json` carries every
/// signed-in account's display name and phone number, and `rename` gives the
/// target the temporary file's mode. A file already at that name — left by
/// a crash in an earlier run whose process id has come round again — is
/// never written into, where its mode would have become the target's; it is
/// removed and the name taken fresh.
fn create_temporary(directory: &Path, path: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    create_temporary_counting(directory, path, &NEXT)
}

/// [`create_temporary`] with the counter passed in, so a test can know the
/// names it will try.
fn create_temporary_counting(
    directory: &Path,
    path: &Path,
    next: &AtomicU64,
) -> std::io::Result<(PathBuf, std::fs::File)> {
    let base = path
        .file_name()
        .map(OsString::from)
        .unwrap_or_else(|| OsString::from("file"));
    loop {
        let mut name = OsString::from(".");
        name.push(&base);
        name.push(format!(
            ".{}.{}.tmp",
            std::process::id(),
            next.fetch_add(1, Ordering::Relaxed)
        ));
        let temporary = directory.join(name);
        match crate::private_files::create_new_file(&temporary) {
            Ok(file) => return Ok((temporary, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                // A leftover. The counter has moved on, so the next name is
                // new even if this one cannot be removed.
                let _ = std::fs::remove_file(&temporary);
            }
            Err(e) => return Err(e),
        }
    }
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
    /// inherits its mode from.
    #[test]
    fn a_leftover_temporary_file_is_not_reused() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("lingram-persist-stale-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("settings.json");
        let stale = dir.join(format!(".settings.json.{}.0.tmp", std::process::id()));
        std::fs::write(&stale, b"left by a crash").expect("leftover");
        std::fs::set_permissions(&stale, std::fs::Permissions::from_mode(0o666)).expect("chmod");

        let counter = AtomicU64::new(0);
        let (fresh, file) = create_temporary_counting(&dir, &path, &counter).expect("temporary");
        assert_ne!(stale, fresh);
        assert!(!stale.exists(), "the leftover was not cleared");
        let mode = file.metadata().expect("stat").permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{mode:o}");
        assert_eq!(
            file.metadata().expect("stat").len(),
            0,
            "the leftover was reused"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}

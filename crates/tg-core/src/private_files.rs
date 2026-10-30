//! Filesystem creation with this application's own permissions.
//!
//! Everything Lingram writes under the data and cache directories is about
//! one person's Telegram account: the registry names them and carries their
//! phone number, the settings name their devices, and a voice recording is
//! the user's own voice. `std::fs` creates directories `0777 & ~umask` and
//! files `0666 & ~umask`, which on a Debian/Ubuntu default (`umask 022`,
//! home mode `0755`) is world-readable. The umask is the wrong control here
//! anyway: it is a per-process default the user may have widened for other
//! reasons, and the modes below are a property of the data, not of the
//! session that happened to write it.
//!
//! Linux-only, like the rest of this client.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

/// Directory mode for anything Lingram owns: the owner alone.
pub const DIR_MODE: u32 = 0o700;
/// File mode for anything Lingram writes: the owner alone.
pub const FILE_MODE: u32 = 0o600;

/// `create_dir_all` with mode `0700` on every component this call creates.
///
/// A component that already exists keeps the mode it has — widening or
/// narrowing an existing directory is not this function's business, and the
/// home directory is one of the components walked here.
pub fn create_dir_all(path: &Path) -> io::Result<()> {
    match DirBuilder::new()
        .recursive(true)
        .mode(DIR_MODE)
        .create(path)
    {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

/// Makes `path` a directory only its owner can enter: created `0700` when it
/// is missing, narrowed to `0700` when it exists with more.
///
/// For a directory that holds credentials — an account's TDLib database,
/// whose binlog carries the MTProto authorization key. TDLib creates its
/// files there `0640` and the directory itself `0750` (`TdDb.cpp`), so the
/// directory's mode is all that keeps them from other users, and one left
/// wider by an older version or by TDLib is narrowed rather than trusted. A
/// directory somebody else owns is refused: its owner decides who reads it.
pub fn ensure_private_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    create_dir_all(path)?;
    let meta = std::fs::metadata(path)?;
    if !meta.is_dir() {
        return Err(io::Error::from(io::ErrorKind::NotADirectory));
    }
    // SAFETY: `getuid` is always successful and touches no memory.
    if meta.uid() != unsafe { libc::getuid() } {
        return Err(io::Error::from(io::ErrorKind::PermissionDenied));
    }
    if meta.mode() & 0o077 != 0 {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(DIR_MODE))?;
    }
    Ok(())
}

/// Creates or truncates a file that only its owner can read.
///
/// `mode` applies to a file this call creates; an existing file keeps its
/// own, so [`restrict`] follows where a pre-existing file must be narrowed.
pub fn create_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(FILE_MODE)
        .open(path)
}

/// Narrows an existing file to `0600`.
///
/// For files another library creates on Lingram's behalf — GStreamer's
/// `filesink` has no mode property — where the only opportunity is after the
/// fact.
pub fn restrict(path: &Path) -> io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(FILE_MODE))
}

/// Whether `path` is owned by the current user and not writable by anyone
/// else — the test a configuration file has to pass before its contents are
/// trusted.
///
/// A file someone else owns, or that their group can rewrite, is their
/// choice of credentials, not the user's.
pub fn is_privately_owned(path: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(path)?;
    // SAFETY: `getuid` is always successful and touches no memory.
    let uid = unsafe { libc::getuid() };
    Ok(meta.uid() == uid && meta.mode() & 0o022 == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("lingram-private-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        dir
    }

    #[test]
    fn created_directories_are_owner_only() {
        let dir = scratch("dirs");
        create_dir_all(&dir.join("a/b")).expect("create");
        for path in [dir.join("a"), dir.join("a/b")] {
            let mode = std::fs::metadata(&path).expect("stat").permissions().mode();
            assert_eq!(mode & 0o777, DIR_MODE, "{} is {mode:o}", path.display());
        }
        // Recursion over a path that already exists is not an error.
        create_dir_all(&dir.join("a/b")).expect("idempotent");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_credentials_directory_is_created_or_narrowed_to_its_owner() {
        let dir = scratch("credentials");
        let fresh = dir.join("1");
        ensure_private_dir(&fresh).expect("create");
        let mode = std::fs::metadata(&fresh)
            .expect("stat")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, DIR_MODE, "{mode:o}");

        // What TDLib makes when it gets there first.
        let wide = dir.join("2");
        std::fs::create_dir_all(&wide).expect("create");
        std::fs::set_permissions(&wide, std::fs::Permissions::from_mode(0o750)).expect("chmod");
        ensure_private_dir(&wide).expect("narrow");
        let mode = std::fs::metadata(&wide).expect("stat").permissions().mode();
        assert_eq!(mode & 0o777, DIR_MODE, "{mode:o}");

        let file = dir.join("file");
        drop(create_file(&file).expect("create file"));
        assert!(ensure_private_dir(&file).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn created_files_are_owner_only() {
        let dir = scratch("files");
        create_dir_all(&dir).expect("create");
        let path = dir.join("secret.json");
        drop(create_file(&path).expect("create file"));
        let mode = std::fs::metadata(&path).expect("stat").permissions().mode();
        assert_eq!(mode & 0o777, FILE_MODE, "{mode:o}");
        assert!(is_privately_owned(&path).expect("stat"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_group_writable_file_is_not_private() {
        let dir = scratch("group");
        create_dir_all(&dir).expect("create");
        let path = dir.join("env");
        drop(create_file(&path).expect("create file"));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o664)).expect("chmod");
        assert!(!is_privately_owned(&path).expect("stat"));
        restrict(&path).expect("restrict");
        assert!(is_privately_owned(&path).expect("stat"));
        std::fs::remove_dir_all(&dir).ok();
    }
}

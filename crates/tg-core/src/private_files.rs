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

use std::fs::{DirBuilder, File, Metadata, OpenOptions, Permissions};
use std::io::{self, Read};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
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
///
/// An existing *directory* is success, races included: std's recursive
/// create already answers that with `Ok`. `AlreadyExists` therefore means
/// something that is not a directory is in the way — a file, or a dangling
/// symlink — and it is returned as the error it is. Reading it as success
/// told callers a directory existed that did not, and they failed later
/// with a stranger error creating something inside it.
pub fn create_dir_all(path: &Path) -> io::Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(DIR_MODE)
        .create(path)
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
/// The mode is set on the open handle as well as at creation, so a file that
/// was already there — written world-readable by an older version, say — is
/// narrowed before the caller writes a byte into it, and the inode narrowed
/// is the one opened, not whatever the path names a moment later.
pub fn create_file(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(FILE_MODE)
        .open(path)?;
    file.set_permissions(Permissions::from_mode(FILE_MODE))?;
    Ok(file)
}

/// Creates a file that did not exist, owner-only, or fails with
/// `AlreadyExists`.
///
/// `O_EXCL`, so nothing already at `path` is ever opened: not a file left
/// by someone else, not a symlink — dangling or not — to somewhere this
/// would otherwise write through. The mode is set on the handle too, so the
/// umask cannot make it anything but `0600`.
pub fn create_new_file(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(FILE_MODE)
        .open(path)?;
    file.set_permissions(Permissions::from_mode(FILE_MODE))?;
    Ok(file)
}

/// Narrows an existing file to `0600`.
///
/// For files another library creates on Lingram's behalf — GStreamer's
/// `filesink` has no mode property — where the only opportunity is after the
/// fact.
pub fn restrict(path: &Path) -> io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(FILE_MODE))
}

/// Whether a file is a regular file owned by the current user and not
/// writable by anyone else — the test a configuration file has to pass
/// before its contents are trusted.
///
/// A file someone else owns, or that their group can rewrite, is their
/// choice of credentials, not the user's. Takes the metadata of a file
/// already open — see [`read_private`] — never of a path, which could name
/// a different file by the time it is read.
pub fn is_private(meta: &Metadata) -> bool {
    // SAFETY: `getuid` is always successful and touches no memory.
    let uid = unsafe { libc::getuid() };
    meta.is_file() && meta.uid() == uid && meta.mode() & 0o022 == 0
}

/// Reads a file if, and only if, the file actually opened passes
/// [`is_private`]; `Ok(None)` when it is there and does not.
///
/// One open, and the check and the read both go through it. Checking the
/// path and then opening it again by name let anyone able to write the
/// directory swap the file in between — a check of one file and a read of
/// another. `O_NONBLOCK` keeps a FIFO planted at the path from hanging the
/// open; it is then refused for not being a regular file.
///
/// A symlink is followed: dotfile managers link configuration into place,
/// and what is trusted is the file reached, whose owner and mode are what is
/// checked. The directory is not checked: whoever can write it can only put
/// a file there that they own — refused — or rearrange files the user
/// already owns.
pub fn read_private(path: &Path) -> io::Result<Option<String>> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(path)?;
    if !is_private(&file.metadata()?) {
        return Ok(None);
    }
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok(Some(text))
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

    fn private(path: &Path) -> bool {
        is_private(&std::fs::metadata(path).expect("stat"))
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
        assert!(private(&path));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_group_writable_file_is_not_private() {
        let dir = scratch("group");
        create_dir_all(&dir).expect("create");
        let path = dir.join("env");
        drop(create_file(&path).expect("create file"));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o664)).expect("chmod");
        assert!(!private(&path));
        assert_eq!(read_private(&path).expect("read"), None);
        restrict(&path).expect("restrict");
        assert!(private(&path));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A file that was already there, wider than it should be, is narrowed
    /// before anything is written into it.
    #[test]
    fn opening_an_existing_file_narrows_it() {
        let dir = scratch("narrow");
        create_dir_all(&dir).expect("create");
        let path = dir.join("accounts.json");
        std::fs::write(&path, "old").expect("write");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        drop(create_file(&path).expect("reopen"));
        let mode = std::fs::metadata(&path).expect("stat").permissions().mode();
        assert_eq!(mode & 0o777, FILE_MODE, "{mode:o}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A file where the directory should be is an error, not a directory.
    #[test]
    fn a_file_in_the_way_of_a_directory_is_an_error() {
        let dir = scratch("in-the-way");
        create_dir_all(&dir).expect("create");
        let path = dir.join("lingram");
        std::fs::write(&path, "").expect("write");
        let refused = create_dir_all(&path).expect_err("a file is not a directory");
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Exclusive creation opens nothing that is already there — least of
    /// all through a symlink, dangling or not.
    #[test]
    fn exclusive_creation_never_writes_through_a_link() {
        let dir = scratch("exclusive");
        create_dir_all(&dir).expect("create");
        let target = dir.join("target");
        let link = dir.join(".env");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        let refused = create_new_file(&link).expect_err("a link is something");
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert!(!target.exists(), "the link's target was created");

        let fresh = dir.join("fresh");
        drop(create_new_file(&fresh).expect("create"));
        assert!(private(&fresh));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The check and the read are of one file; a FIFO does not hang it.
    #[test]
    fn only_a_private_regular_file_is_read() {
        let dir = scratch("read");
        create_dir_all(&dir).expect("create");
        let path = dir.join(".env");
        let mut file = create_new_file(&path).expect("create");
        std::io::Write::write_all(&mut file, b"KEY=1").expect("write");
        assert_eq!(read_private(&path).expect("read").as_deref(), Some("KEY=1"));

        let fifo = dir.join("fifo");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).expect("path");
        // SAFETY: `name` is a valid NUL-terminated path for the call's
        // duration.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert_eq!(read_private(&fifo).expect("open"), None);
        std::fs::remove_dir_all(&dir).ok();
    }
}

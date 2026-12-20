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
///
/// The directory is opened once (`O_DIRECTORY`), and its owner and mode are
/// read and narrowed through that handle, so the directory narrowed is the
/// one checked, not whatever the path names a moment later. A symlink at
/// `path` is followed, as [`read_private`] follows one: the directory it
/// reaches is the one checked, and narrowing it is all that is ever done.
pub fn ensure_private_dir(path: &Path) -> io::Result<()> {
    create_dir_all(path)?;
    // Anything but a directory — one swapped in since — fails this open.
    let directory = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY)
        .open(path)?;
    let meta = directory.metadata()?;
    // SAFETY: `getuid` is always successful and touches no memory.
    if meta.uid() != unsafe { libc::getuid() } {
        return Err(io::Error::from(io::ErrorKind::PermissionDenied));
    }
    if meta.mode() & 0o077 != 0 {
        directory.set_permissions(Permissions::from_mode(DIR_MODE))?;
    }
    Ok(())
}

/// Creates or truncates a file that only its owner can read.
///
/// The mode is set on the open handle as well as at creation, so a file that
/// was already there — written world-readable by an older version, say — is
/// narrowed before the caller writes a byte into it, and the inode narrowed
/// is the one opened, not whatever the path names a moment later.
///
/// A symlink at `path` is refused (`O_NOFOLLOW`), not written through: the
/// truncation happens at the open, before anything could look at where the
/// link leads.
pub fn create_file(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(FILE_MODE)
        .custom_flags(libc::O_NOFOLLOW)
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
/// fact. Until then the file has whatever mode the umask gave it, so such a
/// file belongs in a directory only the user can enter
/// ([`ensure_private_dir`]): while it is being written, the directory is
/// what keeps it from everybody else.
///
/// The file is opened without following a symlink and narrowed through that
/// handle, so what is narrowed is the file at `path` — not whatever a link
/// planted there points at, nor a file swapped in after a check.
pub fn restrict(path: &Path) -> io::Result<()> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(path)?;
    file.set_permissions(Permissions::from_mode(FILE_MODE))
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
///
/// At most [`MAX_PRIVATE_READ`] bytes: a configuration file is a few lines,
/// and one larger than that — grown by mistake, or sparse — is an
/// `InvalidData` error rather than the whole of it read into memory.
/// `O_NONBLOCK` stays set on the handle, which a regular file — the only
/// kind read — ignores.
pub fn read_private(path: &Path) -> io::Result<Option<String>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(path)?;
    let meta = file.metadata()?;
    if !is_private(&meta) {
        return Ok(None);
    }
    let too_large = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("larger than the {MAX_PRIVATE_READ} bytes a configuration file may be"),
        )
    };
    if meta.len() > MAX_PRIVATE_READ {
        return Err(too_large());
    }
    let mut text = String::with_capacity(meta.len() as usize);
    // Bounded again while reading: the file can grow after the check.
    file.take(MAX_PRIVATE_READ + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_PRIVATE_READ {
        return Err(too_large());
    }
    Ok(Some(text))
}

/// The most [`read_private`] reads: a megabyte, thousands of times what a
/// `.env` holds.
pub const MAX_PRIVATE_READ: u64 = 1024 * 1024;

/// A test's own scratch directory, which nobody else can have prepared: a
/// random name in the shared temporary directory, created exclusively and
/// owner-only. A directory or link another user planted there makes the test
/// fail rather than take its writes, which a name built from the process id
/// could not promise: anyone can guess that name and create it first.
/// Removed when dropped, however the test ends — a failed assertion
/// included, which unwinds past any cleanup written after it.
///
/// For tests only: this crate's, and other crates' through the
/// `test-support` feature, which no build enables.
#[cfg(any(test, feature = "test-support"))]
pub struct Scratch(std::path::PathBuf);

#[cfg(any(test, feature = "test-support"))]
impl Scratch {
    /// `tag` goes into the name, so a directory a killed run left behind
    /// says which test it was.
    pub fn new(tag: &str) -> Scratch {
        let mut random = [0u8; 8];
        getrandom::fill(&mut random).expect("random bytes for a scratch name");
        let name: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let path = std::env::temp_dir().join(format!("lingram-{tag}-{name}"));
        DirBuilder::new()
            .mode(DIR_MODE)
            .create(&path)
            .expect("a fresh scratch directory");
        Scratch(path)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl std::ops::Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

#[cfg(any(test, feature = "test-support"))]
impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> Scratch {
        Scratch::new(&format!("private-{tag}"))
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
    }

    #[test]
    fn created_files_are_owner_only() {
        let dir = scratch("files");
        let path = dir.join("secret.json");
        drop(create_file(&path).expect("create file"));
        let mode = std::fs::metadata(&path).expect("stat").permissions().mode();
        assert_eq!(mode & 0o777, FILE_MODE, "{mode:o}");
        assert!(private(&path));
    }

    #[test]
    fn a_group_writable_file_is_not_private() {
        let dir = scratch("group");
        let path = dir.join("env");
        drop(create_file(&path).expect("create file"));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o664)).expect("chmod");
        assert!(!private(&path));
        assert_eq!(read_private(&path).expect("read"), None);
        restrict(&path).expect("restrict");
        assert!(private(&path));
    }

    /// A file that was already there, wider than it should be, is narrowed
    /// before anything is written into it.
    #[test]
    fn opening_an_existing_file_narrows_it() {
        let dir = scratch("narrow");
        let path = dir.join("accounts.json");
        std::fs::write(&path, "old").expect("write");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        drop(create_file(&path).expect("reopen"));
        let mode = std::fs::metadata(&path).expect("stat").permissions().mode();
        assert_eq!(mode & 0o777, FILE_MODE, "{mode:o}");
    }

    /// A file where the directory should be is an error, not a directory.
    #[test]
    fn a_file_in_the_way_of_a_directory_is_an_error() {
        let dir = scratch("in-the-way");
        let path = dir.join("lingram");
        std::fs::write(&path, "").expect("write");
        let refused = create_dir_all(&path).expect_err("a file is not a directory");
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
    }

    /// Exclusive creation opens nothing that is already there — least of
    /// all through a symlink, dangling or not.
    #[test]
    fn exclusive_creation_never_writes_through_a_link() {
        let dir = scratch("exclusive");
        let target = dir.join("target");
        let link = dir.join(".env");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        let refused = create_new_file(&link).expect_err("a link is something");
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert!(!target.exists(), "the link's target was created");

        let fresh = dir.join("fresh");
        drop(create_new_file(&fresh).expect("create"));
        assert!(private(&fresh));
    }

    /// The check and the read are of one file; a FIFO does not hang it.
    #[test]
    fn only_a_private_regular_file_is_read() {
        let dir = scratch("read");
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
    }

    /// A file far larger than any configuration — here a sparse one — is an
    /// error, not read into memory whole.
    #[test]
    fn an_oversized_private_file_is_refused() {
        let dir = scratch("oversized");
        let path = dir.join(".env");
        let file = create_new_file(&path).expect("create");
        file.set_len(MAX_PRIVATE_READ + 1).expect("grow");
        let refused = read_private(&path).expect_err("too large");
        assert_eq!(refused.kind(), io::ErrorKind::InvalidData);

        file.set_len(0).expect("shrink");
        std::io::Write::write_all(&mut &file, b"API_ID=1").expect("write");
        assert_eq!(
            read_private(&path).expect("read").as_deref(),
            Some("API_ID=1")
        );
    }

    /// The cap is a megabyte, and a file of exactly that size is read
    /// whole: refused past it, never cut short at it.
    #[test]
    fn a_private_file_of_exactly_the_cap_is_read_whole() {
        assert_eq!(MAX_PRIVATE_READ, 1 << 20);
        let dir = scratch("at-cap");
        let path = dir.join(".env");
        let file = create_new_file(&path).expect("create");
        file.set_len(MAX_PRIVATE_READ).expect("grow");
        let read = read_private(&path).expect("read").expect("private");
        assert_eq!(read.len() as u64, MAX_PRIVATE_READ);
    }

    /// What is narrowed is the file at the path: a link planted there is
    /// refused, not followed to narrow whatever it points at, and a FIFO
    /// does not hang the open.
    #[test]
    fn restrict_narrows_the_file_at_the_path_and_nothing_it_points_at() {
        let dir = scratch("restrict");
        let target = dir.join("target");
        std::fs::write(&target, "x").expect("write");
        std::fs::set_permissions(&target, Permissions::from_mode(0o644)).expect("chmod");
        let link = dir.join("link");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        assert!(restrict(&link).is_err(), "a link is not followed");
        let mode = std::fs::metadata(&target).expect("stat").mode() & 0o777;
        assert_eq!(mode, 0o644, "the file a link points at is left alone");

        restrict(&target).expect("narrowed");
        let mode = std::fs::metadata(&target).expect("stat").mode() & 0o777;
        assert_eq!(mode, FILE_MODE);

        let fifo = dir.join("fifo");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).expect("path");
        // SAFETY: a valid NUL-terminated path; mkfifo touches nothing else.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o644) }, 0);
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || done.send(restrict(&fifo).is_ok()));
        assert_eq!(
            finished.recv_timeout(std::time::Duration::from_secs(5)),
            Ok(true),
            "a FIFO with no writer did not hang the open"
        );
    }

    #[test]
    fn a_scratch_directory_is_gone_once_dropped() {
        let dir = Scratch::new("dropped");
        let path = dir.as_ref().to_path_buf();
        std::fs::write(path.join("file"), "x").expect("write");
        drop(dir);
        assert!(!path.exists());
    }

    /// Neither creating nor narrowing goes through a link planted at the
    /// path: the file it points at is not truncated and keeps its mode.
    #[test]
    fn a_link_at_the_path_is_neither_truncated_nor_narrowed_through() {
        let dir = scratch("links");
        let target = dir.join("elsewhere");
        std::fs::write(&target, "keep").expect("write");
        std::fs::set_permissions(&target, Permissions::from_mode(0o644)).expect("chmod");
        let link = dir.join("recording.ogg");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");

        assert!(create_file(&link).is_err(), "created through a link");
        assert!(restrict(&link).is_err(), "narrowed through a link");
        assert_eq!(std::fs::read_to_string(&target).expect("read"), "keep");
        let mode = std::fs::metadata(&target)
            .expect("stat")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o644, "{mode:o}");

        // The file itself, written wide by another library, is narrowed.
        let recording = dir.join("voice.ogg");
        std::fs::write(&recording, "ogg").expect("write");
        std::fs::set_permissions(&recording, Permissions::from_mode(0o644)).expect("chmod");
        restrict(&recording).expect("restrict");
        let mode = std::fs::metadata(&recording)
            .expect("stat")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, FILE_MODE, "{mode:o}");
    }

    /// The directory reached through a link is the one checked and
    /// narrowed, and a file is never taken for a directory.
    #[test]
    fn a_private_directory_is_narrowed_through_one_handle() {
        let dir = scratch("handle");
        let real = dir.join("real");
        std::fs::create_dir(&real).expect("create");
        std::fs::set_permissions(&real, Permissions::from_mode(0o755)).expect("chmod");
        let link = dir.join("linked");
        std::os::unix::fs::symlink(&real, &link).expect("symlink");
        ensure_private_dir(&link).expect("narrow");
        let mode = std::fs::metadata(&real).expect("stat").permissions().mode();
        assert_eq!(mode & 0o777, DIR_MODE, "{mode:o}");

        let file = dir.join("file");
        std::fs::write(&file, "").expect("write");
        let file_link = dir.join("file-link");
        std::os::unix::fs::symlink(&file, &file_link).expect("symlink");
        assert!(ensure_private_dir(&file_link).is_err());
    }
}

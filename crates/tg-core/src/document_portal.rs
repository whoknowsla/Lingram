//! Where a file the document portal hands Lingram really is.
//!
//! Inside a Flatpak, a file chosen in the file chooser somewhere the sandbox
//! cannot see arrives under the document portal's own mount,
//! `/run/user/1000/doc/<id>/<name>`: a path that exists only for the
//! sandbox and means nothing to the person who chose the folder. Lingram
//! reads out where a saved file went, since that announcement is the only
//! account of it a screen-reader user gets, so it asks the portal for the
//! host path (`GetHostPaths`) and names that instead (invariant 185).
//!
//! These are the pure halves of that: recognising a portal path, and
//! turning the portal's answer into the path to name. The D-Bus call is
//! `tg-gtk`'s.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

/// Flatpak's fixed mount of the document portal, beside the one under the
/// user's runtime directory.
const FLATPAK_MOUNT: &str = "/run/flatpak/doc";

/// A path inside the document portal's mount.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    /// The portal's identifier for the exported file or folder.
    pub id: String,
    /// What follows the identifier: the file's own name for an exported
    /// file, the path inside it for an exported folder.
    pub within: PathBuf,
}

/// The portal document `path` lies in, or `None` when it is an ordinary
/// path. `runtime_dir` is the user's runtime directory
/// (`XDG_RUNTIME_DIR`), whose `doc` is where the portal is mounted.
pub fn parse(path: &Path, runtime_dir: Option<&Path>) -> Option<Document> {
    let mounts = runtime_dir
        .map(|dir| dir.join("doc"))
        .into_iter()
        .chain([PathBuf::from(FLATPAK_MOUNT)]);
    for mount in mounts {
        let Ok(rest) = path.strip_prefix(&mount) else {
            continue;
        };
        let mut components = rest.components();
        let Some(Component::Normal(id)) = components.next() else {
            return None;
        };
        let within: PathBuf = components.as_path().to_owned();
        // A name after the identifier, and nothing that climbs out of it.
        if within.as_os_str().is_empty()
            || !within
                .components()
                .all(|component| matches!(component, Component::Normal(_)))
        {
            return None;
        }
        return Some(Document {
            id: id.to_str()?.to_owned(),
            within,
        });
    }
    None
}

/// The path to name for `document`, given the host path the portal
/// reported for its identifier: GetHostPaths answers with a byte string,
/// terminated by a NUL.
///
/// An exported file appears alone under its identifier, by its own name,
/// and its host path is the file itself; an exported folder's host path is
/// the folder, and the rest of the path is inside it. A file the save
/// dialog created is always the first kind. `None` when the answer is not
/// an absolute path.
pub fn host_path(document: &Document, reported: &[u8]) -> Option<PathBuf> {
    let bytes = reported.strip_suffix(&[0]).unwrap_or(reported);
    if bytes.is_empty() || bytes.contains(&0) {
        return None;
    }
    let host = Path::new(OsStr::from_bytes(bytes));
    if !host.is_absolute() {
        return None;
    }
    let single = document.within.components().count() == 1;
    if single && host.file_name() == Some(document.within.as_os_str()) {
        return Some(host.to_owned());
    }
    Some(host.join(&document.within))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runtime() -> Option<&'static Path> {
        Some(Path::new("/run/user/1000"))
    }

    #[test]
    fn a_path_under_the_runtime_directory_mount_is_a_document() {
        assert_eq!(
            parse(
                Path::new("/run/user/1000/doc/3f2a91c0/photo.jpg"),
                runtime()
            ),
            Some(Document {
                id: "3f2a91c0".into(),
                within: PathBuf::from("photo.jpg"),
            })
        );
    }

    #[test]
    fn a_path_under_the_flatpak_mount_is_a_document() {
        assert_eq!(
            parse(Path::new("/run/flatpak/doc/ab12/Music/song.ogg"), None),
            Some(Document {
                id: "ab12".into(),
                within: PathBuf::from("Music/song.ogg"),
            })
        );
    }

    #[test]
    fn an_ordinary_path_is_not_a_document() {
        assert_eq!(
            parse(Path::new("/home/user/Downloads/photo.jpg"), runtime()),
            None
        );
        assert_eq!(parse(Path::new("/run/user/1000/docs/a/b"), runtime()), None);
    }

    #[test]
    fn the_mount_or_an_identifier_alone_is_not_a_saved_file() {
        assert_eq!(parse(Path::new("/run/user/1000/doc"), runtime()), None);
        assert_eq!(parse(Path::new("/run/user/1000/doc/3f2a"), runtime()), None);
    }

    #[test]
    fn a_path_that_climbs_out_of_its_document_is_refused() {
        assert_eq!(
            parse(Path::new("/run/user/1000/doc/3f2a/../x"), runtime()),
            None
        );
    }

    #[test]
    fn an_exported_file_is_named_by_its_host_path() {
        let document = parse(Path::new("/run/user/1000/doc/3f2a/photo.jpg"), runtime()).unwrap();
        assert_eq!(
            host_path(&document, b"/home/user/Pictures/photo.jpg\0"),
            Some(PathBuf::from("/home/user/Pictures/photo.jpg"))
        );
    }

    #[test]
    fn a_file_inside_an_exported_folder_is_joined_to_it() {
        let document = parse(Path::new("/run/flatpak/doc/ab12/Music/song.ogg"), None).unwrap();
        assert_eq!(
            host_path(&document, b"/home/user/Shared\0"),
            Some(PathBuf::from("/home/user/Shared/Music/song.ogg"))
        );
        let document = parse(Path::new("/run/flatpak/doc/ab12/song.ogg"), None).unwrap();
        assert_eq!(
            host_path(&document, b"/home/user/Shared"),
            Some(PathBuf::from("/home/user/Shared/song.ogg"))
        );
    }

    #[test]
    fn an_answer_that_is_not_an_absolute_path_names_nothing() {
        let document = parse(Path::new("/run/user/1000/doc/3f2a/photo.jpg"), runtime()).unwrap();
        assert_eq!(host_path(&document, b""), None);
        assert_eq!(host_path(&document, b"\0"), None);
        assert_eq!(host_path(&document, b"photo.jpg\0"), None);
        assert_eq!(host_path(&document, b"/home/a\0b/photo.jpg\0"), None);
    }

    #[test]
    fn a_host_path_that_is_not_valid_utf8_is_kept_as_bytes() {
        let document = parse(Path::new("/run/user/1000/doc/3f2a/x"), runtime()).unwrap();
        let path = host_path(&document, b"/home/\xff/x\0").unwrap();
        assert_eq!(path.as_os_str().as_bytes(), b"/home/\xff/x");
    }
}

//! Crash-safe replacement of the small JSON files this client owns.
//!
//! `accounts.json` and `settings.json` are rewritten on every change, and
//! both are read back with "unreadable means start over" semantics: a
//! truncated file silently costs the user their preferences, or the names and
//! active-account choice of every account. Writing a sibling temporary file
//! and renaming it over the target makes the replacement atomic, so a reader
//! only ever sees the whole of one version or the whole of the previous one.

use std::io::Write;
use std::path::Path;

/// Writes `contents` to `path`, replacing it atomically. The parent directory
/// is created if needed.
pub(crate) fn write_atomic(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let directory = path.parent().unwrap_or_else(|| Path::new("."));
    crate::private_files::create_dir_all(directory)?;

    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let temporary = directory.join(format!(".{name}.{}.tmp", std::process::id()));

    let write = (|| {
        // Owner-only, and set at creation rather than after: `accounts.json`
        // carries every signed-in account's display name and phone number,
        // and the window between a `0644` create and a later `chmod` is a
        // window anybody on the machine can read it in. `rename` preserves
        // the temporary file's mode, so doing it here covers the target too.
        let mut file = crate::private_files::create_file(&temporary)?;
        file.write_all(contents)?;
        // The rename below only orders the directory entry; without this the
        // new name can become visible while its bytes are still in flight.
        file.sync_all()
    })();
    if let Err(e) = write {
        let _ = std::fs::remove_file(&temporary);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(e);
    }
    Ok(())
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
            crate::private_files::is_privately_owned(&path).expect("stat"),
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
}

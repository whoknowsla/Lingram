//! Files and directories this client creates are created owner-only, through
//! `tg_core::private_files` (AGENTS.md, Security). A plain `std::fs` call in
//! production code creates one with the umask's permissions, which on most
//! systems lets every other local user read it: a message database, a
//! download, a settings file. Nothing else stops such a call from coming
//! back, so this scans the workspace's production sources for one.

use std::path::{Path, PathBuf};

/// Calls that create a file or a directory.
const CREATING: &[&str] = &[
    "fs::write(",
    "fs::create_dir(",
    "fs::create_dir_all(",
    "fs::copy(",
    "File::create(",
    "File::create_new(",
    "File::options(",
    "OpenOptions::new(",
    "DirBuilder::new(",
];

/// Where a creating call is right, and why: (file, call, reason).
const ALLOWED: &[(&str, &str, &str)] = &[
    (
        "tg-core/src/private_files.rs",
        "",
        "the owner-only constructors themselves",
    ),
    (
        "tg-gtk/src/media.rs",
        "fs::copy(",
        "Save As writes where the user chose, as the user's own file",
    ),
];

#[test]
fn production_code_creates_files_only_through_private_files() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    for path in production_sources(&crates) {
        let relative = path
            .strip_prefix(&crates)
            .expect("below crates")
            .to_string_lossy()
            .replace('\\', "/");
        let text = std::fs::read_to_string(&path).expect("readable source");
        for (number, line) in production_lines(&text) {
            let code = line.split("//").next().unwrap_or_default();
            for call in CREATING.iter().filter(|call| code.contains(**call)) {
                let allowed = ALLOWED.iter().any(|(file, allowed_call, _)| {
                    relative == *file && (allowed_call.is_empty() || allowed_call == call)
                });
                if !allowed {
                    found.push(format!("{relative}:{number}: {}", line.trim()));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "files created without tg_core::private_files:\n{}",
        found.join("\n")
    );
}

/// The scan itself: it finds a creating call before a test module and after
/// one, and none inside a test module or a test-only item.
#[test]
fn the_scan_sees_production_code_and_not_tests() {
    let source = "\
fn save() {
    std::fs::write(path, data);
}
#[cfg(test)]
fn fixture() { std::fs::write(p, d); }
#[cfg(test)]
mod tests {
    fn t() {
        std::fs::write(p, format!(\"{d}\"));
    }
}
fn later() { std::fs::File::create(path); }
";
    let lines: Vec<(usize, &str)> = production_lines(source)
        .into_iter()
        .filter(|(_, line)| CREATING.iter().any(|call| line.contains(call)))
        .collect();
    assert_eq!(
        lines,
        [
            (2, "    std::fs::write(path, data);"),
            (12, "fn later() { std::fs::File::create(path); }"),
        ]
    );
}

/// A source file's lines, numbered from 1, without the items marked
/// `#[cfg(test)]`: each is skipped up to the end of its braces, or to its
/// `;` if it has none. Braces inside string and character literals are not
/// told apart, which the workspace's test modules do not need.
fn production_lines(text: &str) -> Vec<(usize, &str)> {
    let mut kept = Vec::new();
    let mut skipping = false;
    let mut depth = 0i32;
    let mut opened = false;
    for (index, line) in text.lines().enumerate() {
        if !skipping && line.trim_start().starts_with("#[cfg(test)]") {
            skipping = true;
            depth = 0;
            opened = false;
            continue;
        }
        if !skipping {
            kept.push((index + 1, line));
            continue;
        }
        for character in line.chars() {
            match character {
                '{' => {
                    depth += 1;
                    opened = true;
                }
                '}' => depth -= 1,
                _ => {}
            }
        }
        if (opened && depth <= 0) || (!opened && line.contains(';')) {
            skipping = false;
        }
    }
    kept
}

/// The `.rs` files under each crate's `src`, except files that are test
/// modules as a whole (`*tests.rs`, `test_support.rs`), which the parent
/// declares under `#[cfg(test)]`.
fn production_sources(crates: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![crates.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("readable directory") {
            let entry = entry.expect("directory entry");
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            // The entry's own type, so a link back up the tree is not
            // walked for ever.
            if entry.file_type().expect("file type").is_dir() {
                if name != "target" && !name.starts_with('.') {
                    stack.push(path);
                }
                continue;
            }
            let in_src = path
                .strip_prefix(crates)
                .is_ok_and(|below| below.components().any(|part| part.as_os_str() == "src"));
            let test_module = name.ends_with("tests.rs") || name == "test_support.rs";
            if in_src && name.ends_with(".rs") && !test_module {
                found.push(path);
            }
        }
    }
    assert!(
        found.len() > 50,
        "the scan found only {} sources",
        found.len()
    );
    found
}

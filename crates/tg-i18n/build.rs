//! Embeds every catalog under `locales/` into the binary.
//!
//! Each directory is one language, named by its code (`en`, `tr`); each
//! `.ftl` file in it is one area of the interface. Adding a language is
//! adding a directory: nothing here or in the code that asks for text has to
//! name it. English comes first because it is the fallback.

use std::fmt::Write as _;
use std::path::Path;

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
    // A directory here makes Cargo rescan everything under it, so a new
    // language or a new file is picked up without touching this script.
    println!("cargo:rerun-if-changed=locales");

    let mut languages: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for entry in std::fs::read_dir(&root).expect("crates/tg-i18n/locales is readable") {
        let entry = entry.expect("a locales entry is readable");
        if !entry.file_type().expect("file type").is_dir() {
            continue;
        }
        let code = entry.file_name().to_string_lossy().into_owned();
        let mut files = Vec::new();
        for file in std::fs::read_dir(entry.path()).expect("a language directory is readable") {
            let path = file.expect("a catalog entry is readable").path();
            if path.extension().is_some_and(|ext| ext == "ftl") {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                files.push((name, path.to_string_lossy().into_owned()));
            }
        }
        files.sort();
        languages.push((code, files));
    }
    languages.sort_by(|(a, _), (b, _)| (a != "en", a).cmp(&(b != "en", b)));
    assert!(
        languages.first().is_some_and(|(code, _)| code == "en"),
        "locales/en is the fallback and must exist"
    );

    let mut out = String::from("pub(crate) static SOURCES: &[(&str, &[(&str, &str)])] = &[\n");
    for (code, files) in &languages {
        writeln!(out, "    ({code:?}, &[").unwrap();
        for (name, path) in files {
            writeln!(out, "        ({name:?}, include_str!({path:?})),").unwrap();
        }
        out.push_str("    ]),\n");
    }
    out.push_str("];\n");

    let target = Path::new(&std::env::var("OUT_DIR").unwrap()).join("locales.rs");
    std::fs::write(target, out).expect("OUT_DIR is writable");
}

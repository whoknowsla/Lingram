//! Embeds every catalog under `locales/` into the binary.
//!
//! Each directory is one language, named by its code (`en`, `tr`); each
//! `.ftl` file in it is one area of the interface. Adding a language is
//! adding a directory: nothing here or in the code that asks for text has to
//! name it. English comes first because it is the fallback.
//!
//! Anything wrong with the tree stops the build here, with a message saying
//! what, rather than shipping a language that is not one or failing later
//! inside the generated code.

use std::fmt::Write as _;
use std::path::Path;

fn main() {
    // Read when the script runs, not baked in when it was compiled: Cargo
    // can reuse a compiled build script after the checkout has moved.
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let root = Path::new(&manifest).join("locales");
    // A directory here makes Cargo rescan everything under it, so a new
    // language or a new file is picked up without touching this script.
    println!("cargo:rerun-if-changed=locales");

    let mut languages: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for entry in std::fs::read_dir(&root).expect("crates/tg-i18n/locales is readable") {
        let path = entry.expect("a locales entry is readable").path();
        let code = utf8_file_name(&path);
        // Hidden entries belong to editors and tools, not to a language.
        // `is_dir` follows a symbolic link, so a linked language counts.
        if code.starts_with('.') || !path.is_dir() {
            continue;
        }
        check_code(&code);
        let mut files = Vec::new();
        for file in std::fs::read_dir(&path).expect("a language directory is readable") {
            let path = file.expect("a catalog entry is readable").path();
            // The same rules as for a language: hidden entries (an editor's
            // `.#home.ftl` lock, which is a dangling link, or a `.home.ftl`
            // backup) are not catalogs, and neither is a directory. `is_file`
            // follows a link, so a linked catalog counts.
            let hidden = path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with('.'));
            if hidden || !path.is_file() {
                continue;
            }
            let catalog = path.extension().is_some_and(|ext| ext == "ftl");
            // A `Home.FTL` would otherwise be left out without a word, and
            // its messages would be missing from the language.
            assert!(
                catalog
                    || !path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("ftl")),
                "{path:?}: a catalog's extension is `.ftl`, in lower case"
            );
            if !catalog {
                continue;
            }
            let name = utf8_file_name(&path);
            let path = path
                .to_str()
                .unwrap_or_else(|| panic!("catalog path {path:?} is not UTF-8"))
                .to_owned();
            files.push((name, path));
        }
        // A directory without catalogs would be offered in Settings as a
        // language and then show nothing but English.
        assert!(
            !files.is_empty(),
            "locales/{code} has no .ftl catalog: add its translation or remove the directory"
        );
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

    let out_dir = std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR");
    let target = Path::new(&out_dir).join("locales.rs");
    std::fs::write(target, out).expect("OUT_DIR is writable");
}

/// The last component of `path`, which the generated code quotes and so
/// must be UTF-8: a lossy copy would name a file that does not exist.
fn utf8_file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_else(|| panic!("{path:?} under locales/ is not UTF-8"))
        .to_owned()
}

/// A language directory is named by a bare ISO 639 code: two or three
/// lower-case letters. That is what `tg_i18n::supported` matches a locale
/// name against (`tr_TR.UTF-8` is `tr`) and what the catalog's plural and
/// number rules are chosen by, so a regional name such as `pt-BR` could
/// never be selected, and one that is not a language at all would get the
/// rules of none.
fn check_code(code: &str) {
    assert!(
        (2..=3).contains(&code.len()) && code.bytes().all(|byte| byte.is_ascii_lowercase()),
        "locales/{code} is not named by a bare language code such as `de` or `pt`; \
         a regional catalog needs tg_i18n::supported to match regions first"
    );
}

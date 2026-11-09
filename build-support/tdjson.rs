//! Where the build tree's `libtdjson` is, for the build scripts that link it
//! (`crates/td-client/build.rs`) and that give development binaries a
//! search path to it (`dev-rpath.rs`). Each includes this file with
//! `#[path]`: a build script is a crate of its own.

use std::path::{Path, PathBuf};

/// The directory to link `libtdjson` from, or `None` to leave it to the
/// linker's own search path. In order:
///
/// 1. `TDJSON_LIB_DIR` (CI, custom builds, a TDLib installed elsewhere);
/// 2. `<workspace>/third_party/td/tdlib-install/lib`, where README builds it.
///
/// What comes back is canonical, absolute and UTF-8 with no comma and no
/// line break in it: it becomes `-Wl,` arguments, which the compiler driver
/// splits at commas, an rpath entry, which the loader resolves against the
/// directory the program was *started from* when it is relative, and part of
/// Cargo directives, which a line break would end and follow with whatever
/// came after it. Candidates are named in warnings in their escaped
/// (`Debug`) form for the same reason.
///
/// Cargo reruns the calling script when the variable changes, when the
/// chosen library changes or goes, and when a candidate ahead of it gains
/// one. A missing path counts as changed, so while nothing is found the
/// script runs on every build — which is also how it notices TDLib being
/// installed after the first build. With `report`, the caller warns about
/// every candidate passed over; one script per build is enough to say it.
pub fn library_dir(report: bool) -> Option<String> {
    println!("cargo:rerun-if-env-changed=TDJSON_LIB_DIR");
    let library = library_name();
    let mut candidates = Vec::new();
    if let Some(dir) = std::env::var_os("TDJSON_LIB_DIR") {
        candidates.push(PathBuf::from(dir));
    }
    let manifest = PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"),
    );
    // Every crate that links TDLib sits at `crates/<name>`.
    if let Some(workspace) = manifest.parent().and_then(Path::parent) {
        candidates.push(workspace.join("third_party/td/tdlib-install/lib"));
    }

    let mut passed_over = Vec::new();
    for dir in &candidates {
        // A candidate Cargo cannot be told to watch is passed over: a lossy
        // `display()` would watch some other path, and a line break would
        // end the directive.
        let candidate = dir.join(library);
        let Some(watched) = directive_text(&candidate) else {
            passed_over.push(format!(
                "{dir:?} (not valid UTF-8, or a line break in the path)"
            ));
            continue;
        };
        println!("cargo:rerun-if-changed={watched}");
        match usable(dir, library) {
            Ok(found) => {
                if report && !passed_over.is_empty() {
                    println!(
                        "cargo:warning=using {library} from {found}, not from {}",
                        passed_over.join("; ")
                    );
                }
                return Some(found);
            }
            Err(problem) => passed_over.push(format!("{dir:?} ({problem})")),
        }
    }
    if report {
        println!(
            "cargo:warning={library} not found in {}; leaving it to the linker's \
             default search path. Set TDJSON_LIB_DIR to the directory that holds it.",
            passed_over.join("; ")
        );
    }
    None
}

/// `dir` as it may be linked from, or why it may not.
fn usable(dir: &Path, library: &str) -> Result<String, String> {
    let dir = std::fs::canonicalize(dir).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => "no such directory".to_owned(),
        // Permission denied, a file where a directory should be, a loop of
        // links: said as they are, not as a path that is missing.
        _ => format!("cannot be resolved: {error}"),
    })?;
    if !dir.join(library).is_file() {
        return Err("no libtdjson in it".to_owned());
    }
    // Canonical, so a link can lead somewhere the candidate's own text did
    // not say.
    match directive_text(&dir) {
        Some(path) if path.contains(',') => {
            Err("a comma in the path, which the linker would split at".to_owned())
        }
        Some(path) => Ok(path.to_owned()),
        None if dir.to_str().is_none() => Err("not valid UTF-8".to_owned()),
        None => Err("a line break in the path, which would end a Cargo directive".to_owned()),
    }
}

/// `path` as text a Cargo directive can carry: UTF-8, and no line break to
/// end the directive early.
fn directive_text(path: &Path) -> Option<&str> {
    path.to_str().filter(|text| !text.contains(['\n', '\r']))
}

/// The shared library's file name, ELF's or Mach-O's. A Windows build links
/// an import library instead (`tdjson.lib`, `libtdjson.dll.a`), which this
/// does not look for: this tree does not build for Windows.
fn library_name() -> &'static str {
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("macos") | Ok("ios") => "libtdjson.dylib",
        _ => "libtdjson.so",
    }
}

/// Emits an rpath entry where the linker takes `-Wl,-rpath`: ELF and Mach-O
/// targets, not MSVC's `link.exe`. Cargo passes a `rustc-link-arg` to every
/// binary, test, example, benchmark and `cdylib` of this package, never to a
/// dependent's.
pub fn emit_rpath(entry: &str) {
    // What `library_dir` returns never has these; another caller must not
    // pass them either, or the linker or Cargo would split the entry.
    assert!(
        !entry.contains([',', '\n', '\r']),
        "an rpath entry with a comma or a line break in it: {entry:?}"
    );
    let unix = std::env::var("CARGO_CFG_TARGET_FAMILY")
        .is_ok_and(|families| families.split(',').any(|family| family == "unix"));
    if unix {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{entry}");
    }
}

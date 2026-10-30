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
/// What comes back is canonical, absolute and UTF-8 with no comma in it: it
/// becomes `-Wl,` arguments, which the compiler driver splits at commas, and
/// an rpath entry, which the loader resolves against the directory the
/// program was *started from* when it is relative.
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
        println!("cargo:rerun-if-changed={}", dir.join(library).display());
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
            Err(problem) => passed_over.push(format!("{} ({problem})", dir.display())),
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
fn usable(dir: &Path, library: &str) -> Result<String, &'static str> {
    let dir = std::fs::canonicalize(dir).map_err(|_| "no such directory")?;
    if !dir.join(library).is_file() {
        return Err("no libtdjson in it");
    }
    match dir.to_str() {
        Some(path) if !path.contains(',') => Ok(path.to_owned()),
        Some(_) => Err("a comma in the path, which the linker would split at"),
        None => Err("not valid UTF-8"),
    }
}

fn library_name() -> &'static str {
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("macos") | Ok("ios") => "libtdjson.dylib",
        _ => "libtdjson.so",
    }
}

/// Emits an rpath entry where the linker takes `-Wl,-rpath`: ELF and Mach-O
/// targets, not MSVC's `link.exe`. Cargo passes a `rustc-link-arg` to this
/// package's own binaries, tests and examples only, never to a dependent's.
pub fn emit_rpath(entry: &str) {
    let unix = std::env::var("CARGO_CFG_TARGET_FAMILY")
        .is_ok_and(|families| families.split(',').any(|family| family == "unix"));
    if unix {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{entry}");
    }
}

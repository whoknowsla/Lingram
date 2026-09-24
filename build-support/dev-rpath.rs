//! Development-only runtime search path for `libtdjson.so`.
//!
//! A release binary must look for its libraries in its own directory and
//! nowhere else: an rpath such as `$ORIGIN/../..` escapes the installation
//! directory, and whoever can write to that grandparent (a shared `/tmp`, a
//! group-writable share) runs code inside Lingram before `main`. So
//! `.cargo/config.toml` carries only `$ORIGIN`, and the build tree's copy of
//! TDLib is added here, as an absolute path, for non-release profiles only.
//! Invariant 99 in `IMPLEMENTATION_STATUS.md`.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=TDJSON_LIB_DIR");
    if std::env::var("PROFILE").as_deref() == Ok("release") {
        return;
    }
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let mut candidates = Vec::new();
    if let Ok(dir) = std::env::var("TDJSON_LIB_DIR") {
        candidates.push(PathBuf::from(dir));
    }
    if let Some(workspace) = manifest.parent().and_then(|path| path.parent()) {
        candidates.push(workspace.join("third_party/td/tdlib-install/lib"));
    }
    if let Some(dir) = candidates
        .iter()
        .find(|dir| dir.join("libtdjson.so").exists())
    {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", dir.display());
    }
}

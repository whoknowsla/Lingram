//! Runtime search path for `libtdjson.so`, for the crates that link TDLib.
//!
//! A release binary must look for its libraries in its own directory and
//! nowhere else: an rpath such as `$ORIGIN/../..` escapes the installation
//! directory, and whoever can write to that grandparent (a shared `/tmp`, a
//! group-writable share) runs code inside Lingram before `main`. So every
//! Linux profile gets `$ORIGIN`, and development builds alone also get the
//! build tree's copy of TDLib, as an absolute path. Invariant 99 in
//! `docs/developer/design-decisions.md`.
//!
//! `$ORIGIN` is ELF's, and Linux is the only system Lingram ships for, so no
//! other target gets a self-relative entry: a Mach-O build would need
//! `@loader_path`, and Windows finds a DLL beside the executable by itself.
//!
//! `$ORIGIN` is emitted here rather than from `.cargo/config.toml`: a
//! `target.<cfg>.rustflags` entry is silently dropped whenever `RUSTFLAGS`,
//! `CARGO_ENCODED_RUSTFLAGS` or `build.rustflags` is set, and the binary then
//! cannot find the library it ships with.

#[path = "tdjson.rs"]
mod tdjson;

fn main() {
    // Declared in every profile, so that no profile falls back to Cargo's
    // default of rerunning on any change to the package's files.
    println!("cargo:rerun-if-env-changed=TDJSON_LIB_DIR");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN");
    }
    if !development_build() {
        return;
    }
    // Nothing to say when there is none: every crate built with this script
    // reaches TDLib only through td-client, a dependency of each (directly
    // or through tg-core), whose build script reports a missing library in
    // the same build.
    if let Some(dir) = tdjson::library_dir(false) {
        tdjson::emit_rpath(&dir);
    }
}

/// An unoptimized build of a profile derived from `dev`. Cargo's `PROFILE`
/// names only the built-in profile a custom one inherits from, so an
/// optimized distribution profile with `inherits = "dev"` still says
/// `debug`; the optimization level is what tells it apart. A profile meant
/// to ship should inherit from `release` all the same, as `profiling` does,
/// and the release workflow refuses any `RUNPATH` but `$ORIGIN`.
fn development_build() -> bool {
    std::env::var("PROFILE").as_deref() == Ok("debug")
        && std::env::var("OPT_LEVEL").as_deref() == Ok("0")
}

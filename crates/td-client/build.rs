//! Links `libtdjson`: from the build tree when there is one there
//! (`build-support/tdjson.rs` says where it looks), otherwise from the
//! linker's default search path.

#[path = "../../build-support/tdjson.rs"]
mod tdjson;

fn main() {
    if let Some(dir) = tdjson::library_dir(true) {
        println!("cargo:rustc-link-search=native={dir}");
        // An absolute build-tree path, and acceptable only because of where
        // it lands: a `rustc-link-arg` reaches this package's own binaries,
        // tests, examples, benchmarks and `cdylib`s, never the binary of a
        // crate that depends on it. td-client has only tests, so nothing
        // that ships carries it; a binary or `cdylib` target added here
        // would, and must gate this as `build-support/dev-rpath.rs` does.
        // It is not gated now because the tests need it in every profile,
        // `--release` included. Lingram's binaries get their search path
        // from `dev-rpath.rs`.
        tdjson::emit_rpath(&dir);
    }
    println!("cargo:rustc-link-lib=dylib=tdjson");
}

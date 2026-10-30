//! Links `libtdjson`: from the build tree when there is one there
//! (`build-support/tdjson.rs` says where it looks), otherwise from the
//! linker's default search path.

#[path = "../../build-support/tdjson.rs"]
mod tdjson;

fn main() {
    if let Some(dir) = tdjson::library_dir(true) {
        println!("cargo:rustc-link-search=native={dir}");
        // An absolute build-tree path, and acceptable only because of where
        // it lands: a `rustc-link-arg` reaches this package's own test and
        // example binaries, never the binary of a crate that depends on it,
        // so nothing that ships carries it. Lingram's binaries get their
        // search path from `build-support/dev-rpath.rs`.
        tdjson::emit_rpath(&dir);
    }
    println!("cargo:rustc-link-lib=dylib=tdjson");
}

use std::path::PathBuf;

/// Locates libtdjson. Search order:
/// 1. `TDJSON_LIB_DIR` env var (CI / custom builds)
/// 2. `<workspace>/third_party/td/tdlib-install/lib` (local dev default)
/// 3. system linker paths (no extra search path emitted)
fn main() {
    println!("cargo:rerun-if-env-changed=TDJSON_LIB_DIR");

    let candidates: Vec<PathBuf> = {
        let mut v = Vec::new();
        if let Ok(dir) = std::env::var("TDJSON_LIB_DIR") {
            v.push(PathBuf::from(dir));
        }
        let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
        if let Some(ws) = manifest.parent().and_then(|p| p.parent()) {
            v.push(ws.join("third_party/td/tdlib-install/lib"));
        }
        v
    };

    for dir in &candidates {
        if dir.join("libtdjson.so").exists() || dir.join("libtdjson.dylib").exists() {
            println!("cargo:rustc-link-search=native={}", dir.display());
            println!("cargo:rustc-link-arg=-Wl,-rpath,{}", dir.display());
            break;
        }
    }
    println!("cargo:rustc-link-lib=dylib=tdjson");
}

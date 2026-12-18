//! Embeds `render-core.wasm` (01 §1.2; DEC-14 D1: one artifact, built by
//! `cargo xtask build-wasm`). A build without it (`cargo build --workspace`
//! runs before `build-wasm` in CI) embeds nothing, and `site-editor build`
//! then says to run `cargo xtask build-wasm` first.

use std::path::PathBuf;
use std::{env, fs};

fn main() {
    let target = env::var_os("CARGO_TARGET_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"),
        PathBuf::from,
    );
    let wasm = target.join("render-core.wasm");
    println!("cargo:rerun-if-changed={}", wasm.display());
    println!("cargo:rerun-if-env-changed=CARGO_TARGET_DIR");
    let bytes = fs::read(&wasm).unwrap_or_default();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap_or_default()).join("render-core.wasm");
    if let Err(e) = fs::write(&out, bytes) {
        println!("cargo:warning=cannot write {}: {e}", out.display());
    }
}

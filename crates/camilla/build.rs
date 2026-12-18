//! Embeds `render-core.wasm` (01 §1.2; DEC-14 D1: one artifact, built by
//! `cargo xtask build-wasm`). A build without it (`cargo build --workspace`
//! runs before `build-wasm` in CI) embeds nothing, and `camilla build`
//! then says to run `cargo xtask build-wasm` first.
//!
//! The target folder is `CARGO_TARGET_DIR` when set, read from the
//! workspace root if relative, exactly as `cargo xtask` reads it (phase 14
//! decision N): before, a relative value was read from this crate's folder,
//! and xtask ignored the variable, so the binary embedded nothing.

use std::path::PathBuf;
use std::{env, fs};

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target = match env::var_os("CARGO_TARGET_DIR") {
        Some(t) if !t.is_empty() => root.join(t),
        _ => root.join("target"),
    };
    let wasm = target.join("render-core.wasm");
    println!("cargo:rerun-if-changed={}", wasm.display());
    println!("cargo:rerun-if-env-changed=CARGO_TARGET_DIR");
    let bytes = fs::read(&wasm).unwrap_or_default();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap_or_default()).join("render-core.wasm");
    if let Err(e) = fs::write(&out, bytes) {
        println!("cargo:warning=cannot write {}: {e}", out.display());
    }
}

//! Embeds `render-core.wasm` (01 §1.2; DEC-14 D1: one artifact, built by
//! `cargo xtask build-wasm`). A build without it (`cargo build --workspace`
//! runs before `build-wasm` in CI) embeds nothing, and `camilla build`
//! then says to run `cargo xtask build-wasm` first.
//!
//! The file is looked for where xtask writes it: in `CARGO_TARGET_DIR`,
//! read from the workspace root when relative, else in `<workspace>/target`
//! (phase 14 decision N). The rule lives in `xtask/src/target_dir.rs`,
//! included below, so this script and xtask can't drift apart.

use std::path::{Path, PathBuf};
use std::{env, fs};

/// xtask's rule for the target folder, shared by every reader.
mod target_dir {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../xtask/src/target_dir.rs"
    ));
}

fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_TARGET_DIR");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let wasm =
        target_dir::target_dir(&root, env::var_os("CARGO_TARGET_DIR")).join("render-core.wasm");
    println!("cargo:rerun-if-changed={}", wasm.display());
    let bytes = fs::read(&wasm).unwrap_or_default();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap_or_default()).join("render-core.wasm");
    if let Err(e) = fs::write(&out, bytes) {
        println!("cargo:warning=cannot write {}: {e}", out.display());
    }
}

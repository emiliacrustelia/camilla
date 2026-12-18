//! Embeds `render-core.wasm` (01 §1.2; DEC-14 D1: one artifact, built by
//! `cargo xtask build-wasm`). A build without it (`cargo build --workspace`
//! runs before `build-wasm` in CI) embeds nothing, and `camilla build`
//! then says to run `cargo xtask build-wasm` first.
//!
//! It embeds the preview's two scripts the same way (01 §7.3, §7.4; phase
//! 15), from `ui/preview-worker/preview.js` and `frame.js` under the target
//! folder, where `cargo xtask ui build` writes them. Without them the
//! service still runs, and its preview routes are 404.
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
    let target = target_dir::target_dir(&root, env::var_os("CARGO_TARGET_DIR"));
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap_or_default());
    embed(
        &target.join("render-core.wasm"),
        &out.join("render-core.wasm"),
    );
    for name in ["preview.js", "frame.js"] {
        embed(
            &target.join("ui").join("preview-worker").join(name),
            &out.join(name),
        );
    }
}

/// Copies `from` to `to`, or writes an empty file when `from` is missing.
fn embed(from: &Path, to: &Path) {
    println!("cargo:rerun-if-changed={}", from.display());
    let bytes = fs::read(from).unwrap_or_default();
    if let Err(e) = fs::write(to, bytes) {
        println!("cargo:warning=cannot write {}: {e}", to.display());
    }
}

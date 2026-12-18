// The one rule for where xtask's artifacts live (01 §1.3; DEC-14 D1; phase
// 14 decision N).
//
// xtask declares this file as its `target_dir` module. Every reader of the
// artifacts includes the same file into a module of its own, so the copies
// can't drift:
//
//     mod target_dir {
//         include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../xtask/src/target_dir.rs"));
//     }
//
// The readers are `crates/camilla/build.rs` (which embeds
// `render-core.wasm`) and the api, engine and module-host tests.
// That is why the file starts with plain comments: an included file can't
// carry `//!` docs.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The target folder for the workspace at `root`, given the value of
/// `CARGO_TARGET_DIR`: that path, read from `root` when relative; else
/// `<root>/target`. An empty value counts as unset.
///
/// Cargo reads a relative value from the folder it runs in; `cargo xtask`
/// and the workspace's own commands run at the root, and build scripts and
/// tests run in their crate's folder, so every reader takes it from the
/// root (phase 14 decision N). `--target-dir` and `build.target-dir` aren't
/// followed, since the readers can't see them.
pub fn target_dir(root: &Path, value: Option<OsString>) -> PathBuf {
    match value.filter(|v| !v.is_empty()) {
        Some(v) => root.join(v),
        None => root.join("target"),
    }
}

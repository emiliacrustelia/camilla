//! Shared test support: the built artifacts (decision G) and snapshots.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use module_host::HostEngine;
use module_host::linker::ModuleHost;
use module_host::pool::CallPool;
use module_host::rc::RenderCoreHost;
use wasmtime::component::Component;

/// The workspace root.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// xtask's rule for the target folder, shared by every reader (DEC-14 D1).
mod target_dir {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../xtask/src/target_dir.rs"
    ));
}

/// Where xtask writes its artifacts: `CARGO_TARGET_DIR`, read from the
/// root when relative, else `<root>/target` (phase 14 decision N).
pub fn target() -> PathBuf {
    target_dir::target_dir(&root(), std::env::var_os("CARGO_TARGET_DIR"))
}

/// `target/render-core.wasm`. Missing is a failure with instructions,
/// never a skip (phase 07 decision G).
pub fn render_core_wasm() -> Vec<u8> {
    let path = target().join("render-core.wasm");
    std::fs::read(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e}. Build it first with `cargo xtask build-wasm` \
             (`cargo xtask ci` does this before the tests).",
            path.display()
        )
    })
}

/// render-core compiled for `engine` (no cache: tests compile directly).
pub fn render_core_component(engine: &HostEngine) -> Component {
    Component::new(engine.engine(), render_core_wasm()).unwrap()
}

/// A render-core host with nothing loaded.
pub fn render_core(engine: &HostEngine) -> RenderCoreHost {
    RenderCoreHost::new(engine, &render_core_component(engine)).unwrap()
}

/// A call pool of its own for one module host (DEC-22), so one test's
/// calls never wait behind another's.
pub fn call_pool() -> Arc<CallPool> {
    Arc::new(CallPool::new().unwrap())
}

/// A module host with nothing loaded, on a pool of its own.
pub fn module_host(engine: &HostEngine) -> ModuleHost {
    ModuleHost::new(engine, render_core(engine), call_pool())
}

pub const CONFIG: &str = "url = \"https://example.org/\"\ntitle = \"Example\"\nlang = \"en\"\ncitation-style = \"apa\"\n";

/// One entry's source.
pub fn entry(id: &str, module: &str, title: &str, body: &str) -> String {
    format!(
        "+++\nid = \"{id}\"\nmodule = \"{module}\"\n+++\n::: title\n{title}\n:::\n::: body\n{body}\n:::\n"
    )
}

/// A snapshot (01 §3.5, DEC-21) of `entries` = (path, source), editor
/// profile, the fixture config, no lock or manifests.
pub fn snapshot(entries: &[(&str, String)]) -> Vec<u8> {
    let entries: Vec<serde_json::Value> = entries
        .iter()
        .map(|(p, s)| serde_json::json!({"path": p, "source": s}))
        .collect();
    serde_json::to_vec(&serde_json::json!({
        "version": 1,
        "profile": "editor",
        "entries": entries,
        "config": CONFIG,
        "lock": null,
        "manifests": [],
        "files": [],
    }))
    .unwrap()
}

/// The two-entry fixture site.
pub fn small_site() -> Vec<u8> {
    snapshot(&[
        (
            "_source/index.md",
            entry("home", "t.echo@0", "Home", "Welcome."),
        ),
        (
            "_source/blog/one.md",
            entry("e1", "t.echo@0", "Hello", "Text."),
        ),
    ])
}

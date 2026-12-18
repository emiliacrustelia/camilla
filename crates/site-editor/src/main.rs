//! `site-editor` (01 §1.1). Phase 13 adds its first command:
//!
//! ```text
//! site-editor build <workspace> --out <dir>
//! ```
//!
//! It builds the site in the folder `<workspace>` (its `_source/`) with
//! the modules installed in the data folder (`SITE_EDITOR_DATA_DIR`, else
//! the per-user location; 01 §2.2, D5), exactly as a Save does
//! (02 §2.2; phase 13 decision H). `<dir>` gets `site/`, `.site/build.json`
//! and `.site/check-plan.json`; it must be empty or hold the marker
//! `.site-editor-build` from an earlier run, and its contents are replaced
//! exactly, so no stale file survives. Warnings and errors go to stderr;
//! any error fails the build (exit 1) and leaves `<dir>` untouched.

mod out_dir;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use model::Diagnostic;
use module_host::HostEngine;
use module_host::cache::load_component;
use module_host::linker::{BuildBudget, ModuleHost};
use module_host::pool::CallPool;
use module_host::rc::RenderCoreHost;
use module_host::registry::Registry;
use store::{LocalFs, WorkspaceFolder};

/// render-core, embedded by `build.rs`; empty when it wasn't built.
const RENDER_CORE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/render-core.wasm"));

const USAGE: &str = "usage: site-editor build <workspace> --out <dir>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("site-editor: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<ExitCode> {
    let (workspace, out) = match args {
        [cmd, ws, flag, out] if cmd == "build" && flag == "--out" => {
            (PathBuf::from(ws), PathBuf::from(out))
        }
        _ => bail!("{USAGE}"),
    };
    if RENDER_CORE.is_empty() {
        bail!(
            "this binary has no render-core.wasm: run `cargo xtask build-wasm`, then build \
             site-editor again"
        );
    }
    let data = store::data_dir().context("the data folder")?;
    out_dir::check(&out, &[&workspace, &data])?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("the async runtime")?;
    let built = rt.block_on(build(&workspace, &data))?;
    let built = match built {
        Ok(b) => b,
        Err(diags) => {
            report(&diags);
            let n = diags.iter().filter(|d| d.is_error()).count();
            eprintln!(
                "site-editor: the build failed with {n} error(s); {} is unchanged",
                out.display()
            );
            return Ok(ExitCode::FAILURE);
        }
    };
    report(&built.warnings);
    out_dir::replace(&out, &[&workspace, &data], &built.tree)?;
    let site_tree = engine::tree::hex(&built.tree.tree_id_under(engine::SITE_DIR));
    let pages = built
        .tree
        .files()
        .filter(|(p, _)| p.starts_with(engine::SITE_DIR) && p.ends_with("index.html"))
        .count();
    println!(
        "built {pages} page(s) into {}; site tree {site_tree}; {} _source/ file(s) carried, {} \
         local only",
        out.display(),
        built.carry.len(),
        built.local_only.len()
    );
    Ok(ExitCode::SUCCESS)
}

/// Gathers and builds. The outer error is a failure of the editor itself;
/// the inner one, the build's diagnostics.
async fn build(
    workspace: &std::path::Path,
    data: &std::path::Path,
) -> Result<Result<engine::Built, Vec<Diagnostic>>> {
    let ws = WorkspaceFolder::open(workspace)
        .with_context(|| format!("the workspace {}", workspace.display()))?;
    let store =
        LocalFs::open(data).with_context(|| format!("the data folder {}", data.display()))?;
    let (registry, scan) = Registry::scan(&store)
        .await
        .context("the installed modules")?;
    report(&scan);
    let host_engine = HostEngine::new().context("wasmtime")?;
    let inputs = match engine::gather(
        engine::Workspace::Folder(&ws),
        &store,
        &registry,
        &host_engine,
    )
    .await
    {
        Ok(i) => i,
        Err(diags) => return Ok(Err(diags)),
    };
    let (rc, _) = load_component(&host_engine, &store, RENDER_CORE)
        .await
        .context("render-core.wasm")?;
    let rc = RenderCoreHost::new(&host_engine, &rc).context("render-core.wasm")?;
    let pool = Arc::new(CallPool::new().context("the call pool")?);
    let host = ModuleHost::new(&host_engine, rc, pool);
    let budget = BuildBudget::start();
    Ok(engine::build(&inputs, &registry, &host, &budget))
}

fn report(diags: &[Diagnostic]) {
    for d in diags {
        let kind = if d.is_error() { "error" } else { "warning" };
        eprintln!("{kind} {} ({}): {}", d.code, d.origin, d.message);
    }
}

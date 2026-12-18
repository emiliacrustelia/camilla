//! `camilla` (01 §1.1; DEC-29):
//!
//! ```text
//! camilla open [--no-browser]   start the editor service and open the editor
//! camilla serve                 start the editor service only
//! camilla doctor                check the data folder, the instance and the bind
//! camilla build <workspace> --out <dir>
//! ```
//!
//! `open` and `serve` (phase 14, plan decision L) run the editor service in
//! the foreground on `127.0.0.1` until Ctrl-C or SIGTERM. With an instance
//! already running on the data folder, `open` asks it for a new boot file
//! and exits. `--no-browser` prints the boot file's path instead of opening
//! it. Logs go to stderr and `<data>/logs/editor.log`, redacted (04 M2).
//!
//! `build` builds the site in the folder `<workspace>` (its `_source/`) with
//! the modules installed in the data folder (`CAMILLA_DATA_DIR`, else
//! the per-user location; 01 §2.2, D5), exactly as a Save does
//! (02 §2.2; phase 13 decision H). `<dir>` gets `site/`, `.site/build.json`
//! and `.site/check-plan.json`; it must be empty or hold the marker
//! `.camilla-build` from an earlier run, and its contents are replaced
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
/// The preview worker and frame scripts (phase 15), embedded by `build.rs`;
/// empty when `cargo xtask ui build` hasn't run.
const PREVIEW_WORKER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/preview.js"));
const PREVIEW_FRAME: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/frame.js"));

/// The test-only preview dev page (phase 15 decision G).
#[cfg(feature = "dev-pages")]
mod dev_pages {
    include!(concat!(env!("OUT_DIR"), "/dev_pages.rs"));
}

const USAGE: &str = "usage:
  camilla open [--no-browser]
  camilla serve
  camilla doctor
  camilla build <workspace> --out <dir>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("camilla: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<ExitCode> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["build", ws, "--out", out] => build_command(PathBuf::from(ws), PathBuf::from(out)),
        ["open"] => service(true, true),
        ["open", "--no-browser"] => service(true, false),
        ["serve"] => service(false, false),
        ["doctor"] => doctor(),
        _ => bail!("{USAGE}"),
    }
}

fn need_render_core() -> Result<()> {
    if RENDER_CORE.is_empty() {
        bail!(
            "this binary has no render-core.wasm: run `cargo xtask build-wasm`, then build \
             camilla again"
        );
    }
    Ok(())
}

/// `open` and `serve` (phase 14 plan decision L).
fn service(boot: bool, browser: bool) -> Result<ExitCode> {
    need_render_core()?;
    let data = store::data_dir().context("the data folder")?;
    // Stderr now; the log file once this process is the primary instance.
    api::redact::init().context("the log")?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("the async runtime")?;
    let opts = api::serve::Options {
        data: data.clone(),
        log_file: true,
        boot,
        browser,
        render_core: Arc::from(RENDER_CORE),
        preview_scripts: api::state::PreviewScripts::from_static(PREVIEW_WORKER, PREVIEW_FRAME),
        #[cfg(feature = "dev-pages")]
        dev_pages: api::dev_pages::DevPages::from_static(dev_pages::DEV_PAGES),
        // Phase 14 decision 6: only exactly `1` allows an elevated start.
        allow_admin: std::env::var_os(api::serve::ALLOW_ADMIN_VAR).is_some_and(|v| v == "1"),
    };
    let print = move |file: &std::path::Path| {
        if !browser {
            println!("open this file in your browser: {}", file.display());
        }
    };
    if !boot {
        println!("starting the editor service; run `camilla open` to open the editor");
    }
    let outcome = rt.block_on(api::serve::run(opts, print));
    // Don't wait on blocking work still queued (a watcher read, say).
    rt.shutdown_timeout(std::time::Duration::from_secs(1));
    match outcome? {
        api::serve::Outcome::Served => {}
        api::serve::Outcome::AskedRunning { file } => {
            if browser {
                println!("camilla is already running; opened the editor");
            } else {
                println!(
                    "camilla is already running; open this file in your browser: {}",
                    file.display()
                );
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// `doctor` (phase 14 task 10).
fn doctor() -> Result<ExitCode> {
    let data = store::data_dir().context("the data folder")?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("the async runtime")?;
    println!("data folder: {}", data.display());
    let checks = rt.block_on(api::doctor::checks(&data));
    let mut failed = false;
    for c in &checks {
        let level = match c.level {
            api::doctor::Level::Ok => "ok",
            api::doctor::Level::Warn => "warn",
            api::doctor::Level::Fail => {
                failed = true;
                "FAIL"
            }
        };
        println!("{level:<5} {}: {}", c.name, c.detail);
    }
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// `build` (phase 13 decision H).
fn build_command(workspace: PathBuf, out: PathBuf) -> Result<ExitCode> {
    need_render_core()?;
    // Builds run as root in containers and CI, so only a warning (phase 14
    // decision 6).
    if let Ok(p) = api::platform::privilege()
        && p != api::platform::Privilege::Normal
    {
        eprintln!("camilla: warning: {}", api::serve::admin_text(p));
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
                "camilla: the build failed with {n} error(s); {} is unchanged",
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

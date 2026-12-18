//! Starting the service: `camilla open` and `camilla serve` (01 §1.1, §6.4;
//! 02 J8; 04 M1, M2, T13.1; phase 14 task 2 and plan decisions C, F, L,
//! N).
//!
//! 1. The single-instance claim on `<data>/run/`, before anything else
//!    touches the folder. If another instance holds it, `open` asks it over
//!    the owner-only socket or pipe for a fresh boot file, opens that, and
//!    exits: it never cleans `tmp/` under a running instance (J8.1) or
//!    writes its log. A folder without the marker can't have an instance
//!    yet, so it is opened (and marked, D5) first.
//! 2. The primary opens the data folder (0700, temp files of an interrupted
//!    write removed: J8.1) and attaches the log file.
//! 3. Then: process hardening (no core dumps, not dumpable), the bind
//!    on `127.0.0.1:0`, the workspace, the router, the local socket that
//!    hands out boot files, the watcher, and the boot-token expiry.
//! 4. `open` writes a 0600 boot file and opens it with the OS's opener.
//!    Only the file's path is passed to it, never the token (M2: no token
//!    in argv).
//! 5. Ctrl-C or SIGTERM stops it (decision N: `docker stop`, systemd and
//!    logout send SIGTERM). The OS releases the lock with the process.

use std::future::IntoFuture;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use module_host::HostEngine;
use module_host::pool::CallPool;
use secrecy::ExposeSecret;
use store::LocalFs;

use crate::changes::ChangeLog;
use crate::instance::{self, Claim, Request, Response};
use crate::state::AppState;
use crate::workspace::Workspace;
use crate::{bind, platform, routes};

/// How often expired boot tokens' files are removed.
const EXPIRY_TICK: Duration = Duration::from_secs(5);
/// How long requests in flight may run on after Ctrl-C or SIGTERM.
const GRACE: Duration = Duration::from_secs(2);

/// What went wrong starting or running the service.
#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    /// The data folder can't be used.
    #[error("the data folder: {0}")]
    Store(#[from] store::Error),
    /// The bind was refused or failed (04 M1).
    #[error(transparent)]
    Bind(#[from] bind::BindError),
    /// wasmtime or render-core can't start.
    #[error("the module host: {0}")]
    Host(#[from] module_host::HostError),
    /// Another instance holds the data folder but didn't answer.
    #[error("another camilla is running on this data folder but didn't answer: {0}")]
    NoAnswer(String),
    /// An OS error.
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// How to start.
#[derive(Debug, Clone)]
pub struct Options {
    /// The data folder.
    pub data: PathBuf,
    /// Write the log to `<data>/logs/editor.log` too, once this process is
    /// the primary ([`crate::redact::attach_log_file`]).
    pub log_file: bool,
    /// `open`: write a boot file. `serve`: don't.
    pub boot: bool,
    /// Open the boot file in the browser (`open` without `--no-browser`).
    pub browser: bool,
    /// The `render-core.wasm` the binary embeds.
    pub render_core: Arc<[u8]>,
}

/// What `run` did.
#[derive(Debug)]
pub enum Outcome {
    /// This process served until it was stopped.
    Served,
    /// Another instance was running; it made this boot file.
    AskedRunning {
        /// The boot file, already opened when `browser` was set.
        file: PathBuf,
    },
}

/// Starts the service, or hands over to a running one (see the module
/// docs). `on_boot_file` is told about each boot file this process makes
/// for the owner (so the CLI can print it with `--no-browser`).
pub async fn run(
    opts: Options,
    on_boot_file: impl Fn(&Path) + Send + 'static,
) -> Result<Outcome, ServeError> {
    let data = opts.data.clone();
    let marked = tokio::task::spawn_blocking(move || {
        std::fs::symlink_metadata(data.join(store::DATA_FOLDER_MARKER)).is_ok_and(|m| m.is_file())
    })
    .await
    .map_err(std::io::Error::other)?;
    let (store, primary) = if marked {
        let run = store::DataLayout::new(&opts.data).run();
        match instance::claim(&run)? {
            Claim::Primary(p) => (open_store(&opts.data).await?, p),
            Claim::Running => return ask_running(&run, opts.browser).await,
        }
    } else {
        let store = open_store(&opts.data).await?;
        match instance::claim(&store.layout().run())? {
            Claim::Primary(p) => (store, p),
            Claim::Running => return ask_running(&store.layout().run(), opts.browser).await,
        }
    };
    let run_dir = store.layout().run();
    if opts.log_file {
        crate::redact::attach_log_file(&store.layout().root().join("logs"))?;
    }
    match platform::harden_process() {
        Ok(h) => tracing::info!(hardened = ?h, "process hardened"),
        Err(e) => tracing::warn!(error = %e, "process hardening failed"),
    }
    let (listener, port) = bind::bind(bind::LOOPBACK).await?;
    let engine = HostEngine::new()?;
    let pool = Arc::new(CallPool::new()?);
    let changes = Arc::new(ChangeLog::new()?);
    let ws = Workspace::open(store, engine, pool, changes, &opts.render_core).await?;
    let state = Arc::new(AppState::new(
        port,
        Arc::clone(&ws),
        run_dir.clone(),
        Arc::clone(&opts.render_core),
    ));
    tracing::info!(port, "the editor service is listening on 127.0.0.1");

    let watcher = tokio::spawn(Arc::clone(&ws).watch());
    let expiry = tokio::spawn(expire_boot_files(Arc::clone(&state)));
    let local = {
        let state = Arc::clone(&state);
        tokio::spawn(primary.serve(move |req| {
            let state = Arc::clone(&state);
            async move { answer(&state, req).await }
        }))
    };
    if opts.boot {
        let file = write_boot_file(&state).await?;
        on_boot_file(&file);
        if opts.browser {
            open_in_browser(&file)?;
        }
    }

    let app = routes::router(Arc::clone(&state));
    // After the signal, requests in flight get GRACE to finish; a long-poll
    // (up to 25 s) doesn't hold the stop up.
    let stopping = Arc::new(tokio::sync::Notify::new());
    let signalled = Arc::clone(&stopping);
    let server = axum::serve(listener, app).with_graceful_shutdown(async move {
        stop_signal().await;
        tracing::info!("stopping the editor service");
        signalled.notify_one();
    });
    let served = tokio::select! {
        r = server.into_future() => r,
        () = async {
            stopping.notified().await;
            tokio::time::sleep(GRACE).await;
        } => Ok(()),
    };
    watcher.abort();
    expiry.abort();
    local.abort();
    remove_boot_files(&run_dir).await;
    tracing::info!("the editor service stopped");
    served?;
    Ok(Outcome::Served)
}

async fn open_store(data: &Path) -> Result<LocalFs, ServeError> {
    let data = data.to_owned();
    Ok(tokio::task::spawn_blocking(move || LocalFs::open(&data))
        .await
        .map_err(std::io::Error::other)??)
}

/// Another instance holds the folder: ask it for a boot file.
async fn ask_running(run: &Path, browser: bool) -> Result<Outcome, ServeError> {
    let file = match instance::request(run, &Request::Boot).await {
        Ok(Response::Boot { file }) => file,
        Ok(Response::Error { message }) => return Err(ServeError::NoAnswer(message)),
        Ok(Response::Status { .. }) => {
            return Err(ServeError::NoAnswer("it answered something else".into()));
        }
        Err(e) => return Err(ServeError::NoAnswer(e.to_string())),
    };
    if browser {
        open_in_browser(&file)?;
    }
    Ok(Outcome::AskedRunning { file })
}

/// Answers a request from the owner's other `camilla` process.
async fn answer(state: &Arc<AppState>, req: Request) -> Response {
    match req {
        Request::Boot => match write_boot_file(state).await {
            Ok(file) => Response::Boot { file },
            Err(e) => {
                tracing::error!(error = %e, "a boot file couldn't be written");
                Response::Error {
                    message: "the boot file couldn't be written".into(),
                }
            }
        },
        Request::Status => Response::Status {
            port: state.port,
            pid: std::process::id(),
        },
    }
}

/// Mints a boot token and writes it into a new 0600 file
/// `<run>/boot-<random>.html` that sends the browser to
/// `/boot#t=<token>` (01 §6.4; plan F). The file is deleted when the
/// token is used or expires.
pub async fn write_boot_file(state: &AppState) -> std::io::Result<PathBuf> {
    let name = crate::session::new_token()?;
    let path = state
        .run_dir
        .join(format!("boot-{}.html", &name.expose_secret()[..16]));
    let token = state.sessions.mint_boot(Some(path.clone()))?;
    let url = format!(
        "http://127.0.0.1:{}/boot#t={}",
        state.port,
        token.expose_secret()
    );
    let html = boot_html(&url);
    let p = path.clone();
    tokio::task::spawn_blocking(move || write_private(&p, html.as_bytes()))
        .await
        .map_err(std::io::Error::other)??;
    Ok(path)
}

/// The boot file: a refresh to the boot page, and a link for a browser that
/// ignores it. No script, no remote resource.
pub fn boot_html(url: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"referrer\" content=\"no-referrer\">\n\
         <meta http-equiv=\"refresh\" content=\"0; url={url}\">\n<title>Camilla</title>\n\
         </head>\n<body>\n<p><a href=\"{url}\">Open the editor</a></p>\n</body>\n</html>\n"
    )
}

/// Creates `path` new, owner-only (0600 on unix), never through a link.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let mut f = o.open(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

async fn expire_boot_files(state: Arc<AppState>) {
    loop {
        tokio::time::sleep(EXPIRY_TICK).await;
        for f in state.sessions.expire_at(Instant::now()) {
            let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(f)).await;
        }
    }
}

/// Removes every boot file left in `<run>` (at stop).
async fn remove_boot_files(run: &Path) {
    let run = run.to_owned();
    let _ = tokio::task::spawn_blocking(move || {
        for e in std::fs::read_dir(&run).into_iter().flatten().flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("boot-") && name.ends_with(".html") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    })
    .await;
}

/// Opens a boot file with the OS's opener (`open`, `explorer`,
/// `xdg-open`). Only the path is passed.
pub fn open_in_browser(file: &Path) -> std::io::Result<()> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(file)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
}

/// Ctrl-C, or SIGTERM on unix (decision N).
async fn stop_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    {
        let term = async {
            match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
                Ok(mut s) => {
                    s.recv().await;
                }
                Err(_) => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            () = ctrl_c => {},
            () = term => {},
        }
    }
    #[cfg(not(unix))]
    ctrl_c.await;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 01 §6.4: the boot file only sends the browser on; no script.
    #[test]
    fn f_boot_file_is_a_plain_redirect() {
        let html = boot_html("http://127.0.0.1:1/boot#t=abc");
        assert!(html.contains("http-equiv=\"refresh\""));
        assert!(html.contains("content=\"no-referrer\""));
        assert!(!html.contains("<script"));
    }
}

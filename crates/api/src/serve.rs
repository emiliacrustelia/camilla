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

use crate::platform::Privilege;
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
/// How long a move of an entry may run on after that.
const FINISH: Duration = Duration::from_secs(5);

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
    /// Run as administrator or through `sudo` (phase 14 decision 6).
    #[error("{0}")]
    Elevated(&'static str),
}

/// The environment variable that lets `open` and `serve` start when the
/// user chose to run them as administrator or through `sudo` (phase 14
/// decision 6). Documented for unusual setups; the refusal doesn't name it.
pub const ALLOW_ADMIN_VAR: &str = "CAMILLA_ALLOW_ADMIN";

/// What `open` and `serve` do for a [`Privilege`] (phase 14 decision 6; 04
/// M2, least privilege).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminRule {
    /// An ordinary user: start.
    Run,
    /// Start, with a warning: elevated with no ordinary way to run, or
    /// elevated by choice with [`ALLOW_ADMIN_VAR`] set.
    Warn,
    /// Don't start: elevated by choice, when an ordinary run is at hand.
    Refuse,
}

/// The rule for a [`Privilege`]; `allowed` is [`ALLOW_ADMIN_VAR`] set to `1`.
pub fn admin_rule(privilege: Privilege, allowed: bool) -> AdminRule {
    match privilege {
        Privilege::Normal => AdminRule::Run,
        Privilege::Elevated => AdminRule::Warn,
        Privilege::ElevatedByChoice if allowed => AdminRule::Warn,
        Privilege::ElevatedByChoice => AdminRule::Refuse,
    }
}

/// What to tell the user about a [`Privilege`]: why it matters and what to
/// do instead. Empty for [`Privilege::Normal`].
pub fn admin_text(privilege: Privilege) -> &'static str {
    match (privilege, cfg!(windows)) {
        (Privilege::Normal, _) => "",
        (Privilege::ElevatedByChoice, true) => {
            "camilla is running as administrator. It doesn't need to, and files it makes would \
             belong to Administrators. Close this window and run camilla from a normal terminal, \
             not with \"Run as administrator\"."
        }
        (Privilege::ElevatedByChoice, false) => {
            "camilla is running as root through sudo. It doesn't need to, and files it makes \
             would belong to root, which your normal runs can't change. Run it again without sudo."
        }
        (Privilege::Elevated, true) => {
            "camilla is running as administrator (UAC is off, or this is the built-in \
             Administrator account). It works, but everything it does has administrator rights; \
             run it as an ordinary user if you can."
        }
        (Privilege::Elevated, false) => {
            "camilla is running as root. It works, but everything it does has root's rights and \
             the files it makes belong to root; run it as an ordinary user if you can."
        }
    }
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
    /// The preview worker's and frame's scripts the binary embeds.
    pub preview_scripts: crate::state::PreviewScripts,
    /// The test-only dev pages the binary embeds (phase 15 decision G).
    #[cfg(feature = "dev-pages")]
    pub dev_pages: crate::dev_pages::DevPages,
    /// [`ALLOW_ADMIN_VAR`] is set to `1`.
    pub allow_admin: bool,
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
    // Before anything else: an elevated run would make files a later
    // ordinary run can't use (phase 14 decision 6).
    let privilege = platform::privilege();
    let warn_privilege = || match &privilege {
        Ok(p) if *p != Privilege::Normal => tracing::warn!("{}", admin_text(*p)),
        Ok(_) => {}
        Err(e) => {
            tracing::warn!(error = %e, "can't tell whether camilla runs as administrator or root");
        }
    };
    if let Ok(p) = privilege
        && admin_rule(p, opts.allow_admin) == AdminRule::Refuse
    {
        return Err(ServeError::Elevated(admin_text(p)));
    }
    warn_privilege();
    // First, before any secret exists in this process (security review).
    let hardened = platform::harden_process();
    let data = opts.data.clone();
    let marked = tokio::task::spawn_blocking(move || {
        std::fs::symlink_metadata(data.join(store::DATA_FOLDER_MARKER)).is_ok_and(|m| m.is_file())
    })
    .await
    .map_err(std::io::Error::other)?;
    let (store, primary) = if marked {
        // The path the store will use (it canonicalizes too), so the
        // privacy check and the claim look at the same folder (re-review
        // 3, nit 1).
        let data = opts.data.clone();
        let data = tokio::task::spawn_blocking(move || std::fs::canonicalize(data))
            .await
            .map_err(std::io::Error::other)??;
        let run = store::DataLayout::new(&data).run();
        private_data_folder(&data).await?;
        match instance::claim(&run)? {
            Claim::Primary(p) => (open_store(&data).await?, p),
            Claim::Running => return ask_running(&run, opts.browser).await,
        }
    } else {
        let store = open_store(&opts.data).await?;
        private_data_folder(store.layout().root()).await?;
        match instance::claim(&store.layout().run())? {
            Claim::Primary(p) => (store, p),
            Claim::Running => return ask_running(&store.layout().run(), opts.browser).await,
        }
    };
    let run_dir = store.layout().run();
    // Boot files a crash left behind: their tokens died with it.
    remove_boot_files(&run_dir).await;
    if opts.log_file {
        crate::redact::attach_log_file(&store.layout().root().join("logs"))?;
        // Again, so `editor.log` records an elevated run too.
        warn_privilege();
    }
    match hardened {
        Ok(h) => tracing::info!(hardened = ?h, "process hardened"),
        Err(e) => tracing::warn!(error = %e, "process hardening failed"),
    }
    let (listener, port) = bind::bind(bind::LOOPBACK).await?;
    let engine = HostEngine::new()?;
    let pool = Arc::new(CallPool::new()?);
    let changes = Arc::new(ChangeLog::new()?);
    let ws = Workspace::open(store, engine, pool, changes, &opts.render_core).await?;
    let state = Arc::new(AppState {
        scripts: opts.preview_scripts.clone(),
        #[cfg(feature = "dev-pages")]
        dev_pages: opts.dev_pages.clone(),
        ..AppState::new(
            port,
            Arc::clone(&ws),
            run_dir.clone(),
            Arc::clone(&opts.render_core),
        )
    });
    tracing::info!(port, "the editor service is listening on 127.0.0.1");
    #[cfg(feature = "dev-pages")]
    tracing::warn!(
        "this is a test build: it serves the preview dev page at /ui/dev/preview/ (dev-pages)"
    );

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
    // A move goes on when its client is gone.
    let still = ws.wind_down(FINISH).await;
    if still.is_none() {
        tracing::warn!("an entry was still being moved when the service stopped");
    }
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

/// Makes the data folder private before `run/` is made in it (T5.5,
/// re-review S1). On Windows a folder inherits its parent's entries (`C:\`
/// lets other users in), so it gets an owner-only DACL, which every entry
/// without a protected DACL of its own inherits (explicit entries stay,
/// which is why `check_private_tree` reads them); on unix the store
/// already makes it 0700. A folder that
/// is already private is left alone, as Windows would otherwise rewrite
/// the entries of the whole tree at every start (re-review N3). Either
/// way its direct entries are checked at every start, as the folder's own
/// permissions don't cover an entry another account made or changed
/// (re-review 3, should-fix 1); `make_private_dir` checks the whole tree
/// before it first makes the folder private.
async fn private_data_folder(data: &Path) -> std::io::Result<()> {
    if !cfg!(windows) {
        return Ok(());
    }
    let data = data.to_owned();
    tokio::task::spawn_blocking(move || {
        if !platform::dir_is_private(&data)? {
            platform::make_private_dir(&data)?;
        }
        platform::check_private_tree(&data, false)
    })
    .await
    .map_err(std::io::Error::other)?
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
    // Only ever open or print our own kind of file in our own run folder,
    // whoever answered (security review finding 1, re-review S2).
    let Some(file) = our_boot_file(run, &file) else {
        return Err(ServeError::NoAnswer(
            "its answer isn't a boot file in this data folder".into(),
        ));
    };
    if browser {
        open_in_browser(&file)?;
    }
    Ok(Outcome::AskedRunning { file })
}

/// The boot file an answer names, as `<run>/<name>`: only the answer's
/// file name is read, and it must be `boot-<16 lowercase hex>.html`. The
/// answer's folder is never touched (on Windows, a `\\host\share` path
/// would make an SMB connection), and the result is a regular file in our
/// own `run`, not a link.
fn our_boot_file(run: &Path, answer: &Path) -> Option<PathBuf> {
    let name = answer.file_name()?.to_str()?;
    let hex = name.strip_prefix("boot-")?.strip_suffix(".html")?;
    let named = hex.len() == 16 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let file = run.join(name);
    (named && std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file())).then_some(file)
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

/// The OS's opener for a boot file (`open`, `explorer`, `xdg-open`): its
/// only argument is the file's path, never the token (04 M2: no secret in
/// argv).
fn opener(file: &Path) -> std::process::Command {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let mut cmd = std::process::Command::new(program);
    cmd.arg(file);
    cmd
}

/// Opens a boot file with [`opener`].
pub fn open_in_browser(file: &Path) -> std::io::Result<()> {
    opener(file)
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

    /// Phase 14 decision 6: an ordinary user runs; a chosen elevation
    /// (sudo, "Run as administrator") is refused unless allowed; one with
    /// no ordinary alternative warns.
    #[test]
    fn d6_admin_rule() {
        use Privilege::{Elevated, ElevatedByChoice, Normal};
        for allowed in [false, true] {
            assert_eq!(admin_rule(Normal, allowed), AdminRule::Run);
            assert_eq!(admin_rule(Elevated, allowed), AdminRule::Warn);
        }
        assert_eq!(admin_rule(ElevatedByChoice, false), AdminRule::Refuse);
        assert_eq!(admin_rule(ElevatedByChoice, true), AdminRule::Warn);
        assert!(admin_text(Normal).is_empty());
        for p in [Elevated, ElevatedByChoice] {
            assert!(
                admin_text(p).contains("doesn't need to") || admin_text(p).contains("It works")
            );
            assert!(!admin_text(p).contains(ALLOW_ADMIN_VAR));
        }
    }

    /// 04 M2: the opener's argv is the boot file's path and nothing else.
    #[test]
    fn m2_opener_gets_only_the_path() {
        let file = Path::new("run/boot-0123456789abcdef.html");
        let cmd = opener(file);
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(args, [file.as_os_str()]);
    }

    /// Security review finding 1 and re-review S2: only `<run>/boot-<16
    /// hex>.html`, a regular file, is opened or printed, and only the
    /// answer's file name is used, never its folder.
    #[test]
    fn f_only_our_boot_files_are_opened() {
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path().join("run");
        std::fs::create_dir(&run).unwrap();
        let good = run.join("boot-0123456789abcdef.html");
        std::fs::write(&good, b"x").unwrap();
        assert_eq!(our_boot_file(&run, &good), Some(good.clone()));
        // Another folder in the answer is ignored: the file is ours.
        let elsewhere = dir.path().join("elsewhere");
        for answer in [
            elsewhere.join("boot-0123456789abcdef.html"),
            run.join("missing").join("boot-0123456789abcdef.html"),
        ] {
            assert_eq!(our_boot_file(&run, &answer), Some(good.clone()));
        }
        assert!(!elsewhere.exists());
        for name in ["boot-0123456789ABCDEF.html", "boot-0123.html", "evil.exe"] {
            std::fs::write(run.join(name), b"x").unwrap();
            assert_eq!(our_boot_file(&run, &run.join(name)), None, "{name}");
        }
        // Well named, but not in our run folder.
        assert_eq!(
            our_boot_file(&run, &run.join("boot-1111111111111111.html")),
            None
        );
        // A share: on unix one odd file name, on Windows our own file.
        let share = Path::new(r"\\server\share\boot-0123456789abcdef.html");
        let got = our_boot_file(&run, share);
        assert!(got.is_none() || got.as_ref() == Some(&good), "{got:?}");
        #[cfg(unix)]
        {
            let link = run.join("boot-fedcba9876543210.html");
            std::os::unix::fs::symlink(&good, &link).unwrap();
            assert_eq!(our_boot_file(&run, &link), None);
        }
    }

    /// 01 §6.4: the boot file only sends the browser on; no script.
    #[test]
    fn f_boot_file_is_a_plain_redirect() {
        let html = boot_html("http://127.0.0.1:1/boot#t=abc");
        assert!(html.contains("http-equiv=\"refresh\""));
        assert!(html.contains("content=\"no-referrer\""));
        assert!(!html.contains("<script"));
    }
}

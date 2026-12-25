//! The service's shared state.

use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Bytes;

use crate::changes::ChangeLog;
use crate::code::PreviewCode;
use crate::live::Live;
use crate::session::Sessions;
use crate::workspace::Workspace;

/// Everything a handler can reach.
#[derive(Debug)]
pub struct AppState {
    /// The listening port.
    pub port: u16,
    /// The one accepted `Host`: `127.0.0.1:<port>` (04 M1).
    pub host: String,
    /// The one accepted `Origin`: `http://127.0.0.1:<port>`.
    pub origin: String,
    /// Boot tokens and sessions.
    pub sessions: Sessions,
    /// The change feed.
    pub changes: Arc<ChangeLog>,
    /// The workspace service.
    pub workspace: Arc<Workspace>,
    /// The addresses that are on the site now (DEC-35).
    pub live: Live,
    /// `<data>/run`: the lock, the socket and boot files.
    pub run_dir: PathBuf,
    /// The `render-core.wasm` the binary embeds: served to the preview
    /// worker under `/p/{cap}/` (01 §6.2) and loaded by the workspace.
    pub render_core: Arc<[u8]>,
    /// The preview's glue and package files, in memory (phase 15
    /// decision D).
    pub code: PreviewCode,
    /// The preview worker's and frame's scripts the binary embeds.
    pub scripts: PreviewScripts,
    /// The test-only dev pages the binary embeds (phase 15 decision G).
    #[cfg(feature = "dev-pages")]
    pub dev_pages: crate::dev_pages::DevPages,
}

/// The preview's own scripts (01 §7.3, §7.4; phase 15), built from
/// `ui/preview-worker` and embedded by the binary. Empty in a build made
/// before `cargo xtask ui build`, and in tests that don't set them: their
/// routes are then 404.
#[derive(Debug, Clone, Default)]
pub struct PreviewScripts {
    /// The worker, served at `/ui/worker/preview.js`.
    pub worker: Bytes,
    /// The frame's bootstrap, served at `/p/{cap}/frame.js`.
    pub frame: Bytes,
}

impl PreviewScripts {
    /// The scripts a binary embeds.
    pub fn from_static(worker: &'static [u8], frame: &'static [u8]) -> Self {
        Self {
            worker: Bytes::from_static(worker),
            frame: Bytes::from_static(frame),
        }
    }
}

impl AppState {
    /// The state of a service listening on `port`.
    pub fn new(
        port: u16,
        workspace: Arc<Workspace>,
        run_dir: PathBuf,
        render_core: Arc<[u8]>,
    ) -> Self {
        Self {
            port,
            host: format!("127.0.0.1:{port}"),
            origin: format!("http://127.0.0.1:{port}"),
            sessions: Sessions::new(),
            changes: Arc::clone(workspace.changes()),
            workspace,
            live: Live::default(),
            run_dir,
            render_core,
            code: PreviewCode::default(),
            scripts: PreviewScripts::default(),
            #[cfg(feature = "dev-pages")]
            dev_pages: crate::dev_pages::DevPages::default(),
        }
    }
}

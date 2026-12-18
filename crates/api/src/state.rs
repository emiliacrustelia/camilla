//! The service's shared state.

use std::path::PathBuf;
use std::sync::Arc;

use crate::changes::ChangeLog;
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
    /// `<data>/run`: the lock, the socket and boot files.
    pub run_dir: PathBuf,
}

impl AppState {
    /// The state of a service listening on `port`.
    pub fn new(port: u16, workspace: Arc<Workspace>, run_dir: PathBuf) -> Self {
        Self {
            port,
            host: format!("127.0.0.1:{port}"),
            origin: format!("http://127.0.0.1:{port}"),
            sessions: Sessions::new(),
            changes: Arc::clone(workspace.changes()),
            workspace,
            run_dir,
        }
    }
}

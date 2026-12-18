//! The module host: runs `render-core.wasm` and module components in
//! wasmtime (01 §1.1, §2, §3.5, §4.2–§4.4; 04 M8, M9, M11, M14).
//!
//! - [`engine`]: the one `Engine` and its M14 `Config`;
//! - [`ticker`]: the epoch ticker that drives every deadline;
//! - [`pool`]: the bounded pool that runs calls;
//! - [`cache`]: precompiled components, read only from the editor's cache;
//! - [`codes`] and [`limits`]: the diagnostic codes and the one budget;
//! - [`limiter`]: the memory limiter that records `E-BUDGET-MEMORY`;
//! - [`rc`]: render-core in its own Store;
//! - [`transpile`]: browser glue for the preview worker (01 §1.3, §3.5).

pub mod cache;
pub mod codes;
pub mod engine;
pub mod limiter;
pub mod limits;
pub mod linker;
pub mod pool;
pub mod rc;
pub mod ticker;
pub mod transpile;

// Packages, registry and site lock (phase 07 tasks 5, 7).
pub mod install;
pub mod package;
pub mod registry;
pub mod sitelock;

pub use engine::HostEngine;

/// What can go wrong in the host itself, as opposed to diagnostics about a
/// module or a site.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum HostError {
    /// wasmtime refused to compile, link or run something.
    #[error("wasmtime: {0:#}")]
    Wasmtime(#[from] wasmtime::Error),
    /// The Store failed.
    #[error(transparent)]
    Store(#[from] store::Error),
    /// A host thread could not be started.
    #[error("cannot start a host thread: {0}")]
    Thread(String),
    /// The call pool's queue is full.
    #[error("the call pool is busy; try again")]
    PoolBusy,
    /// A host call panicked (a bug in the host, never in a module).
    #[error("a host call panicked")]
    CallPanicked,
    /// An invariant of the host itself failed.
    #[error("internal: {0}")]
    Internal(String),
}

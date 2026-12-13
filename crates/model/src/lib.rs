//! Shared data types: entry IDs, paths, headers, diagnostics, manifests, the
//! site lock and site config (01 §1.2, §2.1, §5.1). No I/O; builds for
//! `wasm32-unknown-unknown`.
//!
//! `render-core` depends only on this crate (01 §1.2 layering rule), so
//! nothing here reads files, clocks or randomness, and every map that can
//! reach output is ordered.

pub mod entry;
pub mod fields;
pub mod module_id;
pub mod path;

pub use entry::{EntryId, EntryIdError, EntryPath, EntryPathError};
pub use module_id::{ModuleId, ModuleIdError, ModuleRef, ModuleRefError};
pub use path::{PathError, SafePath, fold};

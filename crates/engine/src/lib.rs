//! The full site build (02 §2.2, §2.3, §3.4; 01 §3.4, §3.6, §8; DEC-14 D5,
//! D9; 04 M8, M9, M12).
//!
//! - [`gather`] reads everything a build needs: the workspace's `_source/`,
//!   the site lock and the locked packages, re-hashed (04 M11).
//! - [`build`] renders the site from that, synchronously, on one module
//!   host: every published entry, its page, host outputs and copies.
//! - [`media`]: which files may be published next to a page, their type,
//!   size and dimensions, and the size limits (R6, R7, DEC-15; plan-13 C).
//! - [`tree`]: the output tree and its git blob and tree ids (02 §3.4).

pub mod codes;
pub mod media;
mod site;
mod snapshot;
mod strip;
pub mod tree;
mod workspace;

pub use site::{BUILD_JSON, Built, CHECK_PLAN_JSON, SITE_DIR, build};
pub use snapshot::{editor_snapshot, file_item, manifest_item, publish_snapshot};
pub use strip::strip_metadata;
pub use workspace::{
    CONFIG_PATH, Inputs, LOCK_PATH, LockedModule, SOURCE_DIR, Workspace, gather, is_entry_file,
};

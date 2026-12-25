//! The full site build (02 §2.2, §2.3, §3.4; 01 §3.4, §3.6, §8; DEC-14 D5,
//! D9; 04 M8, M9, M12).
//!
//! - [`gather`] reads everything a build needs: the workspace's `_source/`,
//!   the site lock and the locked packages, re-hashed (04 M11).
//! - [`build`] renders the site from that, synchronously, on one module
//!   host: every published entry, its page, host outputs and copies.
//! - [`media`]: which files may be published next to a page, their type,
//!   size and dimensions, and the size limits (R6, R7, DEC-15; plan-13 C).
//! - [`relocate`]: moving an entry with its media (DEC-35).
//! - [`tree`]: the output tree and its git blob and tree ids (02 §3.4).

pub mod codes;
pub mod media;
pub mod relocate;
mod site;
mod snapshot;
mod strip;
pub mod tree;
mod workspace;

/// The photo-metadata scanner and stripper the build and `strip_metadata`
/// use, for the editor's upload findings and strip options (D10, DEC-19;
/// phase 14 task 8), so the service reads them exactly as the build does.
pub use media_meta;
pub use site::{BUILD_JSON, Built, CHECK_PLAN_JSON, SITE_DIR, build};
pub use snapshot::{editor_snapshot, file_item, manifest_item, publish_snapshot};
pub use strip::strip_metadata;
pub use workspace::{
    CONFIG_PATH, Inputs, LOCK_PATH, LockedModule, SOURCE_DIR, Workspace, gather, is_entry_file,
};

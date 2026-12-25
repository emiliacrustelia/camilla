//! Shared data types: entry IDs, paths, headers, diagnostics, manifests, the
//! site lock and site config (01 §1.2, §2.1, §5.1). No I/O; builds for
//! `wasm32-unknown-unknown`.
//!
//! `render-core` depends only on this crate (01 §1.2 layering rule), so
//! nothing here reads files, clocks or randomness, and every map that can
//! reach output is ordered.

pub mod aux_name;
pub mod checks;
pub mod diagnostic;
pub mod effective;
pub mod entry;
pub mod excerpt_files;
pub mod fields;
pub mod header;
pub mod header_edit;
pub mod lock;
pub mod manifest;
pub mod media_ref;
pub mod module_id;
pub mod path;
pub mod site_config;
mod slug;
mod toml_util;
pub mod validate;

pub use checks::{BASELINE, CRITERIA, Criterion, STANDARD_SLOTS};
pub use diagnostic::{ByteRange, ByteRangeError, Diagnostic, Origin, OriginError, Severity};
pub use entry::{
    EntryId, EntryIdError, EntryLocation, EntryPath, EntryPathError, in_drafts_folder,
};
pub use header::{
    Header, HeaderDate, HeaderDecls, HeaderKeyDecl, HeaderKeyType, PartNumber, SiteFields,
    check_module_keys,
};
pub use lock::{LockError, LockRow, LockSource, ModulesLock};
pub use manifest::{Manifest, SUPPORTED_EDITOR_API, SUPPORTED_HOST_API};
pub use module_id::{ModuleId, ModuleIdError, ModuleRef, ModuleRefError};
pub use path::{PathError, SafePath, fold};
pub use site_config::{CitationStyle, LangTag, SiteConfig, SiteConfigError, SiteUrl};
pub use validate::{ModuleSource, ValidationContext, validate_manifest};

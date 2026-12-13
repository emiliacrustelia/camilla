//! The snapshot and delta formats (WIT `snapshot.load`, `snapshot.apply-delta`;
//! 01 §3.1 row "SiteIndex", §7.2; DEC-10, 05 S1). JSON, versioned.
//!
//! ```json
//! { "version": 1, "profile": "editor",
//!   "entries": [{ "path": "_source/blog/on-margins.md", "source": "+++\n…" }],
//!   "config": "url = …", "lock": "version = 1\n…",
//!   "manifests": [{ "id": "core.blog", "version": "1.0.0", "source": "…" }],
//!   "files": ["_source/blog/margin.png", "_source/_site/config.toml"] }
//! ```
//!
//! - `profile`: `editor` (the preview: drafts are visible) or `publish`
//!   (drafts are absent, DEC-14 D9).
//! - `entries[].path` and `files[]` are repository paths under `_source/`
//!   (R4, DEC-15); every one must be a [`model::SafePath`], and an entry path
//!   must map to an entry ([`model::EntryPath::from_source_file`]).
//! - `config` and `lock` are the texts of `_source/_site/config.toml` and
//!   `modules.lock`, or `null`.
//! - `files` lists every file under `_source/` the publish view classifies
//!   (entry files may be listed too).
//!
//! Version 1 leaves room for optional fields that later phases add
//! (references in phase 10, anchors in 11, asset metadata in 13). Unknown
//! fields are refused, so a host that sends a field this version doesn't
//! know fails loudly instead of being half understood.
//!
//! A delta is `{ "version": 1, "ops": [ … ] }` with the ops `put-entry`,
//! `remove-entry`, `put-config`, `put-lock`, `put-manifest`,
//! `remove-manifest` and `put-files` (the whole list). Applying a delta
//! leaves the state exactly as loading the resulting snapshot would.

use serde::Deserialize;

/// The snapshot and delta format version this render-core reads.
pub const VERSION: u32 = 1;

/// Who the SiteIndex is for (DEC-14 D9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IndexProfile {
    /// The editor's preview: every entry, drafts included.
    Editor,
    /// The site build: `draft = true` entries are absent (04 M12(a), T4.7).
    Publish,
}

/// One entry file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntryFile {
    /// `_source/<path>.md`, root `_source/index.md`.
    pub path: String,
    /// The file's text.
    pub source: String,
}

/// One module manifest.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestFile {
    /// The module id, `core.blog`.
    pub id: String,
    /// The module version, `1.0.0`.
    pub version: String,
    /// The `module.toml` text.
    pub source: String,
}

/// A full snapshot (`snapshot.load`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    /// Always [`VERSION`].
    pub version: u32,
    /// Editor or publish.
    pub profile: IndexProfile,
    /// The entry files.
    #[serde(default)]
    pub entries: Vec<EntryFile>,
    /// `_source/_site/config.toml`, if any.
    #[serde(default)]
    pub config: Option<String>,
    /// `_source/_site/modules.lock`, if any.
    #[serde(default)]
    pub lock: Option<String>,
    /// The manifests of the locked modules.
    #[serde(default)]
    pub manifests: Vec<ManifestFile>,
    /// Every file under `_source/` (repository paths).
    #[serde(default)]
    pub files: Vec<String>,
}

/// One change in a delta.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Op {
    /// Adds or replaces an entry.
    PutEntry {
        /// `_source/<path>.md`.
        path: String,
        /// The file's text.
        source: String,
    },
    /// Removes an entry that exists.
    RemoveEntry {
        /// `_source/<path>.md`.
        path: String,
    },
    /// Replaces the site config.
    PutConfig {
        /// The `config.toml` text.
        source: String,
    },
    /// Replaces the module lock.
    PutLock {
        /// The `modules.lock` text.
        source: String,
    },
    /// Adds or replaces a manifest.
    PutManifest {
        /// The module id.
        id: String,
        /// The module version.
        version: String,
        /// The `module.toml` text.
        source: String,
    },
    /// Removes a manifest that exists.
    RemoveManifest {
        /// The module id.
        id: String,
        /// The module version.
        version: String,
    },
    /// Replaces the whole file list.
    PutFiles {
        /// Every file under `_source/`.
        files: Vec<String>,
    },
}

/// A delta (`snapshot.apply-delta`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delta {
    /// Always [`VERSION`].
    pub version: u32,
    /// The changes, applied in order.
    pub ops: Vec<Op>,
}

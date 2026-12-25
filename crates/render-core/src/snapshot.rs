//! The snapshot and delta formats (WIT `snapshot.load`, `snapshot.apply-delta`;
//! 01 §3.1 row "SiteIndex", §7.2; DEC-10, 05 S1). JSON, versioned.
//!
//! ```json
//! { "version": 1, "profile": "editor",
//!   "entries": [{ "path": "_source/blog/on-margins.md", "source": "+++\n…" }],
//!   "config": "url = …", "lock": "version = 1\n…",
//!   "manifests": [{ "id": "core.blog", "version": "1.0.0", "source": "…",
//!                   "assets": [{ "path": "icons/rss.svg", "bytes": 412,
//!                                "mime": "image/svg+xml", "width": 16, "height": 16 }] }],
//!   "files": ["_source/_site/config.toml",
//!             { "path": "_source/blog/margin.png", "bytes": 12345,
//!               "mime": "image/png", "width": 800, "height": 600 }] }
//! ```
//!
//! - `profile`: `editor` (the editor service's own view: drafts are
//!   visible), `publish` (drafts are absent, DEC-14 D9) or `preview` (the
//!   browser preview, phase 15: drafts visible as in `editor`, and pages
//!   assemble in render-core's preview output profile, 01 §7.5).
//! - `prefix` (`preview` only, and required there): the capability prefix
//!   the preview's resources load from, `/p/<cap>/` (01 §6.2). Any other
//!   profile with a `prefix` is refused.
//! - `entries[].path` and `files[]` are repository paths under `_source/`
//!   (R4, DEC-15); every one must be a [`model::SafePath`], and an entry path
//!   must map to an entry ([`model::EntryLocation::from_source_file`]).
//! - `config` and `lock` are the texts of `_source/_site/config.toml` and
//!   `modules.lock`, or `null`.
//! - `files` lists every file under `_source/` the publish view classifies
//!   (entry files may be listed too). An item is the path alone, or an
//!   object with the file's metadata ([`FileInfo`]; phase 13, 01 §3.4: "the
//!   browser reads them from the snapshot"): `bytes`, `mime`, and `width`
//!   and `height` in pixels when the host could read them from the file's
//!   header, and `sha256` (lowercase hex, phase 15) when it read the bytes.
//!   `assets.resolve` answers only for a file with metadata, and an image's
//!   dimensions become its `width` and `height` (R7).
//! - `manifests[].assets` (optional) lists the module's assets with their
//!   metadata (requirement M5, 01 §3.4). Each `path` is relative to the
//!   module package's root, a [`model::SafePath`], and is exactly what
//!   `module:<path>` names.
//! - A path listed twice with different metadata is refused, and so are a
//!   `mime` that isn't a bare `type/subtype` and a `sha256` that isn't 64
//!   lowercase hex digits.
//!
//! Version 1 leaves room for optional fields that later phases add
//! (references in phase 10, anchors in 11, asset metadata in 13). Unknown
//! fields are refused, so a host that sends a field this version doesn't
//! know fails loudly instead of being half understood.
//!
//! A delta is `{ "version": 1, "ops": [ … ] }` with the ops `put-entry`,
//! `remove-entry`, `put-config`, `put-lock`, `put-manifest` (with optional
//! `assets`, as in a manifest item), `remove-manifest` and `put-files` (the
//! whole list, items as in `files`). Applying a delta leaves the state
//! exactly as loading the resulting snapshot would.

use std::fmt;

use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, Visitor};

/// The snapshot and delta format version this render-core reads.
pub const VERSION: u32 = 1;

/// Who the SiteIndex is for (DEC-14 D9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IndexProfile {
    /// The editor service's view: every entry, drafts included.
    Editor,
    /// The site build: `draft = true` entries are absent (04 M12(a), T4.7).
    Publish,
    /// The browser preview (phase 15; 01 §7.5): every entry, drafts
    /// included, as in [`Self::Editor`], and `build.instance` and
    /// `build.assemble-page` answer in the preview output profile. Only the
    /// preview worker loads one; the engine never makes one, so no page
    /// assembled from drafts can reach `site/` (DEC-25, DEC-14 D9).
    Preview,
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
    /// The module's assets, paths relative to its package root
    /// (requirement M5; phase 13).
    #[serde(default)]
    pub assets: Vec<FileInfo>,
}

/// A file and its metadata (phase 13; 01 §3.4, R7), as the host read it:
/// render-core sniffs nothing.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileInfo {
    /// The path: `_source/…` in `files`, package-relative in a manifest's
    /// `assets`.
    pub path: String,
    /// Its size in bytes.
    pub bytes: u64,
    /// Its media type, a bare `type/subtype` (`image/png`).
    pub mime: String,
    /// Its width in pixels, for an image whose header gives it.
    #[serde(default)]
    pub width: Option<u32>,
    /// Its height in pixels, for an image whose header gives it.
    #[serde(default)]
    pub height: Option<u32>,
    /// The lowercase hex sha256 of its bytes, when the host read them
    /// (phase 15; DEC-14 D6): the preview names a medium by it,
    /// `/p/{cap}/media/<sha256>`, and a rewrite that keeps the size (a
    /// lossless metadata strip) still changes the item.
    #[serde(default)]
    pub sha256: Option<String>,
}

/// One `files` item: the path alone, or the path with its metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileItem {
    /// The path only.
    Path(String),
    /// The path and its metadata.
    Meta(FileInfo),
}

impl FileItem {
    /// The item's path.
    pub fn path(&self) -> &str {
        match self {
            Self::Path(p) => p,
            Self::Meta(m) => &m.path,
        }
    }
}

impl<'de> Deserialize<'de> for FileItem {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Item;
        impl<'de> Visitor<'de> for Item {
            type Value = FileItem;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a path, or an object with path, bytes, mime, and width and height")
            }

            fn visit_str<E: de::Error>(self, s: &str) -> Result<FileItem, E> {
                Ok(FileItem::Path(s.to_owned()))
            }

            fn visit_string<E: de::Error>(self, s: String) -> Result<FileItem, E> {
                Ok(FileItem::Path(s))
            }

            // An object reads as a `FileInfo`, so its errors (an unknown
            // field, a missing `bytes`) name the field.
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<FileItem, A::Error> {
                FileInfo::deserialize(de::value::MapAccessDeserializer::new(map))
                    .map(FileItem::Meta)
            }
        }
        d.deserialize_any(Item)
    }
}

/// A full snapshot (`snapshot.load`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    /// Always [`VERSION`].
    pub version: u32,
    /// Editor, publish or preview.
    pub profile: IndexProfile,
    /// The capability prefix, `/p/<cap>/`: `preview` only, and required
    /// there (phase 15).
    #[serde(default)]
    pub prefix: Option<String>,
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
    /// Every file under `_source/` (repository paths), with its metadata
    /// where the host has it.
    #[serde(default)]
    pub files: Vec<FileItem>,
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
    /// Adds or replaces a manifest, with its assets.
    PutManifest {
        /// The module id.
        id: String,
        /// The module version.
        version: String,
        /// The `module.toml` text.
        source: String,
        /// The module's assets (phase 13), as in [`ManifestFile::assets`].
        #[serde(default)]
        assets: Vec<FileInfo>,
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
        /// Every file under `_source/`, items as in [`Snapshot::files`].
        files: Vec<FileItem>,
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

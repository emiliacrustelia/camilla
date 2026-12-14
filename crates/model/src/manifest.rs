//! The module manifest, `module.toml` (01 §2.1, M1–M7, A5, A7, P5; decisions
//! D1 and D8 of 2026-12-13).
//!
//! Every table refuses unknown keys (D8), so later additions (such as
//! re-enabling or loosening a check) can't be misread by an older editor.
//! Absent optional tables take their defaults. The pure install-time rules
//! live in [`crate::validate`].

use std::collections::BTreeMap;

use semver::{Version, VersionReq};
use serde::Deserialize;

use crate::diagnostic::{Diagnostic, Origin};
use crate::header::{HeaderDecls, HeaderKeyDecl};
use crate::module_id::ModuleId;
use crate::path::SafePath;
use crate::toml_util::describe_error;

/// The manifest's TOML or shape is wrong, an id or a version doesn't parse,
/// or a key is unknown (01 §2.1, D8).
pub const E_MANIFEST_SYNTAX: &str = "E-MANIFEST-SYNTAX";

/// The WIT host API version this editor implements (`site:module@0.1.0`,
/// 01 §4.1). A manifest's `host-api` range must match it.
///
/// Placeholder: phase 06/07 sets the real value (and the previous-minor
/// adapters of 01 §2.3).
pub const SUPPORTED_HOST_API: Version = Version::new(0, 1, 0);

/// The editor API versions this editor supports (01 §2.3: unsupported
/// versions are refused).
///
/// Placeholder: phase 06/07 sets the real list.
pub const SUPPORTED_EDITOR_API: &[u32] = &[1];

/// The default `limits.deadline-ms` (01 §2.1, §4.3).
pub const DEFAULT_DEADLINE_MS: u32 = 2000;

/// The largest `limits.deadline-ms` (01 §2.1, §4.3).
pub const MAX_DEADLINE_MS: u32 = 10_000;

/// A parsed `module.toml` (01 §2.1).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Manifest {
    /// `[module]`: identity, parent, host API, content format.
    pub module: ModuleSection,
    /// `[editor]` (M1a, DEC-4); absent means the generated form or the
    /// parent's element.
    #[serde(default)]
    pub editor: Option<EditorSection>,
    /// `[renderer]`; absent means the parent's (a root module must have one,
    /// D8).
    #[serde(default)]
    pub renderer: Option<RendererSection>,
    /// `[limits]` (01 §4.3).
    #[serde(default)]
    pub limits: Limits,
    /// `[[libraries]]` (M1b).
    #[serde(default)]
    pub libraries: Vec<Library>,
    /// `[header]`: `"<ns>.<key>"` → declaration (A7, D1).
    #[serde(default)]
    pub header: BTreeMap<String, HeaderKeyDecl>,
    /// `[checks]` (P5).
    #[serde(default)]
    pub checks: ChecksSection,
    /// `[slots]` (A5).
    #[serde(default)]
    pub slots: SlotsSection,
    /// `[[contributions]]` (A5).
    #[serde(default)]
    pub contributions: Vec<Contribution>,
    /// `[capabilities]` (01 §4.2).
    #[serde(default)]
    pub capabilities: Capabilities,
}

/// `[module]` (01 §2.1, §2.3).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct ModuleSection {
    /// The module id (D1); `core.*` only for built-ins (04 M11).
    pub id: ModuleId,
    /// The module's semver version (01 §2.3).
    pub version: Version,
    /// The single parent (M5).
    #[serde(default)]
    pub parent: Option<ParentRef>,
    /// Whether the module's pages need JavaScript (M7). `None` when the
    /// manifest doesn't say, so an absent value is inherited (01 §2.4);
    /// [`ModuleSection::requires_js`] gives the value with its default.
    #[serde(default, rename = "requires-js")]
    pub requires_js_set: Option<bool>,
    /// The WIT host API range, e.g. `^0.1`.
    pub host_api: VersionReq,
    /// The content format of its entries, e.g. `recipe/1`.
    pub format: String,
}

/// `parent = { id, version }` (M5).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct ParentRef {
    /// The parent's id (may be `core.*`).
    pub id: ModuleId,
    /// The accepted parent versions.
    pub version: VersionReq,
}

/// `[editor]` (M1a, DEC-4).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct EditorSection {
    /// How the editor is built.
    pub mode: EditorMode,
    /// The custom element's tag name; absent means `<ek-form>` or the
    /// parent's element.
    #[serde(default)]
    pub element: Option<String>,
    /// The editor script in the package.
    #[serde(default)]
    pub script: Option<SafePath>,
    /// The integer editor API version (01 §2.3).
    pub editor_api: u32,
    /// Isolation of the editor element; `frame` is refused in v1 (D8).
    #[serde(default)]
    pub isolation: Isolation,
}

/// `editor.mode` (M1a).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum EditorMode {
    /// The generated form only.
    #[serde(rename = "generated")]
    Generated,
    /// The generated form with custom widgets.
    #[serde(rename = "generated+widgets")]
    GeneratedWidgets,
    /// A fully custom editor element.
    #[serde(rename = "custom")]
    Custom,
}

/// `editor.isolation` (SEC5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Isolation {
    /// Runs in the editor page (v1).
    #[default]
    None,
    /// In a sandboxed frame, once the shim exists; refused in v1 (D8).
    Frame,
}

/// `[renderer]`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct RendererSection {
    /// The component in the package, e.g. `renderer.wasm`.
    pub wasm: SafePath,
    /// The component's sha256, checked at install and every load (04 M11).
    pub sha256: String,
}

/// `[limits]` (01 §4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Limits {
    /// The deadline per top-level call, in ms, as written: 1–10,000 (D8).
    /// `None` when absent, so a child inherits its parent's (01 §2.4);
    /// [`Limits::deadline_ms`] gives the value with its default, 2000.
    #[serde(default, rename = "deadline-ms")]
    pub deadline_ms_set: Option<u32>,
}

impl Limits {
    /// The deadline in ms, 2000 when the manifest sets none.
    pub fn deadline_ms(&self) -> u32 {
        self.deadline_ms_set.unwrap_or(DEFAULT_DEADLINE_MS)
    }
}

impl ModuleSection {
    /// Whether the module's pages need JavaScript; `false` when unset.
    pub fn requires_js(&self) -> bool {
        self.requires_js_set.unwrap_or(false)
    }
}

/// One `[[libraries]]` entry (M1b).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Library {
    /// The library's name, unique in the module; a child's same-name
    /// library replaces the parent's (01 §2.4).
    pub name: String,
    /// The ES-module bundle in the package.
    pub script: SafePath,
    /// Its style sheets.
    #[serde(default)]
    pub css: Vec<SafePath>,
    /// Custom elements the `module` sanitizer profile admits.
    #[serde(default)]
    pub custom_elements: Vec<String>,
    /// Whether the library needs JavaScript (05 B25).
    #[serde(default)]
    pub requires_js: bool,
}

/// `[checks]` (P5).
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct ChecksSection {
    /// Checks the module adds, each with a probe `checks/<id>.js` (P5b).
    #[serde(default)]
    pub add: Vec<String>,
    /// Waivers, each with a reason (P5c, P5d).
    #[serde(default)]
    pub waive: Vec<Waiver>,
}

/// One `[[checks.waive]]` entry (P5c, P5d).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Waiver {
    /// The waived check's id.
    pub check: String,
    /// The element exemption; absent means a page-wide waiver (D8).
    #[serde(default)]
    pub scope: Option<WaiverScope>,
    /// Why; shown in the check report. A missing reason reads as empty, so
    /// validation reports it with its own code.
    #[serde(default)]
    pub reason: String,
}

/// `scope = { selector }`: exempts matching elements only (P5d, 02 §4.4).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct WaiverScope {
    /// A CSS selector.
    pub selector: String,
}

/// `[slots]` (A5).
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct SlotsSection {
    /// Inner slots the module's pages expose (01 §3.2 step 1).
    #[serde(default)]
    pub provides: Vec<String>,
}

/// One `[[contributions]]` entry (A5, 01 §2.1, D8).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Contribution {
    /// Unique in the module, so config overrides can hide or move it (D8).
    pub name: String,
    /// The slot it fills.
    pub slot: String,
    /// The item kind.
    pub item: ContributionItem,
    /// `rel` of a `head-link`.
    #[serde(default)]
    pub rel: Option<String>,
    /// `type` of a `head-link`.
    #[serde(default)]
    pub mime: Option<String>,
    /// The URL; may use `{instance}` and `{title}`.
    pub href: String,
    /// The visible label (`link`) or title (`head-link`); may use
    /// `{instance}` and `{title}` (the title part as plain text, D8).
    #[serde(default)]
    pub label: Option<String>,
    /// `module:<file>`, an asset of the module chain.
    #[serde(default)]
    pub icon: Option<String>,
    /// Which pages get it; absent means every page (D8).
    #[serde(default)]
    pub target: Option<ContributionTarget>,
    /// Sort key within the slot; ties break on module id, instance path,
    /// then name (D8).
    #[serde(default)]
    pub order: Option<i32>,
    /// Dropped with a warning on pages that don't require JavaScript (M7).
    #[serde(default)]
    pub requires_js: bool,
}

/// `item` of a contribution (A5: v1 items are structured).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ContributionItem {
    /// A `<link>` in the page head; only in `head-links` (D8).
    HeadLink,
    /// A visible link; never in `head-links`.
    Link,
}

/// `target = { modules }`: pages of these modules and their descendants
/// (D8).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct ContributionTarget {
    /// The targeted module ids.
    pub modules: Vec<ModuleId>,
}

/// `[capabilities]`: the import list is the permission list (01 §4.2).
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Capabilities {
    /// The WIT interfaces the host links.
    #[serde(default)]
    pub imports: Vec<Capability>,
}

/// One importable host interface (01 §4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Capability {
    /// Markdown, annotations, citations.
    Content,
    /// Read-only site summaries, headers, config.
    Site,
    /// Media and module assets.
    Assets,
    /// Same-site fragments.
    Transclusion,
    /// Reporting diagnostics.
    Diagnostics,
    /// Delegation to the parent.
    Parent,
}

impl Manifest {
    /// Parses `module.toml`. TOML errors, shape errors, unknown keys and
    /// invalid ids or versions are one `E-MANIFEST-SYNTAX` diagnostic
    /// (origin host) carrying the parser's message (01 §2.1, D8).
    #[allow(
        clippy::result_large_err,
        reason = "called once per manifest; the error is the diagnostic the caller reports"
    )]
    pub fn parse(src: &str) -> Result<Self, Diagnostic> {
        toml::from_str(src).map_err(|e| {
            Diagnostic::error(
                E_MANIFEST_SYNTAX,
                format!("module.toml: {}", describe_error(src, &e)),
            )
            .with_origin(Origin::Host)
        })
    }

    /// The `[header]` declarations by namespace and key, for
    /// [`crate::header::check_module_keys`]. Keys that aren't
    /// `<ns>.<key>` are left out (validation reports them).
    pub fn header_decls(&self) -> HeaderDecls {
        let mut decls = HeaderDecls::new();
        for (full, decl) in &self.header {
            if let Some((ns, key)) = full.split_once('.') {
                decls
                    .entry(ns.to_owned())
                    .or_default()
                    .insert(key.to_owned(), *decl);
            }
        }
        decls
    }
}

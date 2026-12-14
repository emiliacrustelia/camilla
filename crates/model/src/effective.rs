//! The effective manifest of a module chain (01 §2.4; M5, M6, DEC-9).
//!
//! The host resolves the parent chain (missing parents, version ranges,
//! cycles and depth are its checks) and passes the manifests here, the
//! module first and the root last. [`fold`] applies 01 §2.4's table from
//! the root down:
//!
//! | Element | Rule |
//! |---|---|
//! | Renderer, editor element | own if present, else the nearest ancestor's |
//! | Libraries, slots, contributions | union, ancestors first; a same-name library is replaced by the descendant's |
//! | Assets | `module:` lookups try the module, then its ancestors ([`EffectiveManifest::chain`]) |
//! | `requires-js` | inherited; set to `false` only by a module with its own renderer |
//! | Checks | inherited; descendants add and waive |
//! | Header namespaces | union (validation already forbids retyping, DEC-20 D1) |
//! | Limits | own, else inherited |
//!
//! The field-schema row (add fields, never retype or remove) isn't folded
//! here: no document defines the schema JSON yet (01 §2.1 "JSON-Schema-like"),
//! so phase 07 leaves it open.

use std::collections::BTreeMap;

use semver::Version;

use crate::ModuleId;
use crate::header::HeaderKeyDecl;
use crate::manifest::{
    Contribution, DEFAULT_DEADLINE_MS, EditorSection, Library, Manifest, Waiver,
};

/// The longest chain, the module itself included (01 §2.4, §4.4).
pub const MAX_CHAIN_LEN: usize = 8;

/// A module's manifest folded with its ancestors'.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveManifest {
    /// The module.
    pub id: ModuleId,
    /// Its version.
    pub version: Version,
    /// The module, then each ancestor up to the root: the order of
    /// `module:` asset lookups (01 §2.4 "Assets").
    pub chain: Vec<ModuleId>,
    /// The module whose `renderer.wasm` runs for this one.
    pub renderer_owner: ModuleId,
    /// The editor section in effect and the module that declares it.
    pub editor: Option<(ModuleId, EditorSection)>,
    /// Libraries, ancestors first; each with the module that ships it.
    pub libraries: Vec<(ModuleId, Library)>,
    /// Inner slots the module's pages expose, ancestors first.
    pub slots_provided: Vec<String>,
    /// Contributions, ancestors first, with the declaring module.
    pub contributions: Vec<(ModuleId, Contribution)>,
    /// Whether pages need JavaScript (M7).
    pub requires_js: bool,
    /// Added check ids, ancestors first, with the declaring module.
    pub checks_added: Vec<(ModuleId, String)>,
    /// Waivers, ancestors first, with the declaring module.
    pub waivers: Vec<(ModuleId, Waiver)>,
    /// Header key declarations of the whole chain (`"<name>.<key>"`).
    pub header: BTreeMap<String, HeaderKeyDecl>,
    /// `limits.deadline-ms` in effect.
    pub deadline_ms: u32,
}

/// Why a chain can't be folded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FoldError {
    /// No manifests.
    #[error("the module chain is empty")]
    Empty,
    /// More than [`MAX_CHAIN_LEN`] modules.
    #[error("the chain of {0} has {1} modules; at most {MAX_CHAIN_LEN} are allowed")]
    TooDeep(ModuleId, usize),
    /// `chain[i]`'s parent isn't `chain[i + 1]`, or the root has a parent.
    #[error("{0}'s parent is {1}, but the chain gives {2}")]
    Broken(ModuleId, String, String),
    /// No module in the chain has a renderer.
    #[error("no module in {0}'s chain has a renderer")]
    NoRenderer(ModuleId),
    /// A module without its own renderer sets `requires-js = false` under an
    /// ancestor that requires JavaScript (01 §2.4).
    #[error(
        "{0} sets requires-js = false but has no renderer of its own; it inherits a renderer \
         that requires JavaScript"
    )]
    RequiresJsWithoutRenderer(ModuleId),
}

/// Folds `chain` (the module first, the root last) per 01 §2.4.
pub fn fold(chain: &[&Manifest]) -> Result<EffectiveManifest, FoldError> {
    let (first, _) = chain.split_first().ok_or(FoldError::Empty)?;
    let id = first.module.id.clone();
    if chain.len() > MAX_CHAIN_LEN {
        return Err(FoldError::TooDeep(id, chain.len()));
    }
    for (i, m) in chain.iter().enumerate() {
        let next = chain.get(i + 1).map(|p| p.module.id.as_str().to_owned());
        let parent = m.module.parent.as_ref().map(|p| p.id.as_str().to_owned());
        if parent != next {
            return Err(FoldError::Broken(
                m.module.id.clone(),
                parent.unwrap_or_else(|| "none".into()),
                next.unwrap_or_else(|| "none".into()),
            ));
        }
    }

    let mut renderer_owner = None;
    let mut editor = None;
    let mut libraries: Vec<(ModuleId, Library)> = Vec::new();
    let mut slots_provided: Vec<String> = Vec::new();
    let mut contributions = Vec::new();
    let mut requires_js = false;
    let mut checks_added = Vec::new();
    let mut waivers = Vec::new();
    let mut header = BTreeMap::new();
    let mut deadline_ms = DEFAULT_DEADLINE_MS;

    // From the root down, so a descendant's value overrides.
    for m in chain.iter().rev() {
        let mid = &m.module.id;
        if m.renderer.is_some() {
            renderer_owner = Some(mid.clone());
        }
        if let Some(e) = &m.editor {
            editor = Some((mid.clone(), e.clone()));
        }
        for lib in &m.libraries {
            match libraries.iter_mut().find(|(_, l)| l.name == lib.name) {
                Some(slot) => *slot = (mid.clone(), lib.clone()),
                None => libraries.push((mid.clone(), lib.clone())),
            }
        }
        for s in &m.slots.provides {
            if !slots_provided.contains(s) {
                slots_provided.push(s.clone());
            }
        }
        contributions.extend(m.contributions.iter().map(|c| (mid.clone(), c.clone())));
        if let Some(r) = m.module.requires_js_set {
            if !r && requires_js && m.renderer.is_none() {
                return Err(FoldError::RequiresJsWithoutRenderer(mid.clone()));
            }
            requires_js = r;
        }
        checks_added.extend(m.checks.add.iter().map(|c| (mid.clone(), c.clone())));
        waivers.extend(m.checks.waive.iter().map(|w| (mid.clone(), w.clone())));
        header.extend(m.header.iter().map(|(k, v)| (k.clone(), *v)));
        if let Some(d) = m.limits.deadline_ms_set {
            deadline_ms = d;
        }
    }

    Ok(EffectiveManifest {
        renderer_owner: renderer_owner.ok_or_else(|| FoldError::NoRenderer(id.clone()))?,
        chain: chain.iter().map(|m| m.module.id.clone()).collect(),
        version: first.module.version.clone(),
        id,
        editor,
        libraries,
        slots_provided,
        contributions,
        requires_js,
        checks_added,
        waivers,
        header,
        deadline_ms,
    })
}

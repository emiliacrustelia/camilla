//! Page assembly (01 §3.2 steps 1–8; phase 12): the host gives the
//! module's output for an entry and the shared files it publishes, and
//! render-core returns the whole document, its check-plan entry and its
//! warnings (WIT `build.assemble-page`, phase 12 decision A).
//!
//! - Step 1 sanitizes the module's page part with the `module` profile
//!   (04 M6), marks or unmarks its root for the noscript treatment (spec
//!   §3.9, requirement M7) and caps it at 16 MiB (04 M9).
//! - Step 2 fills the standard slots and the module's inner slots from
//!   the site's contributions (A5; [`slots`]).
//! - Step 3 writes the head (spec §3.9 N-META, AN20; [`head`]) with the
//!   meta CSP ([`csp`], 04 M7).
//! - Step 5 picks the shared files the page uses and makes their URLs
//!   page-relative (05 B9).
//! - Step 7 asserts the policy over the regions that vary (04 M6, T8.7).
//! - Step 8 writes the page's check-plan entry (P5; 01 §8).

pub mod csp;
mod head;
mod slots;

use model::Diagnostic;

/// `assemble-page` or `site-outputs` outside the publish profile (phase
/// 12 decision J; phase 06 note).
pub const E_ASSEMBLY_PROFILE: &str = "E-ASSEMBLY-PROFILE";
/// A shared file the page needs isn't in the host's table (decision B).
pub const E_ASSEMBLY_RESOURCE: &str = "E-ASSEMBLY-RESOURCE";
/// The page names a library its module chain doesn't declare, or one that
/// needs JavaScript on a page that doesn't (decision C; 05 B25).
pub const E_ASSEMBLY_LIBRARY: &str = "E-ASSEMBLY-LIBRARY";
/// A waiver the page's checks can't take: a non-waivable check, an unknown
/// id or no reason (decision G; P5).
pub const E_ASSEMBLY_WAIVER: &str = "E-ASSEMBLY-WAIVER";
/// A contribution that needs JavaScript, left off a page that doesn't
/// (A5, requirement M7; decision E).
pub const W_SLOT_NEEDS_JS: &str = "W-SLOT-NEEDS-JS";
/// A `config.toml [slots]` override that names no contribution or slot,
/// or would break the item rule; it is ignored (decision F).
pub const W_SLOTS_OVERRIDE: &str = "W-SLOTS-OVERRIDE";
/// Front matter `lang` that isn't a BCP 47 tag; the site's is used
/// (decision H).
pub const W_HEADER_LANG: &str = "W-HEADER-LANG";

/// A shared file the host publishes, by key (`lib:<module>/<file>`,
/// `rt:<name>`, `katex:css`, `media:<_source path>`), at its final
/// site-root-relative path (WIT `build.resource`; decision B).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    /// What it is.
    pub key: String,
    /// Where it is published, from the site root (`shared/rt/ann-focus.ab12cd.js`).
    pub path: String,
}

/// An assembled page (WIT `build.assembled`; decision A).
#[derive(Debug, Clone, PartialEq)]
pub struct Assembled {
    /// The page folder from the site root (`blog/on-margins/`, `""` for the
    /// root page).
    pub path: String,
    /// The whole document.
    pub html: String,
    /// The page's check-plan entry, as JSON (01 §8; decision G).
    pub plan: String,
    /// The shared files the page uses, from the site root, for `build.json`
    /// (02 §3.4).
    pub resources: Vec<String>,
    /// Warnings, such as a contribution left off (decision E).
    pub warnings: Vec<Diagnostic>,
}

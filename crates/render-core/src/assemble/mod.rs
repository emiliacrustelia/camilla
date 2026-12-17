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
mod plan;
mod resources;
mod slots;

use model::Diagnostic;
use model::aux_name::check_aux_name;
use model::effective::EffectiveManifest;

use crate::Output;
use crate::annotate::E_BUDGET;
use crate::diag::{E_SITE_FILE, E_SNAPSHOT, rc_error};
use crate::index::SiteIndex;
use crate::render::esc;
use crate::sanitize;
use crate::snapshot::IndexProfile;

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
/// An aux file name a module may not use (01 §2.6, 04 M8); the module
/// host refuses it first, and assembly checks again before anything is
/// written.
pub const E_AUX_NAME: &str = "E-AUX-NAME";

/// The most bytes an assembled page, or one aux file, may have (01 §4.3,
/// 04 M9; phase 12 decision J).
pub const MAX_OUTPUT_BYTES: usize = sanitize::MAX_INPUT_BYTES;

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

/// Assembles the page of the entry with ID `id` from its module's output
/// (01 §3.2; phase 12 decisions A–J). Publish profile only. An output
/// without a page (`core.feed`) gives an [`Assembled`] with an empty
/// `html` and a `null` plan: the host writes only its aux files.
pub(crate) fn assemble_page(
    index: &SiteIndex,
    id: &str,
    out: &Output,
    resources: &[Resource],
) -> Result<Assembled, Vec<Diagnostic>> {
    if index.profile != IndexProfile::Publish {
        return Err(vec![rc_error(
            E_ASSEMBLY_PROFILE,
            "pages are assembled only from a publish snapshot",
        )]);
    }
    let entry = index.by_id(id).ok_or_else(|| {
        vec![rc_error(
            E_SNAPSHOT,
            format!(
                "no published entry with ID '{}' is loaded",
                crate::truncate_id(id)
            ),
        )]
    })?;
    let effective = index.effective(entry).map_err(|d| vec![*d])?;
    check_aux(out)?;
    let path = match entry.path.as_str() {
        "" => String::new(),
        p => format!("{p}/"),
    };
    let Some(page) = &out.page else {
        return Ok(Assembled {
            path,
            html: String::new(),
            plan: "null".to_owned(),
            resources: Vec::new(),
            warnings: Vec::new(),
        });
    };
    let config = index.config.as_ref().ok_or_else(|| {
        vec![rc_error(
            E_SITE_FILE,
            "pages can't be assembled without a valid _source/_site/config.toml",
        )]
    })?;
    let (part, uses) = page_part(&page.main, effective).map_err(|d| vec![*d])?;
    let picked = resources::pick(&path, &uses, page, effective, resources)?;
    let head = head::head(&head::HeadIn {
        config,
        page: entry,
        meta: &page.head,
        requires_js: effective.requires_js,
        head_links: &[],
        stylesheets: &picked.stylesheets,
        resources,
    });
    let html = document(&Document {
        lang: head.lang.as_deref(),
        head: &head.head,
        requires_js: effective.requires_js,
        part: &part,
        scripts: &picked.scripts,
    });
    cap(&html, "the assembled page")?;
    let plan = plan::plan(&path, effective)?;
    Ok(Assembled {
        path,
        html,
        plan,
        resources: picked.used,
        warnings: head.warnings,
    })
}

/// The parts of a page's document.
struct Document<'a> {
    lang: Option<&'a str>,
    /// The contents of `<head>` (step 3).
    head: &'a str,
    requires_js: bool,
    /// The module's page part after step 1.
    part: &'a str,
    /// `<script>` elements (step 5).
    scripts: &'a [String],
}

/// Writes the page skeleton (phase 12 decision D: structure only, until
/// Designs 7 and 22), one element per line as the reference checker lays
/// out a page: the head, the noscript notice on a page that needs
/// JavaScript (spec §3.9), `<main>` around the module's part, then the
/// scripts.
fn document(d: &Document<'_>) -> String {
    let mut html = String::from("<!DOCTYPE html>\n");
    match d.lang {
        Some(l) => html.push_str(&format!("<html lang=\"{}\">\n", esc(l))),
        None => html.push_str("<html>\n"),
    }
    html.push_str(&format!("<head>{}</head>\n<body>\n", d.head));
    if d.requires_js {
        html.push_str(csp::NOSCRIPT_NOTICE);
        html.push('\n');
    }
    html.push_str(&format!("<main>{}</main>\n", d.part));
    for s in d.scripts {
        html.push_str(s);
        html.push('\n');
    }
    html.push_str("</body>\n</html>\n");
    html
}

/// Step 1 (01 §3.2; 04 M6; spec §3.9): the module's page part sanitized
/// with the `module` profile and the custom elements its chain's
/// libraries declare, with the noscript hook set from `requires-js`.
fn page_part(
    main: &str,
    effective: &EffectiveManifest,
) -> Result<(String, sanitize::Uses), Box<Diagnostic>> {
    let custom: Vec<String> = effective
        .libraries
        .iter()
        .flat_map(|(_, l)| l.custom_elements.iter().cloned())
        .collect();
    sanitize::sanitize_page_part(main, &custom, effective.requires_js)
}

/// Each aux file's name and size, checked before the host writes any
/// (01 §2.6, §4.3; 04 M8, M9).
fn check_aux(out: &Output) -> Result<(), Vec<Diagnostic>> {
    let mut errors = Vec::new();
    for (name, bytes) in &out.aux_files {
        if let Err(e) = check_aux_name(name) {
            errors.push(rc_error(E_AUX_NAME, format!("aux file {e}")));
        } else if bytes.len() > MAX_OUTPUT_BYTES {
            errors.push(rc_error(
                E_BUDGET,
                format!("aux file {name:?} is more than {MAX_OUTPUT_BYTES} bytes"),
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Percent-encodes (UTF-8, uppercase hex) every byte of a URL path outside
/// RFC 3986's unreserved characters (`A–Z a–z 0–9 - . _ ~`) and `/`.
pub(crate) fn percent_encode(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `E-BUDGET` when `text` is over [`MAX_OUTPUT_BYTES`] (04 M9).
fn cap(text: &str, what: &str) -> Result<(), Vec<Diagnostic>> {
    if text.len() > MAX_OUTPUT_BYTES {
        return Err(vec![rc_error(
            E_BUDGET,
            format!("{what} would be more than {MAX_OUTPUT_BYTES} bytes"),
        )]);
    }
    Ok(())
}

#[cfg(test)]
mod tests;

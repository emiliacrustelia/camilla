//! Page assembly (01 §3.2 steps 1–8; phase 12): the host gives the
//! module's output for an entry and the shared files it publishes, and
//! render-core returns the whole document, its check-plan entry and its
//! warnings (WIT `build.assemble-page`, phase 12 decision A).
//!
//! - Step 1 sanitizes the module's page part with the `module` profile
//!   (04 M6), marks or unmarks its root for the noscript treatment (spec
//!   §3.9, requirement M7) and caps it at 16 MiB (04 M9). Its pictures get
//!   lazy loading, all but the first, and `width` and `height` from the
//!   snapshot when their file is the entry's medium or a module asset of
//!   its chain; a picture or video still without both is `W-IMG-SIZE` or
//!   `W-VIDEO-SIZE` (R7, DEC-15; phase 13).
//! - Step 2 fills the standard slots and the module's inner slots from
//!   the site's contributions (A5; [`slots`]).
//! - Step 3 writes the head (spec §3.9 N-META, AN20; [`head`]) with the
//!   meta CSP ([`csp`], 04 M7).
//! - Step 5 picks the shared files the page uses and makes their URLs
//!   page-relative (05 B9).
//! - Step 7 asserts the policy over the regions that vary (04 M6, T8.7).
//! - Step 8 writes the page's check-plan entry (P5; 01 §8).
//!
//! A `preview` snapshot assembles too, in the preview output profile
//! ([`preview`]; phase 15, 01 §7.5); an `editor` one never does.

pub mod csp;
mod head;
mod plan;
pub(crate) mod preview;
mod resources;
mod slots;

use std::collections::BTreeMap;

use model::Diagnostic;
use model::aux_name::check_aux_name;
use model::checks::is_standard_slot;
use model::effective::EffectiveManifest;

use crate::Output;
use crate::annotate::E_BUDGET;
use crate::diag::{E_SITE_FILE, E_SNAPSHOT, rc_error};
use crate::index::SiteIndex;
use crate::render::esc;
use crate::sanitize::{self, Profile};
use crate::snapshot::IndexProfile;

/// `assemble-page` or `fragments` outside the publish profile (phase 12
/// decision J; phase 06 note).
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
/// A contribution whose `href` breaks the install rule once `{instance}`
/// and `{title}` are expanded; it is left off the page (A5, 04 M7;
/// decision E).
pub const W_SLOT_HREF: &str = "W-SLOT-HREF";
/// An `<img>` in `main` without both `width` and `height`, so the page
/// shifts as it loads (R7, DEC-15; phase 13).
pub const W_IMG_SIZE: &str = "W-IMG-SIZE";
/// A `<video>` in `main` without both `width` and `height` (R7, DEC-15;
/// phase 13).
pub const W_VIDEO_SIZE: &str = "W-VIDEO-SIZE";
/// Front matter `lang` that isn't a BCP 47 tag; the site's is used
/// (decision H).
pub const W_HEADER_LANG: &str = "W-HEADER-LANG";
/// An aux file name a module may not use (01 §2.6, 04 M8); the module
/// host refuses it first, and assembly checks again before anything is
/// written.
pub const E_AUX_NAME: &str = "E-AUX-NAME";
/// An `.xml` aux file a browser could run script from (04 M7, T4.3).
pub use crate::sanitize::E_AUX_CONTENT;

/// The most bytes an assembled page, or one aux file, may have (01 §4.3,
/// 04 M9; phase 12 decision J).
pub const MAX_OUTPUT_BYTES: usize = sanitize::MAX_INPUT_BYTES;

/// A shared file the host publishes, by key (`lib:<module>/<file>`,
/// `rt:<name>`, `katex:css`, `media:<_source path>`), at its final
/// site-root-relative path (WIT `build.shared-file`; decision B).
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
    /// The page's `index.json`, when its module returned
    /// `page.search-index` (A3, 01 §3.1; phase 13): a JSON array of
    /// `{id, url, title, subtitle, date, tags}` in the query's order, run
    /// on the publish snapshot (drafts absent, at most 5,000), URLs
    /// relative to this page, `subtitle` and `date` `null` when absent.
    pub index: Option<String>,
}

/// Assembles the page of the entry with ID `id` from its module's output
/// (01 §3.2; phase 12 decisions A–J). Publish and preview profiles only
/// ([`View`]). An output
/// without a page (`core.feed`) gives an [`Assembled`] with an empty
/// `html` and a `null` plan: the host writes only its aux files.
pub(crate) fn assemble_page(
    index: &SiteIndex,
    id: &str,
    out: &Output,
    resources: &[Resource],
) -> Result<Assembled, Vec<Diagnostic>> {
    assemble_with(index, id, out, resources, |_| {}).map_err(|mut errors| {
        // Each error names the page's entry, if it is one (phase 12
        // security review).
        let entry = index.by_id(id).and_then(|e| e.header.as_ref()?.id.clone());
        for d in &mut errors {
            if d.entry.is_none() {
                d.entry.clone_from(&entry);
            }
        }
        errors
    })
}

/// [`assemble_page`], with `mutate` applied to the body's regions before
/// step 7 checks them: tests inject a template fault through it (phase 12
/// decision M; a `cfg(test)` hook rather than a feature, so no build can
/// reach it).
fn assemble_with(
    index: &SiteIndex,
    id: &str,
    out: &Output,
    resources: &[Resource],
    mutate: impl FnOnce(&mut Body),
) -> Result<Assembled, Vec<Diagnostic>> {
    let view = assembling(
        index,
        "pages are assembled only from a publish or preview snapshot",
    )?;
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
            index: None,
        });
    };
    let config = index.config.as_ref().ok_or_else(|| {
        vec![rc_error(
            E_SITE_FILE,
            "pages can't be assembled without a valid _source/_site/config.toml",
        )]
    })?;
    let custom = custom_elements(effective);
    let size = |src: &str| crate::assets::page_media_size(index, entry, src);
    let rewrite = |v: &str| preview::media_url(index, entry, v);
    let part_view = match view {
        View::Publish => sanitize::PartView::Publish,
        View::Preview { .. } => sanitize::PartView::Preview(&rewrite),
    };
    let part = sanitize::sanitize_page_part(
        &page.main,
        &custom,
        effective.requires_js,
        &size,
        &part_view,
    )
    .map_err(|d| vec![*d])?;
    let picked = resources::pick(&path, &part.uses, page, effective, resources, view)?;
    let filled = slots::fill(index, entry, effective);
    let head = head::head(&head::HeadIn {
        config,
        page: entry,
        meta: &page.head,
        requires_js: effective.requires_js,
        head_links: &filled.head_links,
        stylesheets: &picked.stylesheets,
        resources,
        base: match view {
            View::Publish => None,
            View::Preview { prefix } => Some(preview::base(prefix, &path)),
        },
    });
    let mut body = body(&part.html, &filled.items, &effective.slots_provided);
    mutate(&mut body);
    step7(&body, &custom).map_err(|d| vec![*d])?;
    let html = document(&Document {
        lang: head.lang.as_deref(),
        head: &head.head,
        requires_js: effective.requires_js,
        body: &body,
        scripts: &picked.scripts,
    });
    cap(&html, "the assembled page")?;
    let plan = plan::plan(&path, effective)?;
    let search = page
        .search_index
        .as_ref()
        .map(|q| search_index(index, q, entry.path.as_str()))
        .transpose()?;
    let mut warnings = filled.warnings;
    warnings.extend(head.warnings);
    let eid = entry.header.as_ref().and_then(|h| h.id.clone());
    warnings.extend(size_warnings(&part.unsized_media).into_iter().map(|mut d| {
        d.entry.clone_from(&eid);
        d
    }));
    let mut used = picked.used;
    if let Some(image) = head.image
        && !used.contains(&image)
    {
        used.push(image);
        used.sort();
    }
    Ok(Assembled {
        path,
        html,
        plan,
        resources: used,
        warnings,
        index: search,
    })
}

/// One `index.json` item (A3; 01 §3.1): what `list-search.js` reads.
#[derive(serde::Serialize)]
struct IndexItem<'a> {
    id: &'a str,
    url: String,
    title: &'a str,
    subtitle: Option<&'a str>,
    date: Option<String>,
    tags: &'a [String],
}

/// The `index.json` of the page at logical path `page` for query `q` (A3,
/// D9): the publish snapshot's entries, so drafts are absent, in the
/// query's order and capped like `site.find`; `E-BUDGET` past 16 MiB,
/// stopped as it is written (04 M9).
fn search_index(
    index: &SiteIndex,
    q: &crate::Query,
    page: &str,
) -> Result<String, Vec<Diagnostic>> {
    let items: Vec<IndexItem<'_>> = crate::query::hits(index, q)
        .into_iter()
        .filter_map(|e| {
            let h = e.header.as_ref()?;
            Some(IndexItem {
                id: h.id.as_ref()?.as_str(),
                url: crate::transclude::relative_url(page, e.path.as_str()),
                title: &e.title,
                subtitle: e.subtitle.as_deref(),
                date: h.date.as_ref().map(crate::json::rfc3339),
                tags: h.tags.as_deref().unwrap_or_default(),
            })
        })
        .collect();
    let over = || {
        vec![rc_error(
            E_BUDGET,
            format!("the page's index.json would be more than {MAX_OUTPUT_BYTES} bytes"),
        )]
    };
    let mut out = crate::transclude::Capped(Vec::new());
    serde_json::to_writer(&mut out, &items).map_err(|_| over())?;
    String::from_utf8(out.0).map_err(|_| over())
}

/// The regions of a page's body that vary from page to page: what step 7
/// checks (phase 12 decision D). Everything else in the document is a
/// constant or built from escaped values.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Body {
    /// `<header data-slot="header">…</header>`, or empty.
    header: String,
    /// The contents of `<main>`: the module's part with its inner slots
    /// filled, then `<div data-slot="after-entry">…</div>` if it has items.
    main: String,
    /// `<footer data-slot="footer">…</footer>`, or empty.
    footer: String,
}

/// Step 2's placement (A5; decision D): the standard slots around the
/// part, and each `<site-slot name>` placeholder of the part replaced by
/// `<div data-slot="NAME"><ul>…</ul></div>` when the module provides that
/// slot and it has items, else removed. `items` holds each slot's `<li>`
/// items.
fn body(part: &str, items: &BTreeMap<String, Vec<String>>, provided: &[String]) -> Body {
    let list = |slot: &str| -> Option<String> {
        let li = items.get(slot).filter(|l| !l.is_empty())?;
        Some(format!("<ul>{}</ul>", li.concat()))
    };
    let wrap = |tag: &str, slot: &str| {
        list(slot).map_or_else(String::new, |ul| {
            format!("<{tag} data-slot=\"{slot}\">{ul}</{tag}>")
        })
    };
    let mut main = fill_inner(part, |name| {
        if is_standard_slot(name) || !provided.iter().any(|p| p == name) {
            return String::new();
        }
        list(name).map_or_else(String::new, |ul| {
            format!("<div data-slot=\"{}\">{ul}</div>", esc(name))
        })
    });
    main.push_str(&wrap("div", "after-entry"));
    Body {
        header: wrap("header", "header"),
        main,
        footer: wrap("footer", "footer"),
    }
}

/// Replaces each `<site-slot name="NAME"></site-slot>` (or a nameless
/// `<site-slot></site-slot>`) in a part step 1 wrote by `with(NAME)`. In
/// that markup `<` is always escaped in text and attributes and every
/// raw-text element is gone, so the text `<site-slot` only starts the
/// placeholder; a name with an escaped character matches no slot.
fn fill_inner(part: &str, with: impl Fn(&str) -> String) -> String {
    const OPEN: &str = "<site-slot";
    const CLOSE: &str = "></site-slot>";
    let mut out = String::with_capacity(part.len());
    let mut rest = part;
    while let Some(i) = rest.find(OPEN) {
        let (before, at) = rest.split_at(i);
        out.push_str(before);
        let tail = at.get(OPEN.len()..).unwrap_or_default();
        let named = tail
            .strip_prefix(" name=\"")
            .and_then(|t| t.split_once('"'))
            .and_then(|(name, t)| Some((name, t.strip_prefix(CLOSE)?)));
        if let Some((name, after)) = named {
            out.push_str(&with(name));
            rest = after;
        } else if let Some(after) = tail.strip_prefix(CLOSE) {
            out.push_str(&with(""));
            rest = after;
        } else {
            // `<site-slot-…>`, a custom element: not a placeholder.
            out.push_str(OPEN);
            rest = tail;
        }
    }
    out.push_str(rest);
    out
}

/// Step 7 (01 §3.2; 04 M6, T8.7; decision D): the regions that vary must
/// already meet the `module` profile as one fragment, so nothing the
/// templates added breaks the policy and no `id` repeats across them.
fn step7(body: &Body, custom: &[String]) -> Result<(), Box<Diagnostic>> {
    let all = [body.header.as_str(), &body.main, &body.footer].concat();
    sanitize::assert_policy(
        &all,
        &Profile::Module {
            custom_elements: custom,
        },
    )
}

/// The parts of a page's document.
struct Document<'a> {
    lang: Option<&'a str>,
    /// The contents of `<head>` (step 3).
    head: &'a str,
    requires_js: bool,
    /// The body's regions after step 7.
    body: &'a Body,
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
    if !d.body.header.is_empty() {
        html.push_str(&d.body.header);
        html.push('\n');
    }
    html.push_str(&format!("<main>{}</main>\n", d.body.main));
    if !d.body.footer.is_empty() {
        html.push_str(&d.body.footer);
        html.push('\n');
    }
    for s in d.scripts {
        html.push_str(s);
        html.push('\n');
    }
    html.push_str("</body>\n</html>\n");
    html
}

/// `W-IMG-SIZE` and `W-VIDEO-SIZE` for the pictures and videos step 1
/// left unsized: one per element up to [`sanitize::media::MAX_SAMPLES`],
/// then one that counts the rest (04 M9: a page can hold many).
fn size_warnings(u: &sanitize::media::Unsized) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for (code, what, count, srcs) in [
        (W_IMG_SIZE, "picture", u.images, &u.image_srcs),
        (W_VIDEO_SIZE, "video", u.videos, &u.video_srcs),
    ] {
        for src in srcs {
            out.push(Diagnostic::warning(
                code,
                format!(
                    "the {what} {src} has no width and height, so the page shifts as it \
                     loads; give its file's size, or set both"
                ),
            ));
        }
        if count > srcs.len() {
            out.push(Diagnostic::warning(
                code,
                format!(
                    "{} more {what}s have no width and height",
                    count - srcs.len()
                ),
            ));
        }
    }
    out.into_iter()
        .map(|d| d.with_origin(model::Origin::RenderCore))
        .collect()
}

/// The output profile a page is assembled in (phase 15; 01 §7.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum View<'a> {
    /// The site build.
    Publish,
    /// The browser preview, whose resources load under `prefix`
    /// ([`preview`]).
    Preview {
        /// The capability prefix, `/p/<cap>/`.
        prefix: &'a str,
    },
}

/// The [`View`] a publish or preview snapshot assembles in;
/// `E-ASSEMBLY-PROFILE` for an editor one (DEC-25 as amended in phase 15:
/// the engine never makes a preview snapshot, so `site/` is still made
/// only from published content).
pub(crate) fn assembling<'a>(
    index: &'a SiteIndex,
    message: &str,
) -> Result<View<'a>, Vec<Diagnostic>> {
    match (index.profile, index.prefix.as_deref()) {
        (IndexProfile::Publish, _) => Ok(View::Publish),
        (IndexProfile::Preview, Some(prefix)) => Ok(View::Preview { prefix }),
        _ => Err(vec![rc_error(E_ASSEMBLY_PROFILE, message)]),
    }
}

/// `E-ASSEMBLY-PROFILE` unless the snapshot is a publish one: the build's
/// entries, the copy plan and `fragments.json` are made only from
/// published content (phase 12 decision J; 04 T4.7).
pub(crate) fn publish_only(index: &SiteIndex, message: &str) -> Result<(), Vec<Diagnostic>> {
    if index.profile == IndexProfile::Publish {
        return Ok(());
    }
    Err(vec![rc_error(E_ASSEMBLY_PROFILE, message)])
}

/// The custom elements the chain's libraries declare: the `module`
/// profile admits them in steps 1 and 7 (04 M6, DEC-20 D8).
fn custom_elements(effective: &EffectiveManifest) -> Vec<String> {
    effective
        .libraries
        .iter()
        .flat_map(|(_, l)| l.custom_elements.iter().cloned())
        .collect()
}

/// Each aux file's name and size, and an `.xml` file's content, checked
/// before the host writes any (01 §2.6, §4.3; 04 M7, M8, M9, T4.3; the
/// content check from the phase 12 security review).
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
        } else if name.ends_with(".xml")
            && let Err(mut d) = sanitize::check_xml_aux(bytes)
        {
            d.message = format!("aux file {name:?}: {}", d.message);
            errors.push(*d);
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

//! Step 5: the shared files a page uses (01 §3.2 step 5; 05 B9; phase 12
//! decisions B and C). The host publishes them and gives their final
//! site-root-relative paths by key; render-core picks the ones the page
//! needs, makes their URLs page-relative and lists them for `build.json`.

use std::collections::{BTreeMap, BTreeSet};

use model::effective::EffectiveManifest;
use model::{Diagnostic, SafePath};

use super::{E_ASSEMBLY_LIBRARY, E_ASSEMBLY_RESOURCE, Resource, View, percent_encode, preview};
use crate::Page;
use crate::diag::rc_error;
use crate::render::esc;
use crate::sanitize::Uses;

/// Whether a page uses a runtime script, from its part's vocabulary and
/// whether it has a search index.
type Wants = fn(&Uses, bool) -> bool;

/// The runtime scripts, in the order a page loads them, and what makes a
/// page use each (01 §1.1 page runtime; decision C).
const RUNTIME: [(&str, Wants); 4] = [
    ("ann-focus", |u, _| u.annotations),
    ("cite-popup", |u, _| u.citations),
    ("tx-refresh", |u, _| u.transclusions),
    ("list-search", |_, search| search),
];

/// What step 5 gives the page.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Picked {
    /// Page-relative style sheet URLs (step 3 escapes them): the
    /// libraries' CSS in the page's library order, then KaTeX's.
    pub stylesheets: Vec<String>,
    /// The `<script>` elements for the end of the body: runtime scripts,
    /// then the libraries' ES modules.
    pub scripts: Vec<String>,
    /// Every file used, from the site root, sorted (`assembled.resources`).
    pub used: Vec<String>,
}

/// The pinned KaTeX version (DEC-7, DEC-17).
const KATEX_FOLDER: &str = "shared/katex/0.18.10/";

/// The pinned KaTeX version's folder under the preview's prefix (phase 15).
const PREVIEW_KATEX_FOLDER: &str = "katex/0.18.10/";

/// The folder a key's file must be in: scripts and library files load only
/// from `site/shared/`, and KaTeX's CSS only from the pinned version's
/// folder (`.claude/rules/page-runtime.md`, 04 M7), so a host mistake can't
/// make a media file run as a script. `media:` keys have no such folder.
/// In the preview the host gives paths under the capability prefix:
/// runtime scripts in `rt/`, library files in `m/` and KaTeX in
/// `katex/<version>/` (phase 15, [`preview`]).
fn folder_for(key: &str, view: View<'_>) -> Option<&'static str> {
    let preview = matches!(view, View::Preview { .. });
    if key.starts_with("katex:") {
        Some(if preview {
            PREVIEW_KATEX_FOLDER
        } else {
            KATEX_FOLDER
        })
    } else if key.starts_with("rt:") {
        Some(if preview { "rt/" } else { "shared/" })
    } else if key.starts_with("lib:") {
        Some(if preview { "m/" } else { "shared/" })
    } else {
        None
    }
}

/// Picks the shared files for a page in folder `page_path` (`blog/x/`, or
/// `""` for the root): the runtime scripts its part uses, KaTeX's CSS for
/// math, and the libraries `page.libraries` names, which must be in the
/// module chain (`E-ASSEMBLY-LIBRARY`). A needed key the host's table
/// lacks, a key given twice, a path that isn't safe, or a script, library
/// or KaTeX file outside its folder ([`folder_for`]) is
/// `E-ASSEMBLY-RESOURCE`. In the preview ([`View::Preview`]) the paths
/// are relative to the capability prefix, URLs climb to it from the page
/// base, and `tx-refresh` is never picked (01 §7.5).
pub(crate) fn pick(
    page_path: &str,
    uses: &Uses,
    page: &Page,
    effective: &EffectiveManifest,
    resources: &[Resource],
    view: View<'_>,
) -> Result<Picked, Vec<Diagnostic>> {
    let mut errors = Vec::new();
    let mut table: BTreeMap<&str, &str> = BTreeMap::new();
    for r in resources {
        if SafePath::parse(&r.path).is_err() {
            errors.push(rc_error(
                E_ASSEMBLY_RESOURCE,
                format!("shared file {:?} has an unsafe path {:?}", r.key, r.path),
            ));
        } else if let Some(folder) = folder_for(&r.key, view)
            && !r.path.starts_with(folder)
        {
            errors.push(rc_error(
                E_ASSEMBLY_RESOURCE,
                format!(
                    "shared file {:?} is at {:?}, outside {folder}",
                    r.key, r.path
                ),
            ));
        } else if table.insert(&r.key, &r.path).is_some() {
            errors.push(rc_error(
                E_ASSEMBLY_RESOURCE,
                format!("shared file {:?} is given twice", r.key),
            ));
        }
    }
    let mut used = BTreeSet::new();
    let mut url = |key: String, errors: &mut Vec<Diagnostic>| -> Option<String> {
        match table.get(key.as_str()) {
            Some(path) => {
                used.insert((*path).to_owned());
                Some(match view {
                    View::Publish => page_relative(page_path, path),
                    View::Preview { .. } => preview::climb(page_path) + &percent_encode(path),
                })
            }
            None => {
                errors.push(rc_error(
                    E_ASSEMBLY_RESOURCE,
                    format!("the page needs the shared file {key:?}, which the host didn't give"),
                ));
                None
            }
        }
    };
    let mut picked = Picked::default();
    for (name, wanted) in RUNTIME {
        // The preview's copies are fresh already (01 §7.5).
        if name == "tx-refresh" && matches!(view, View::Preview { .. }) {
            continue;
        }
        if wanted(uses, page.search_index.is_some())
            && let Some(u) = url(format!("rt:{name}"), &mut errors)
        {
            picked
                .scripts
                .push(format!("<script src=\"{}\"></script>", esc(&u)));
        }
    }
    let mut seen = BTreeSet::new();
    for name in &page.libraries {
        if !seen.insert(name.as_str()) {
            continue;
        }
        let Some((owner, lib)) = effective.libraries.iter().find(|(_, l)| &l.name == name) else {
            errors.push(rc_error(
                E_ASSEMBLY_LIBRARY,
                format!(
                    "the page names the library {name:?}, which {}'s chain doesn't declare",
                    effective.id
                ),
            ));
            continue;
        };
        if lib.requires_js && !effective.requires_js {
            errors.push(rc_error(
                E_ASSEMBLY_LIBRARY,
                format!(
                    "the library {name:?} of {owner} needs JavaScript, but {} doesn't declare \
                     requires-js",
                    effective.id
                ),
            ));
            continue;
        }
        for css in &lib.css {
            if let Some(u) = url(format!("lib:{owner}/{css}"), &mut errors) {
                picked.stylesheets.push(u);
            }
        }
        if let Some(u) = url(format!("lib:{owner}/{}", lib.script), &mut errors) {
            picked.scripts.push(format!(
                "<script type=\"module\" src=\"{}\"></script>",
                esc(&u)
            ));
        }
    }
    if uses.math
        && let Some(u) = url("katex:css".to_owned(), &mut errors)
    {
        picked.stylesheets.push(u);
    }
    picked.used = used.into_iter().collect();
    if errors.is_empty() {
        Ok(picked)
    } else {
        Err(errors)
    }
}

/// The URL of site-root-relative `path` from the page in folder
/// `page_path` (05 B9: every internal URL is page-relative), with each
/// byte outside RFC 3986's unreserved set and `/` percent-encoded.
pub(crate) fn page_relative(page_path: &str, path: &str) -> String {
    let depth = page_path.bytes().filter(|&b| b == b'/').count();
    "../".repeat(depth) + &percent_encode(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 05 B9: page-relative from any depth; unsafe bytes are encoded.
    #[test]
    fn m7_internal_urls_are_page_relative() {
        assert_eq!(page_relative("", "shared/a.js"), "shared/a.js");
        assert_eq!(page_relative("blog/", "shared/a.js"), "../shared/a.js");
        assert_eq!(
            page_relative("blog/2026/x/", "shared/a b#?.js"),
            "../../../shared/a%20b%23%3F.js"
        );
        assert_eq!(page_relative("x/", "media/é.png"), "../media/%C3%A9.png");
        for depth in 0..12 {
            let page: String = (0..depth).map(|i| format!("p{i}/")).collect();
            let u = page_relative(&page, "shared/rt/ann-focus.js");
            assert!(!u.starts_with('/') && !u.contains("://"), "{u}");
            assert_eq!(u.matches("../").count(), depth);
        }
    }
}

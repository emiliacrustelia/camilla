//! The preview output profile (phase 15; 01 §6.2, §7.4, §7.5; DEC-10,
//! DEC-14 D6): how a page assembled from a `preview` snapshot differs from
//! the site's. The code that assembles it is the same; only these
//! differences apply.
//!
//! - The frame shows the page as if it were served from
//!   `<prefix>s/<page>/`: render-core writes `<base href>` for that URL
//!   right after `charset`, so the page-relative URLs the site uses keep
//!   their meaning, and a link to another page stays inside the capability
//!   prefix.
//! - Media load through capability URLs: a URL attribute that names a
//!   medium of an entry whose bytes' sha256 the snapshot gives becomes
//!   `media/<sha256>`, and a module asset published under
//!   `shared/m/<id>/<version>/` becomes `m/<package sha256>/<path>` (the
//!   lock row's hash), each written relative to the base so it climbs back
//!   to the prefix. Such URLs stay page-relative, which the `module`
//!   policy and step 7 check as they do on the site. Picture sizes are
//!   read before the rewrite, so they match the site's.
//! - Shared files are given by the host relative to the prefix: library
//!   files under `m/`, runtime scripts under `rt/`, KaTeX under
//!   `katex/<version>/`. `tx-refresh.js` is never added: the preview's
//!   copies are fresh already.
//! - The page has no meta CSP: the frame's response CSP (04 M4) governs
//!   it, and a meta policy's `'self'` doesn't match the capability origin
//!   in every engine's sandboxed frame (DEC-19, S08).
//! - `data-field` attributes stay for click-to-edit; publish assembly
//!   removes them.
//!
//! A URL that names nothing the snapshot can address (another page, a
//! medium without a sha256, an asset of a module the lock doesn't list)
//! is left as it is.

use crate::assemble::percent_encode;
use crate::assets::{is_media, site_path};
use crate::index::{IndexedEntry, SiteIndex};
use crate::publish;

/// The folder, under the prefix, of the page base (`<prefix>s/<page>/`).
pub(crate) const SITE_FOLDER: &str = "s/";

/// The `<base href>` of the page in folder `page_path` (`blog/a/`, `""`
/// for the root).
pub(crate) fn base(prefix: &str, page_path: &str) -> String {
    format!("{prefix}{SITE_FOLDER}{}", percent_encode(page_path))
}

/// The page-relative path from the page in folder `page_path` back to the
/// prefix: one `../` per folder, and one for [`SITE_FOLDER`].
pub(crate) fn climb(page_path: &str) -> String {
    "../".repeat(page_path.bytes().filter(|&b| b == b'/').count() + 1)
}

/// The capability URL, relative to the page base, of URL attribute value
/// `v` on `page`'s page, when it names a medium the snapshot gives a
/// sha256 for or a module asset of a locked package; `None` otherwise.
pub(crate) fn media_url(index: &SiteIndex, page: &IndexedEntry, v: &str) -> Option<String> {
    let path = site_path(page.path.as_str(), v)?;
    if !is_media(&path) {
        return None;
    }
    let folder = match page.path.as_str() {
        "" => String::new(),
        p => format!("{p}/"),
    };
    let up = climb(&folder);
    if let Some(rest) = path.strip_prefix("shared/m/") {
        let (id, rest) = rest.split_once('/')?;
        let (version, asset) = rest.split_once('/')?;
        let row = index
            .lock
            .as_ref()?
            .modules()
            .iter()
            .find(|r| r.id.as_str() == id && r.version.to_string() == version)?;
        return Some(format!("{up}m/{}/{}", row.sha256, percent_encode(asset)));
    }
    let sha = entry_medium_sha(index, &path)?;
    Some(format!("{up}media/{sha}"))
}

/// The sha256 of the medium published at site path `path`: the entry
/// whose page folder is the longest prefix of `path` (pages nest:
/// `blog/a` and `blog/a/b`), and the file the rest of `path` names
/// relative to that entry's file, as the publish view resolves it.
fn entry_medium_sha<'a>(index: &'a SiteIndex, path: &str) -> Option<&'a str> {
    // Each split at a `/`, longest folder first, then the root page.
    let splits = path
        .rmatch_indices('/')
        .map(|(i, _)| (path.get(..i), path.get(i + 1..)))
        .chain(std::iter::once((Some(""), Some(path))));
    for (folder, rest) in splits {
        let (Some(folder), Some(rest)) = (folder, rest) else {
            continue;
        };
        let Some(entry) = index.entries.get(folder) else {
            continue;
        };
        let source = publish::resolve(&entry.file, rest)?;
        return index.meta.get(&source)?.sha256.as_deref();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 01 §7.5 (phase 15): the base sits under the prefix's site folder,
    /// and the climb leads back to the prefix from any depth.
    #[test]
    fn dec10_base_and_climb() {
        assert_eq!(base("/p/c/", ""), "/p/c/s/");
        assert_eq!(base("/p/c/", "blog/a b/"), "/p/c/s/blog/a%20b/");
        assert_eq!(climb(""), "../");
        assert_eq!(climb("blog/"), "../../");
        assert_eq!(climb("blog/2026/x/"), "../../../../");
    }
}

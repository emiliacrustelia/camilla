//! The publish view (WIT `build.publish-view`; DEC-14 D9, DEC-15, 01 §3.1
//! row "Publish view", §5.1; 04 M12(a), T4.7, T6.9).
//!
//! Which `_source/` files the save commit may carry, and which stay on this
//! machine:
//!
//! - **carry**: the files of published entries (not `draft = true`, and not
//!   in `_source/_drafts/`, the folder of drafts without an address); every
//!   `_source/_site/**` file; media that a published entry uses; the site
//!   config's `default-image` (DEC-20 D10).
//! - **local_only**: everything else in the snapshot's file list, and the
//!   files of draft entries.
//!
//! **Fails closed.** If any entry's envelope or header has an error
//! (`E-ENV`, `E-HEADER-TYPE`; for example `draft = "yes"`), its draft status
//! can't be trusted, so the view returns those errors and no file list. An
//! entry in `_source/_drafts/` is a draft whatever its header says, so its
//! errors hold up nothing (DEC-35).
//!
//! **Nothing in `_source/_drafts/` is ever carried** (DEC-35). The rules
//! above already leave it out; the finished list is checked once more, and
//! a file from that folder in it is an error ([`E_DRAFT_CARRY`]), so a later
//! mistake in the rules can't publish a draft.
//!
//! **Media a published entry uses**: the destinations of its Markdown images
//! in the title, subtitle, body and notes (not `cite:`, `tx:` or `ex:`
//! atoms; the notes part read with the note profile until phase 08 adds its
//! line grammar), and
//! its header `image`. A destination counts when it is a relative path: not
//! empty, not starting with `/` or `\`, no URL scheme (so no `https:`,
//! `data:` or reserved scheme), also after decoding; a query or fragment is
//! dropped and percent-escapes are decoded; it resolves against the entry
//! file's folder and stays within it, subfolders allowed (R6, 01 §3.4,
//! 04 M8). A top-level entry's folder is `_source/` itself, which holds
//! `_site/`, every other entry's folder and draft `.md` files, so its media
//! must be one file there, not `_`-prefixed and not `.md` (L5, phase 13).
//! The resolved file must be in the
//! snapshot's file list. Media references never carry an entry file or any
//! `.md` file (a draft's source can't leave through an image link, T6.9).
//! The copy plan resolves the same way (`build.copy-plan`, phase 13), so
//! what is carried and what is copied agree; media a module resolves
//! through `assets.resolve` are the copy plan's, listed after a build.
//!
//! Both lists are sorted and disjoint.

use std::collections::BTreeSet;

use model::{Diagnostic, SafePath, in_drafts_folder};

use crate::PublishFiles;
use crate::diag::rc_error;
use crate::index::SiteIndex;

/// The publish view would carry a file of `_source/_drafts/` (04 M12(a)): a
/// fault in render-core, since its rules leave that folder out.
pub const E_DRAFT_CARRY: &str = "E-DRAFT-CARRY";

/// The folder that holds entry sources and media (R4).
const SOURCE: &str = "_source";

/// `_source/_site/`: site files, always carried.
const SITE_DIR: &str = "_source/_site/";

/// Whether `s` starts with a URL scheme (`[A-Za-z][A-Za-z0-9+.-]*:`).
fn has_scheme(s: &str) -> bool {
    let Some((scheme, _)) = s.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Decodes `%XX` escapes; `None` for a malformed escape or invalid UTF-8.
pub(crate) fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        if c == b'%' {
            let hi = hex(*b.get(i + 1)?)?;
            let lo = hex(*b.get(i + 2)?)?;
            out.push(hi * 16 + lo);
            i += 3;
        } else {
            out.push(c);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Whether a media destination names something other than a file of the
/// site's own: empty once a query or fragment is dropped, absolute (`/`,
/// `\`) or with a URL scheme (`https:`, `data:`), also after decoding.
/// The copy plan leaves these alone; any other destination must resolve
/// (phase 13).
pub(crate) fn is_external(dest: &str) -> bool {
    let dest = dest.split(['#', '?']).next().unwrap_or_default();
    if dest.is_empty() || dest.starts_with(['/', '\\']) || has_scheme(dest) {
        return true;
    }
    percent_decode(dest).is_some_and(|d| d.starts_with(['/', '\\']) || has_scheme(&d))
}

/// Resolves a media destination against the entry file's folder; `None`
/// when it isn't a relative path inside `_source/`.
pub(crate) fn resolve(entry_file: &str, dest: &str) -> Option<String> {
    let dest = dest.split(['#', '?']).next().unwrap_or_default();
    if dest.is_empty() || dest.starts_with(['/', '\\']) || has_scheme(dest) {
        return None;
    }
    let dest = percent_decode(dest)?;
    // Again after decoding: `%2Fx.png` is `/x.png`, which browsers and the
    // copy plan resolve from the site root, not the entry's folder
    // (security review finding 5, 04 M12, T6.9).
    if dest.starts_with(['/', '\\']) || has_scheme(&dest) {
        return None;
    }
    let mut segs: Vec<&str> = entry_file.split('/').collect();
    segs.pop(); // the entry file's name
    // An entry's media sit in its own source directory (R6, 01 §3.4,
    // 04 M8: "within the entry directory"); `..` may not climb above it.
    let floor = segs.len();
    for seg in dest.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if segs.len() <= floor {
                    return None; // would leave the entry's directory
                }
                segs.pop();
            }
            s => segs.push(s),
        }
    }
    if segs.first() != Some(&SOURCE) || segs.len() < 2 {
        return None;
    }
    // L5 (phase 13; 04 M8, M12(a)): a top-level entry's folder is
    // `_source/`, which holds `_site/`, other entries' folders and drafts,
    // so its media are one file there, not `_`-prefixed and not `.md`.
    if floor == 1 {
        match segs.as_slice() {
            [_, name] if !name.starts_with('_') && !is_markdown(name) => {}
            _ => return None,
        }
    }
    let path = segs.join("/");
    SafePath::parse(&path).ok().map(|p| p.as_str().to_owned())
}

pub(crate) fn is_markdown(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("md"))
}

/// `build.publish-view`.
pub(crate) fn publish_view(index: &SiteIndex) -> Result<PublishFiles, Vec<Diagnostic>> {
    let mut errors = Vec::new();
    for e in index.entries.values() {
        for d in e.publish_blockers() {
            let mut d = d.clone();
            d.message = format!("{}: {}", e.file, d.message);
            errors.push(d);
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    let entry_files: BTreeSet<&str> = index.entries.values().map(|e| e.file.as_str()).collect();
    let mut carry: BTreeSet<String> = BTreeSet::new();
    let mut local: BTreeSet<String> = BTreeSet::new();
    let mut used: BTreeSet<String> = BTreeSet::new();
    let mut use_media = |path: Option<String>| {
        if let Some(p) = path
            && index.files.contains(&p)
            && !entry_files.contains(p.as_str())
            && !is_markdown(&p)
        {
            used.insert(p);
        }
    };
    for e in index.entries.values() {
        if e.is_draft() {
            local.insert(e.file.clone());
            continue;
        }
        carry.insert(e.file.clone());
        for dest in &e.media {
            use_media(resolve(&e.file, dest));
        }
        if let Some(image) = e.header.as_ref().and_then(|h| h.image.as_deref()) {
            use_media(resolve(&e.file, image));
        }
    }
    if let Some(img) = index.config.as_ref().and_then(|c| c.default_image.as_ref()) {
        use_media(Some(format!("{SOURCE}/{}", img.as_str())));
    }
    for f in &index.files {
        if entry_files.contains(f.as_str()) {
            continue;
        }
        if f.starts_with(SITE_DIR) || used.contains(f) {
            carry.insert(f.clone());
        } else {
            local.insert(f.clone());
        }
    }
    no_drafts(&carry)?;
    Ok(PublishFiles {
        carry: carry.into_iter().collect(),
        local_only: local.into_iter().collect(),
    })
}

/// The last check of the finished list (DEC-35, 04 M12(a)): refuses it
/// when it names a file in `_source/_drafts/`. The message doesn't name
/// the file, since a build's diagnostics may reach a public report (T4.7).
fn no_drafts(carry: &BTreeSet<String>) -> Result<(), Vec<Diagnostic>> {
    if carry.iter().any(|f| in_drafts_folder(f)) {
        return Err(vec![rc_error(
            E_DRAFT_CARRY,
            "a draft's file was about to be published, so nothing is",
        )]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m12_resolve_relative_media() {
        let f = "_source/blog/on-margins.md";
        assert_eq!(
            resolve(f, "margin.png").as_deref(),
            Some("_source/blog/margin.png")
        );
        assert_eq!(
            resolve(f, "./a/b.png#x").as_deref(),
            Some("_source/blog/a/b.png")
        );
        assert_eq!(
            resolve(f, "./a/../c.png?v=1").as_deref(),
            Some("_source/blog/c.png")
        );
        assert_eq!(
            resolve(f, "my%20pic.png").as_deref(),
            Some("_source/blog/my pic.png")
        );
        assert_eq!(
            resolve("_source/index.md", "cover.png").as_deref(),
            Some("_source/cover.png")
        );
        assert_eq!(
            resolve(f, "draft%2Emd").as_deref(),
            Some("_source/blog/draft.md")
        );
        for bad in [
            "",
            "#top",
            "/abs.png",
            "//host/x.png",
            "\\x.png",
            "https://example.org/x.png",
            "data:image/png;base64,AA",
            "cite:smith2020",
            "tx:e1#a",
            "../../x.png",
            // R6, 01 §3.4, 04 M8: never above the entry's own directory.
            "../img/c.png",
            "..%2Fx.png",
            "a/../../x.png",
            "../../../etc/passwd",
            "%zz.png",
            "a/.git/config",
            "%2Fx.png",
            "%5Cx.png",
            "%2e%2e/%2e%2e/x.png",
            "https%3A//example.org/x.png",
        ] {
            assert_eq!(resolve(f, bad), None, "{bad}");
        }
    }

    /// L5 (phase 13; 04 M8, M12(a)): a top-level entry's folder is
    /// `_source/` itself, so its media are one file there: not in a
    /// subfolder (another entry's media or `_site/`), not `_`-prefixed and
    /// not `.md` (a draft). Deeper entries keep their subfolders.
    #[test]
    fn l5_top_level_media_are_one_segment() {
        for top in ["_source/index.md", "_source/about.md"] {
            assert_eq!(
                resolve(top, "cover.png").as_deref(),
                Some("_source/cover.png")
            );
            assert_eq!(
                resolve(top, "./a/../cover.png?x").as_deref(),
                Some("_source/cover.png")
            );
            for bad in [
                "blog/a.png",
                "_site/config.toml",
                "_hidden.png",
                "draft.md",
                "Draft.MD",
                "draft%2Emd",
                "blog%2Fa.png",
                "media/cover.png",
            ] {
                assert_eq!(resolve(top, bad), None, "{top}: {bad}");
            }
        }
        assert_eq!(
            resolve("_source/blog/x.md", "img/a.png").as_deref(),
            Some("_source/blog/img/a.png")
        );
        assert_eq!(
            resolve("_source/blog/x.md", "_a.png").as_deref(),
            Some("_source/blog/_a.png")
        );
    }

    /// DEC-35, 04 M12(a), T6.9: the last check refuses a list that holds a
    /// file of the drafts' folder, however it got there, and doesn't name it.
    #[test]
    fn m12_carry_list_with_a_draft_file_is_refused() {
        let list = |f: &str| BTreeSet::from(["_source/a.md".to_owned(), f.to_owned()]);
        assert!(no_drafts(&list("_source/_site/config.toml")).is_ok());
        assert!(no_drafts(&list("_source/a/_drafts/x.png")).is_ok());
        for f in [
            "_source/_drafts/x/entry.md",
            "_source/_drafts/x/pic.png",
            "_source/_Drafts/x/pic.png",
            "_source/_drafts",
        ] {
            let err = no_drafts(&list(f)).unwrap_err();
            assert_eq!(err[0].code, E_DRAFT_CARRY, "{f}");
            assert!(!err[0].message.contains("_drafts"), "{}", err[0].message);
        }
    }

    #[test]
    fn m12_markdown_extension() {
        assert!(is_markdown("_source/a.md"));
        assert!(is_markdown("_source/a.MD"));
        assert!(!is_markdown("_source/a.png"));
    }
}

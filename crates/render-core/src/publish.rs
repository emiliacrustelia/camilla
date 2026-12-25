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

pub(crate) use model::media_ref::{is_external, is_markdown, percent_decode, resolve};
use model::{Diagnostic, in_drafts_folder};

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
}

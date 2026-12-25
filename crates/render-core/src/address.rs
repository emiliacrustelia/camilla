//! Addresses (01 §5.1; R4, DEC-35): who has a claim to one.
//!
//! An address is an entry's logical path (`blog/on-margins`). A post uses
//! the one it is at and forwards from its former ones (`aliases`). A draft
//! remembers one: its last alias, or the path of a file made by hand with
//! `draft = true`. When several entries have a claim to one address, the
//! strongest [`Claim`] counts, and of two alike the newer entry's, by ID.

use std::collections::BTreeMap;

use model::fold;

use crate::index::{IndexedEntry, SiteIndex};

/// What an entry has to do with an address, the weakest claim first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Claim {
    /// A draft had it before the one it remembers.
    Left,
    /// A draft remembers it: it is offered again when the draft is
    /// published.
    Remembers,
    /// A former address of a post, which forwards to it.
    Forwards,
    /// A post is there.
    Uses,
}

/// `e`'s claims, each with its address.
pub(crate) fn claims(e: &IndexedEntry) -> impl Iterator<Item = (Claim, &str)> {
    let draft = e.is_draft();
    let here = (!e.path.in_drafts()).then(|| {
        let claim = if draft { Claim::Remembers } else { Claim::Uses };
        (claim, e.path.as_str())
    });
    let mut last = draft && here.is_none();
    // From the newest, so the first alias of a draft without an address is
    // the one it remembers.
    let former = e.aliases.iter().rev().map(move |a| {
        let claim = match (draft, std::mem::take(&mut last)) {
            (false, _) => Claim::Forwards,
            (true, true) => Claim::Remembers,
            (true, false) => Claim::Left,
        };
        (claim, a)
    });
    here.into_iter().chain(former)
}

/// The order of two claims to one address: the kind, then the entry's ID,
/// so the newer entry wins (IDs are ULIDs, DEC-31).
fn rank(claim: Claim, e: &IndexedEntry) -> (Claim, &str) {
    (claim, e.id().unwrap_or_default())
}

/// The addresses that lead to `e`: those no other entry in the profile's
/// view has a stronger claim to. One scan of the site's addresses (04 M9).
pub(crate) fn leading_to<'s>(index: &'s SiteIndex, e: &'s IndexedEntry) -> Vec<&'s str> {
    let mut own: BTreeMap<String, (Claim, &str)> = BTreeMap::new();
    for (claim, path) in claims(e) {
        let slot = own.entry(fold(path)).or_insert((claim, path));
        if claim > slot.0 {
            *slot = (claim, path);
        }
    }
    for other in index.entries.values() {
        if other.file == e.file || !index.visible(other) {
            continue;
        }
        for (claim, path) in claims(other) {
            let key = fold(path);
            if own
                .get(&key)
                .is_some_and(|(mine, _)| rank(claim, other) > rank(*mine, e))
            {
                own.remove(&key);
            }
        }
    }
    own.into_values().map(|(_, path)| path).collect()
}

#[cfg(test)]
mod tests {
    use model::{EntryLocation, SafePath};

    use super::*;

    fn entry(file: &str, front: &str) -> IndexedEntry {
        let at = EntryLocation::from_source_file(&SafePath::parse(file).unwrap()).unwrap();
        let source = format!("+++\nid = \"e\"\n{front}+++\n::: title\nT\n:::\n::: body\nB\n:::\n");
        IndexedEntry::parse(file, at, source)
    }

    /// 01 §5.1 (DEC-35): a post uses its path and forwards its aliases; a
    /// draft remembers its last alias, or the path of a hand-made file.
    #[test]
    fn dec35_claims_of_posts_and_drafts() {
        let aliases = "aliases = [\"a\", \"b\"]\n";
        let got = |file, front: &str| {
            claims(&entry(file, front))
                .map(|(c, p)| (c, p.to_owned()))
                .collect::<Vec<_>>()
        };
        let want = |list: &[(Claim, &str)]| -> Vec<(Claim, String)> {
            list.iter().map(|(c, p)| (*c, (*p).to_owned())).collect()
        };
        assert_eq!(
            got("_source/x.md", aliases),
            want(&[
                (Claim::Uses, "x"),
                (Claim::Forwards, "b"),
                (Claim::Forwards, "a")
            ])
        );
        assert_eq!(
            got("_source/_drafts/e/entry.md", aliases),
            want(&[(Claim::Remembers, "b"), (Claim::Left, "a")])
        );
        assert_eq!(
            got("_source/x.md", &format!("draft = true\n{aliases}")),
            want(&[
                (Claim::Remembers, "x"),
                (Claim::Left, "b"),
                (Claim::Left, "a")
            ])
        );
        assert!(
            claims(&entry("_source/_drafts/e/entry.md", ""))
                .next()
                .is_none()
        );
    }
}

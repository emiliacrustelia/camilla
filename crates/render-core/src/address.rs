//! Addresses (01 §5.1; R4, DEC-35): who has a claim to one, and which one
//! to offer (`editor.check-address`, `editor.suggest-address`; 01 §3.5).
//!
//! An address is an entry's logical path (`blog/on-margins`). A post uses
//! the one it is at and forwards from its former ones (`aliases`). A draft
//! remembers one: its last alias, or the path of a file made by hand with
//! `draft = true`, which is there and so comes before another draft that only
//! remembers it. When several entries have a claim to one address, the
//! strongest [`Claim`] counts, and of two alike the newer entry's, by ID.

use std::collections::{BTreeMap, BTreeSet};

use model::{EntryPath, fold};

use crate::index::{IndexedEntry, SiteIndex};

/// What an entry has to do with an address, the weakest claim first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Claim {
    /// A draft had it before the one it remembers.
    Left,
    /// A draft remembers it: it is offered again when the draft is
    /// published.
    Remembers,
    /// A draft made by hand is there, and remembers it.
    Holds,
    /// A former address of a post, which forwards to it.
    Forwards,
    /// A post is there.
    Uses,
}

/// `e`'s claims, each with its address.
pub(crate) fn claims(e: &IndexedEntry) -> impl Iterator<Item = (Claim, &str)> {
    let draft = e.is_draft();
    let here = (!e.path.in_drafts()).then(|| {
        let claim = if draft { Claim::Holds } else { Claim::Uses };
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

/// What an address someone wants is to them (WIT `editor.address-state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressState {
    /// No other entry has a claim to it.
    Free,
    /// Another post is there: it can't be taken.
    InUse,
    /// It forwards to another post, which had it before. Taking it ends
    /// the forward.
    Forwards,
    /// Another draft remembers it, and will need a new one.
    Remembered,
    /// It can't be an address.
    Refused,
}

/// The entry that has an address (WIT `editor.address-holder`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressHolder {
    /// Its logical path (`blog/on-margins`), or `_drafts/<id>` for a draft
    /// without an address.
    pub path: String,
    /// Its ID, if its header has one.
    pub id: Option<String>,
    /// Its title as plain text.
    pub title: String,
}

/// What [`crate::RenderCore::check_address`] returns (WIT
/// `editor.address-check`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressCheck {
    /// What the address is.
    pub state: AddressState,
    /// The entry concerned, when it is in use, forwards or is remembered.
    pub holder: Option<AddressHolder>,
    /// Why it is refused.
    pub reason: Option<String>,
}

impl AddressCheck {
    fn free() -> Self {
        Self {
            state: AddressState::Free,
            holder: None,
            reason: None,
        }
    }

    fn refused(reason: String) -> Self {
        Self {
            state: AddressState::Refused,
            holder: None,
            reason: Some(reason),
        }
    }
}

/// `editor.check-address` (01 §3.5, §5.1; R4, DEC-35): what `path` is to
/// entry `id`, whose own claims don't count. The strongest claim answers,
/// and of two alike the newer entry's, by ID. What a draft had before the
/// address it remembers is free. The home page has no other address, and no
/// entry can become the home page by an address.
pub(crate) fn check(index: Option<&SiteIndex>, path: &str, id: &str) -> AddressCheck {
    if path.is_empty() {
        return AddressCheck::refused(
            "an address can't be empty: that is the home page".to_owned(),
        );
    }
    let key = match EntryPath::parse(path) {
        Ok(p) => p.folded(),
        Err(e) => return AddressCheck::refused(e.to_string()),
    };
    let Some(index) = index else {
        return AddressCheck::free();
    };
    let own = index.by_id_any(id);
    if own.is_some_and(|e| e.path.is_root()) {
        return AddressCheck::refused("the home page can't get another address".to_owned());
    }
    index
        .entries
        .values()
        .filter(|e| index.visible(e) && own.is_none_or(|own| own.file != e.file))
        .filter_map(|e| {
            let claim = claims(e)
                .filter(|(c, p)| *c > Claim::Left && fold(p) == key)
                .map(|(c, _)| c)
                .max()?;
            Some((claim, e))
        })
        .max_by(|(a, x), (b, y)| rank(*a, x).cmp(&rank(*b, y)))
        .map_or_else(AddressCheck::free, |(claim, e)| AddressCheck {
            state: match claim {
                Claim::Uses => AddressState::InUse,
                Claim::Forwards => AddressState::Forwards,
                Claim::Holds | Claim::Remembers | Claim::Left => AddressState::Remembered,
            },
            holder: Some(AddressHolder {
                path: e.path.as_str().to_owned(),
                id: e.id().map(str::to_owned),
                title: e.title.clone(),
            }),
            reason: None,
        })
}

/// `editor.suggest-address` (01 §3.5; R4, DEC-35): the address entry `id`
/// remembers, unless a post has taken it (of two drafts that remember one,
/// the first to publish gets it); otherwise one from `title`, plain text,
/// that no other entry uses, forwards from or remembers. `None` for a title
/// without a letter or digit, and for the home page.
pub(crate) fn suggest(index: Option<&SiteIndex>, title: &str, id: &str) -> Option<String> {
    let Some(index) = index else {
        return EntryPath::from_title(title, |_| false).map(String::from);
    };
    let own = index.by_id_any(id);
    if own.is_some_and(|e| e.path.is_root()) {
        return None;
    }
    if let Some(remembered) = own.and_then(remembered) {
        let state = check(Some(index), remembered, id).state;
        if matches!(state, AddressState::Free | AddressState::Remembered) {
            return Some(remembered.to_owned());
        }
    }
    let taken: BTreeSet<String> = index
        .entries
        .values()
        .filter(|e| index.visible(e) && own.is_none_or(|own| own.file != e.file))
        .flat_map(claims)
        .filter(|(c, _)| *c > Claim::Left)
        .map(|(_, p)| fold(p))
        .collect();
    EntryPath::from_title(title, |p| taken.contains(&p.folded())).map(String::from)
}

/// The address a draft remembers (01 §5.1): its file's path when it is at
/// one, or its last alias.
pub(crate) fn remembered(e: &IndexedEntry) -> Option<&str> {
    claims(e)
        .find(|(c, _)| matches!(c, Claim::Holds | Claim::Remembers))
        .map(|(_, p)| p)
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
            want(&[(Claim::Holds, "x"), (Claim::Left, "b"), (Claim::Left, "a")])
        );
        assert!(
            claims(&entry("_source/_drafts/e/entry.md", ""))
                .next()
                .is_none()
        );
    }
}

//! Links to the author's own pages (spec §7.9; DEC-35, R4; 04 T4.7).
//!
//! A link written `entry:ID` or `entry:ID#FRAGMENT` follows the entry: with
//! a site loaded it becomes the page-relative URL of the entry's page. When
//! the target isn't on the site (a draft, a deleted or an unknown entry),
//! the words stay and the link goes: the `<a>` keeps its place without an
//! `href`, so segments and annotations don't change, and the page gets
//! [`W_LINK_MISSING`]. In the publish profile the warning reads alike for a
//! draft and an entry that doesn't exist, since a build's diagnostics may
//! reach a public report (T4.7).
//!
//! An address written by hand stays an address. A page-relative one that
//! leads to no page is treated as above; a former address of a published
//! entry (`aliases`) forwards, so it counts as a page. A full web address
//! keeps its link (the user, 2026-12-25): other sites can live under the
//! same host, and the check of internal links reads page-relative URLs only
//! (02 §3.3). A link to a file (`paper.pdf`) isn't covered. A draft in
//! `_source/_drafts/` has no address yet, so the relative addresses in it
//! stay as written.

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use model::{Diagnostic, EntryId, Origin, SiteUrl};

use crate::assets::site_path;
use crate::diag::{MAX_REPORTS_PER_CALL, shown_code};
use crate::index::{IndexedEntry, SiteIndex};
use crate::markdown::{AtomKind, Markdown, NodeKind};
use crate::publish::{is_external, percent_decode};
use crate::snapshot::IndexProfile;
use crate::transclude::relative_url;

/// A link leads to no page on the site (spec §7.9).
pub const W_LINK_MISSING: &str = "W-LINK-MISSING";

/// The scheme of a link to an entry (spec §7.9).
const SCHEME: &str = "entry:";

/// What a link's destination names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target<'d> {
    /// `entry:ID` or `entry:ID#FRAGMENT`: the text before the first `#`,
    /// which may not be a valid ID, and the rest with its `#`.
    Entry { id: &'d str, fragment: &'d str },
    /// A page-relative address of a page: its site path (`blog/a`, `""` for
    /// the root), or `None` for one that names no place on the site.
    Address(Option<String>),
    /// Anything else: another site, a file, or a place on the same page.
    Other,
}

/// What `dest` names, written on the page at logical path `page`; `None`
/// for a page without an address, whose relative addresses name nothing.
pub(crate) fn target<'d>(page: Option<&str>, dest: &'d str) -> Target<'d> {
    if let Some(rest) = dest.strip_prefix(SCHEME) {
        let (id, fragment) = rest.split_at(rest.find('#').unwrap_or(rest.len()));
        return Target::Entry {
            id,
            // `entry:ID#` names the page itself.
            fragment: if fragment == "#" { "" } else { fragment },
        };
    }
    let Some(page) = page else {
        return Target::Other;
    };
    if is_external(dest) {
        return Target::Other;
    }
    let path = dest.split(['#', '?']).next().unwrap_or_default();
    let decoded = percent_decode(path);
    let last = decoded
        .as_deref()
        .unwrap_or(path)
        .rsplit('/')
        .next()
        .unwrap_or_default();
    // No entry path holds a `.` (D3), so a name with one is a file.
    if last.contains('.') && !matches!(last, "." | ".." | "index.html") {
        return Target::Other;
    }
    Target::Address(site_path(page, dest).map(|p| {
        p.strip_suffix("index.html")
            .map(|folder| folder.trim_end_matches('/').to_owned())
            .unwrap_or(p)
    }))
}

/// Whether an entry's link to `dest` can lead to one of the site's pages,
/// so the index keeps it for `inbound` (01 §3.3).
fn may_lead_to_a_page(page: Option<&str>, dest: &str) -> bool {
    match target(page, dest) {
        Target::Entry { id, .. } => EntryId::parse(id).is_ok(),
        Target::Address(path) => path.is_some(),
        Target::Other => dest.starts_with('/') || web(dest).is_some(),
    }
}

/// The rest of an `http:` or `https:` URL after its `//`.
fn web(dest: &str) -> Option<&str> {
    let (scheme, rest) = dest.split_once("://")?;
    (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")).then_some(rest)
}

/// The site path a full or rooted address (`https://example.org/blog/a/`,
/// `/blog/a/`) names on the site at `base`, if it is a page's address
/// there.
fn on_this_site(base: &SiteUrl, dest: &str) -> Option<String> {
    let (host, root) = web(base.as_str())?.split_once('/')?;
    let rest = match web(dest).or_else(|| dest.strip_prefix("//")) {
        Some(rest) => {
            let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
            let (authority, rest) = rest.split_at(end);
            if !authority.eq_ignore_ascii_case(host) {
                return None;
            }
            rest.strip_prefix('/').unwrap_or(rest)
        }
        None => dest.strip_prefix('/')?,
    };
    // The site can be in a folder of its host (`https://<login>.github.io/
    // <repo>/`), whose own address may lack the last `/`.
    let rest = match rest.strip_prefix(root) {
        Some(rest) => rest,
        None if Some(rest) == root.strip_suffix('/') => "",
        None => return None,
    };
    match rest {
        "" => Some(String::new()),
        rest if rest.starts_with(['?', '#']) => Some(String::new()),
        rest => match target(Some(""), rest) {
            Target::Address(path) => path,
            _ => None,
        },
    }
}

/// The links of one entry that can lead to a page of the site, each once,
/// in document order, without their fragment or query: as written, one per
/// line (04 M9, as for the `tx:` references). Which entry each leads to is
/// worked out when asked, since that depends on the others.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LinkRefs(String);

impl LinkRefs {
    /// The links in `texts`, each a text and its Markdown, written on the
    /// page at `page`: `[text](dest)` and `<https://…>`, in every part.
    /// Links in raw HTML aren't read.
    pub(crate) fn of<'d>(
        page: Option<&str>,
        texts: impl Iterator<Item = (&'d str, &'d Markdown)>,
    ) -> Self {
        let mut seen = BTreeSet::new();
        let mut out = String::new();
        for (text, md) in texts {
            let links = md.nodes.iter().filter_map(|n| match &n.kind {
                NodeKind::Link(link) => Some(link.dest.as_str()),
                _ => None,
            });
            let autolinks = md
                .atoms
                .iter()
                .filter(|a| a.kind == AtomKind::Autolink)
                .filter_map(|a| text.get(a.start + 1..a.end.checked_sub(1)?));
            for dest in links.chain(autolinks) {
                let dest = dest.split(['#', '?']).next().unwrap_or_default();
                // An entity can put a line break in a destination.
                if dest.contains(char::is_control)
                    || !may_lead_to_a_page(page, dest)
                    || !seen.insert(dest)
                {
                    continue;
                }
                out.push_str(dest);
                out.push('\n');
            }
        }
        Self(out)
    }

    /// The links in `lines`, for tests.
    #[cfg(test)]
    pub(crate) fn from_lines(lines: &str) -> Self {
        Self(lines.to_owned())
    }

    /// Whether one of them, written on the page at `page` of the site at
    /// `base`, leads to the entry with ID `id` or to one of `addresses`.
    pub(crate) fn lead_to(
        &self,
        page: Option<&str>,
        base: Option<&SiteUrl>,
        id: &str,
        addresses: &BTreeSet<&str>,
    ) -> bool {
        self.0.lines().any(|dest| {
            let path = match target(page, dest) {
                Target::Entry { id: to, .. } => return to == id,
                Target::Address(path) => path,
                Target::Other => base.and_then(|b| on_this_site(b, dest)),
            };
            path.is_some_and(|p| addresses.contains(p.as_str()))
        })
    }
}

/// What a page's link becomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Link {
    /// It stays as written.
    AsWritten,
    /// It leads to this URL.
    To(String),
    /// It leads nowhere: the words stay without a link.
    Gone,
}

/// What resolves a page's links as they are written ([`PageLinks`]).
pub(crate) trait Links {
    /// What a link to `dest` becomes (spec §7.9).
    fn resolve(&self, dest: &str) -> Link;
}

/// Why a link leads nowhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// No entry has the ID.
    Entry,
    /// No page is at the address.
    Address,
    /// It leads to a draft.
    Draft,
}

/// The links of one page, resolved against the loaded site.
#[derive(Debug)]
pub(crate) struct PageLinks<'a> {
    index: &'a SiteIndex,
    /// The entry whose page it is; the root page without one.
    entry: Option<&'a IndexedEntry>,
    /// Whether links that lead nowhere are reported.
    report: bool,
    /// The former addresses that forward, worked out for the first
    /// hand-written address that is no entry's, once for the page and its
    /// copies (04 M9).
    forwards: Rc<OnceCell<BTreeSet<&'a str>>>,
    /// The destinations reported, each once, and their diagnostics.
    missing: RefCell<(BTreeSet<String>, Vec<Diagnostic>)>,
}

impl<'a> PageLinks<'a> {
    /// The links of `entry`'s page, or of the root page without one; those
    /// that lead nowhere are reported.
    pub(crate) fn new(index: &'a SiteIndex, entry: Option<&'a IndexedEntry>) -> Self {
        Self {
            index,
            entry,
            report: true,
            forwards: Rc::default(),
            missing: RefCell::default(),
        }
    }

    /// The links of a copy of `entry`'s text (`fragments.json`): as on its
    /// own page, which reports them.
    pub(crate) fn of_copy(index: &'a SiteIndex, entry: &'a IndexedEntry) -> Self {
        Self::new(index, None).copy_of(entry)
    }

    /// The links of a copy of `entry`'s text on this page (a transclusion):
    /// as on `entry`'s own page, which reports them.
    pub(crate) fn copy_of(&self, entry: &'a IndexedEntry) -> Self {
        Self {
            index: self.index,
            entry: Some(entry),
            report: false,
            forwards: Rc::clone(&self.forwards),
            missing: RefCell::default(),
        }
    }

    /// The page's logical path, for a relative URL: `_drafts/<id>` for a
    /// draft without an address.
    fn page(&self) -> &str {
        self.entry.map_or("", |e| e.path.as_str())
    }

    /// The page's address, unless it is a draft without one.
    fn address(&self) -> Option<&str> {
        self.entry
            .is_none_or(|e| !e.path.in_drafts())
            .then(|| self.page())
    }

    /// Whether `e` has a page readers can open. The page being written has
    /// one, even while its entry is a draft.
    fn on_site(&self, e: &IndexedEntry) -> bool {
        self.entry.is_some_and(|own| own.file == e.file) || (!e.is_draft() && self.index.visible(e))
    }

    /// Whether `path` forwards: a published entry lists it as a former
    /// address.
    fn forwards(&self, path: &str) -> bool {
        self.forwards
            .get_or_init(|| {
                self.index
                    .entries
                    .values()
                    .filter(|e| !e.is_draft() && self.index.visible(e))
                    .flat_map(|e| e.aliases.iter())
                    .collect()
            })
            .contains(path)
    }

    /// Whether `href` is a page-relative address of a page on the site.
    pub(crate) fn leads_to_page(&self, href: &str) -> bool {
        match target(self.address(), href) {
            Target::Address(Some(path)) => self.at(&path).is_ok(),
            _ => false,
        }
    }

    /// Whether a page is at `path`.
    fn at(&self, path: &str) -> Result<(), Why> {
        match self.index.entries.get(path) {
            Some(e) if self.on_site(e) => Ok(()),
            _ if self.forwards(path) => Ok(()),
            Some(_) => Err(Why::Draft),
            None => Err(Why::Address),
        }
    }

    /// The `W-LINK-MISSING` diagnostics of the links written so far.
    pub(crate) fn take_notes(&self) -> Vec<Diagnostic> {
        std::mem::take(&mut self.missing.borrow_mut().1)
    }
}

impl Links for PageLinks<'_> {
    fn resolve(&self, dest: &str) -> Link {
        let why = match target(self.address(), dest) {
            Target::Other => return Link::AsWritten,
            Target::Entry { id, fragment } => {
                let found = EntryId::parse(id)
                    .ok()
                    .and_then(|id| self.index.by_id_any(id.as_str()));
                match found {
                    Some(e) if self.on_site(e) => {
                        let url = relative_url(self.page(), e.path.as_str());
                        return Link::To(format!("{url}{fragment}"));
                    }
                    Some(_) => Why::Draft,
                    None => Why::Entry,
                }
            }
            Target::Address(None) => Why::Address,
            Target::Address(Some(path)) => match self.at(&path) {
                Ok(()) => return Link::AsWritten,
                Err(why) => why,
            },
        };
        if self.report {
            self.note(dest, why);
        }
        Link::Gone
    }
}

impl PageLinks<'_> {
    /// Reports `dest`, once, and at most [`MAX_REPORTS_PER_CALL`] of them
    /// (04 M9).
    fn note(&self, dest: &str, why: Why) {
        let mut missing = self.missing.borrow_mut();
        let (seen, notes) = &mut *missing;
        if notes.len() >= MAX_REPORTS_PER_CALL || !seen.insert(dest.to_owned()) {
            return;
        }
        let shown = shown_code(dest);
        let message = if notes.len() + 1 == MAX_REPORTS_PER_CALL {
            "more links on this page lead to no page; they aren't listed".to_owned()
        } else {
            match why {
                _ if self.index.profile == IndexProfile::Publish => format!(
                    "the link to {shown} leads to no page on the published site, so only its \
                     words are shown"
                ),
                Why::Entry => {
                    format!("no entry has the ID in {shown}, so only the link's words are shown")
                }
                Why::Address => {
                    format!("no page is at {shown}, so only the link's words are shown")
                }
                Why::Draft => format!(
                    "{shown} is a draft, so only the link's words are shown until it is \
                     published"
                ),
            }
        };
        notes.push(Diagnostic::warning(W_LINK_MISSING, message).with_origin(Origin::RenderCore));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(page: &str, dest: &str) -> Target<'static> {
        match target(Some(page), dest) {
            Target::Address(p) => Target::Address(p),
            Target::Other => Target::Other,
            Target::Entry { .. } => panic!("{dest}"),
        }
    }

    /// Spec §7.9: the destination is read as `entry:`, an ID, and a
    /// fragment.
    #[test]
    fn dec35_entry_destination() {
        for (dest, id, fragment) in [
            ("entry:a", "a", ""),
            ("entry:a#b", "a", "#b"),
            ("entry:a#b#c", "a", "#b#c"),
            ("entry:a#", "a", ""),
            ("entry:", "", ""),
            ("entry:a?x", "a?x", ""),
        ] {
            assert_eq!(target(None, dest), Target::Entry { id, fragment }, "{dest}");
        }
    }

    /// Spec §7.9: page-relative addresses name a page; files, other sites
    /// and places on the same page aren't covered.
    #[test]
    fn dec35_handwritten_destination() {
        let at = |p: &str| Target::Address(Some(p.to_owned()));
        for (dest, want) in [
            ("../b/", at("blog/b")),
            ("../b", at("blog/b")),
            ("../b/#sec", at("blog/b")),
            ("../b/?q=1", at("blog/b")),
            ("../b/index.html", at("blog/b")),
            ("index.html", at("blog/a")),
            ("./", at("blog/a")),
            ("..", at("blog")),
            ("../../", at("")),
            ("../../index.html", at("")),
            ("../caf%C3%A9/", at("blog/café")),
            ("../../../x/", Target::Address(None)),
            ("../%zz/", Target::Address(None)),
            ("paper.pdf", Target::Other),
            ("../paper%2Epdf", Target::Other),
            ("other.md", Target::Other),
            ("#sec", Target::Other),
            ("?q", Target::Other),
            ("", Target::Other),
            ("/blog/b/", Target::Other),
            ("//example.org/", Target::Other),
            ("https://example.org/blog/b/", Target::Other),
            ("mailto:a@example.org", Target::Other),
        ] {
            assert_eq!(address("blog/a", dest), want, "{dest}");
        }
        assert_eq!(target(None, "../b/"), Target::Other);
    }

    /// TR6, DEC-35: full and rooted addresses are matched against the
    /// site's own base URL.
    #[test]
    fn dec35_addresses_on_this_site() {
        let at = |base: &str, dest: &str| on_this_site(&SiteUrl::parse(base).unwrap(), dest);
        let own = "https://example.org/";
        for (dest, want) in [
            ("https://example.org/blog/a/", Some("blog/a")),
            ("HTTP://Example.ORG/blog/a", Some("blog/a")),
            ("//example.org/blog/a/index.html", Some("blog/a")),
            ("/blog/a/", Some("blog/a")),
            ("https://example.org", Some("")),
            ("https://example.org/", Some("")),
            ("/", Some("")),
            ("https://example.org/paper.pdf", None),
            ("https://example.org.evil.example/blog/a/", None),
            ("https://www.example.org/blog/a/", None),
            ("https://example.org:8080/blog/a/", None),
            ("mailto:a@example.org", None),
        ] {
            assert_eq!(at(own, dest).as_deref(), want, "{dest}");
        }
        let project = "https://login.github.io/repo/";
        for (dest, want) in [
            ("https://login.github.io/repo/blog/a/", Some("blog/a")),
            ("/repo/blog/a/", Some("blog/a")),
            ("https://login.github.io/repo", Some("")),
            ("https://login.github.io/other/blog/a/", None),
            ("https://login.github.io/repository/", None),
            ("/blog/a/", None),
            ("https://login.github.io/", None),
        ] {
            assert_eq!(at(project, dest).as_deref(), want, "{dest}");
        }
    }
}

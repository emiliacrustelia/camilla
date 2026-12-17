//! Step 2: slots and contributions (A5; 01 §3.2 step 2; DEC-20 D8;
//! phase 12 decisions E and F).
//!
//! Every entry in the profile's view, without blocking errors, whose module
//! resolves contributes its effective manifest's `[[contributions]]`
//! (01 §2.1: one set per contributing instance, manifest data only). For
//! the page being assembled, [`fill`]:
//!
//! 1. keeps a contribution with no `target`, or one whose `target.modules`
//!    holds a module of the page's chain (a target matches the module and
//!    its descendants, DEC-20 D8);
//! 2. applies the author's `config.toml [slots]` by `<module-id>/<name>`
//!    (decision F): `hide` leaves it off; `move` puts it in another slot,
//!    unless that breaks the item rule (`head-link` only in `head-links`)
//!    or the page has no such slot (`W-SLOTS-OVERRIDE`, and it stays);
//! 3. keeps it only in a slot the page has: a standard slot
//!    ([`STANDARD_SLOTS`](model::checks::STANDARD_SLOTS)) or an inner slot
//!    the page module provides. Any other slot is left off silently:
//!    install already warned (`W-MANIFEST-SLOT-UNRESOLVED`);
//! 4. leaves off a `requires-js` contribution on a page whose module doesn't
//!    require JavaScript, with `W-SLOT-NEEDS-JS` (A5, requirement M7);
//! 5. expands `{instance}` and `{title}`, checks the `href` again with the
//!    install rule ([`href_ok`]; `W-SLOT-HREF` and left off when it fails)
//!    and renders the item with every attribute and text escaped (04 M7);
//! 6. orders each slot: the author's `order.<slot>` list first, in its
//!    order, then `order` ascending (absent after every number), the
//!    declaring module id, the contributing instance's path and the
//!    contribution's `name` (DEC-20 D8).
//!
//! An override naming a contribution that no contributing instance has
//! gives `W-SLOTS-OVERRIDE` too, so removing a module never breaks the
//! build (decision F). `icon` isn't rendered until Design 22 (phase 27);
//! a `link` always has a label, so it renders as a text link.
//!
//! Contributions stay in their slot (A5 containment). Items in the body's
//! slots go through step 7's policy check with the module's output; head
//! links are outside it, so they are written here from checked fields
//! only: an allowed `rel`, an `href` that passes the install rule before
//! and after expansion, and escaped values (04 M7, T8.6).

use std::collections::{BTreeMap, BTreeSet};

use model::checks::is_standard_slot;
use model::effective::EffectiveManifest;
use model::manifest::{Contribution, ContributionItem};
use model::site_config::{ContributionRef, SlotOverrides};
use model::validate::{ALLOWED_RELS, href_ok};
use model::{Diagnostic, ModuleId, Origin};

use super::{W_SLOT_HREF, W_SLOT_NEEDS_JS, W_SLOTS_OVERRIDE};
use crate::index::{IndexedEntry, SiteIndex};
use crate::render::esc;
use crate::transclude::relative_url;

/// The one slot whose items are `<link>` elements in the head (DEC-20 D8).
const HEAD_LINKS: &str = "head-links";

/// What step 2 gives the page.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Filled {
    /// `<link …>` elements for the head (`head-links`), in order.
    pub head_links: Vec<String>,
    /// Every other slot that has items, standard (`header`, `after-entry`,
    /// `footer`) or one of the page module's inner slots: its `<li>…</li>`
    /// items, in order.
    pub items: BTreeMap<String, Vec<String>>,
    /// `W-SLOT-NEEDS-JS`, `W-SLOT-HREF` and `W-SLOTS-OVERRIDE` (codes in
    /// `super::`).
    pub warnings: Vec<Diagnostic>,
}

/// A contribution's identity, borrowed: the declaring module and its
/// `name` (DEC-20 D8; decision F). Every page looks at every contributing
/// instance, so nothing is copied per contribution (04 M9).
type Id<'a> = (&'a ModuleId, &'a str);

fn id_of(r: &ContributionRef) -> Id<'_> {
    (&r.module, &r.name)
}

/// `<module-id>/<name>`, as messages show it.
fn shown_id((module, name): Id<'_>) -> String {
    format!("{module}/{name}")
}

/// One contribution placed on the page, before ordering.
struct Placed<'a> {
    slot: &'a str,
    /// Its position in the author's `order.<slot>` list, if listed.
    listed: Option<usize>,
    order: Option<i32>,
    id: Id<'a>,
    instance: &'a str,
    html: String,
}

impl Placed<'_> {
    /// The sort key: listed first, in list order; then `order` with absent
    /// after every number, module id, instance path and name (DEC-20 D8).
    fn key(&self) -> impl Ord + '_ {
        let (module, name) = self.id;
        (
            self.listed.is_none(),
            self.listed,
            self.order.is_none(),
            self.order,
            module,
            self.instance,
            name,
        )
    }
}

/// Warnings, each kept once: a refused `move` is the same for every
/// instance of the contribution.
#[derive(Default)]
struct Warnings {
    seen: BTreeSet<(String, String)>,
    list: Vec<Diagnostic>,
}

impl Warnings {
    fn push(&mut self, code: &str, field: Option<&str>, message: String) {
        if !self.seen.insert((code.to_owned(), message.clone())) {
            return;
        }
        let mut d = Diagnostic::warning(code, message).with_origin(Origin::RenderCore);
        if let Some(field) = field {
            d = d.with_field(field);
        }
        self.list.push(d);
    }
}

/// An entry path as a message shows it.
fn shown(path: &str) -> String {
    if path.is_empty() {
        "the root page".to_owned()
    } else {
        format!("'{path}'")
    }
}

/// Fills the page's slots from the site's contributions (A5; 01 §3.2 step
/// 2; DEC-20 D8; phase 12 decisions E and F). `effective` is the page
/// module's folded manifest.
pub(crate) fn fill(
    index: &SiteIndex,
    page: &IndexedEntry,
    effective: &EffectiveManifest,
) -> Filled {
    let none = SlotOverrides::default();
    let overrides = index.config.as_ref().map_or(&none, |c| &c.slots);
    let hidden: BTreeSet<Id<'_>> = overrides.hide.iter().map(id_of).collect();
    let moves: BTreeMap<Id<'_>, &str> = overrides
        .moves
        .iter()
        .map(|(r, to)| (id_of(r), to.as_str()))
        .collect();
    let page_path = page.path.as_str();
    let has_slot =
        |slot: &str| is_standard_slot(slot) || effective.slots_provided.iter().any(|s| s == slot);

    let mut warnings = Warnings::default();
    let mut known: BTreeSet<Id<'_>> = BTreeSet::new();
    let mut placed: Vec<Placed<'_>> = Vec::new();
    for instance in index.entries.values() {
        if !index.visible(instance) || instance.blocking_errors().next().is_some() {
            continue;
        }
        let Ok(manifest) = index.effective(instance) else {
            continue;
        };
        for (declarer, c) in &manifest.contributions {
            let id: Id<'_> = (declarer, &c.name);
            known.insert(id);
            let reaches = c
                .target
                .as_ref()
                .is_none_or(|t| t.modules.iter().any(|m| effective.chain.contains(m)));
            if !reaches || hidden.contains(&id) {
                continue;
            }
            let mut slot = c.slot.as_str();
            if let Some(&to) = moves.get(&id).filter(|to| **to != slot) {
                if !item_fits(c.item, to) {
                    let rule = match c.item {
                        ContributionItem::HeadLink => "a head-link goes only in head-links",
                        ContributionItem::Link => "a link can't go in head-links",
                    };
                    warnings.push(
                        W_SLOTS_OVERRIDE,
                        Some("slots.move"),
                        format!(
                            "config.toml [slots] moves {} to '{to}', but {rule}; it stays in \
                             '{slot}'",
                            shown_id(id)
                        ),
                    );
                } else if !has_slot(to) {
                    warnings.push(
                        W_SLOTS_OVERRIDE,
                        Some("slots.move"),
                        format!(
                            "config.toml [slots] moves {} to '{to}', but {} has no slot \
                             '{to}'; it stays in '{slot}'",
                            shown_id(id),
                            shown(page_path)
                        ),
                    );
                } else {
                    slot = to;
                }
            }
            // A slot the page lacks was warned about at install; an item
            // in the wrong slot was refused there (the snapshot's
            // manifests may be hand-edited, so it is checked again).
            if !has_slot(slot) || !item_fits(c.item, slot) {
                continue;
            }
            if c.requires_js && !effective.requires_js {
                warnings.push(
                    W_SLOT_NEEDS_JS,
                    None,
                    format!(
                        "the contribution {} of {} needs JavaScript, and {} doesn't load \
                         it: the contribution is left off",
                        shown_id(id),
                        shown(instance.path.as_str()),
                        shown(page_path)
                    ),
                );
                continue;
            }
            match render(c, instance, page_path) {
                Ok(Some(html)) => placed.push(Placed {
                    slot,
                    listed: overrides
                        .order
                        .get(slot)
                        .and_then(|list| list.iter().position(|r| id_of(r) == id)),
                    order: c.order,
                    id,
                    instance: instance.path.as_str(),
                    html,
                }),
                // Refused at install: no `rel` or no label.
                Ok(None) => {}
                Err(why) => warnings.push(
                    W_SLOT_HREF,
                    None,
                    format!(
                        "the contribution {} of {}: {why} once {{instance}} and {{title}} \
                         are expanded; it is left off {}",
                        shown_id(id),
                        shown(instance.path.as_str()),
                        shown(page_path)
                    ),
                ),
            }
        }
    }

    // Overrides that name nothing on the site come first.
    let mut unknown = Warnings::default();
    let references =
        overrides
            .hide
            .iter()
            .map(|r| ("slots.hide".to_owned(), r))
            .chain(overrides.moves.keys().map(|r| ("slots.move".to_owned(), r)))
            .chain(overrides.order.iter().flat_map(|(slot, list)| {
                list.iter().map(move |r| (format!("slots.order.{slot}"), r))
            }));
    for (field, r) in references {
        if !known.contains(&id_of(r)) {
            unknown.push(
                W_SLOTS_OVERRIDE,
                Some(field.as_str()),
                format!(
                    "config.toml [slots] names {r} in {field}, but no entry on the site \
                     contributes it; the override is ignored"
                ),
            );
        }
    }

    placed.sort_by(|a, b| a.key().cmp(&b.key()));
    let mut filled = Filled {
        warnings: unknown.list,
        ..Filled::default()
    };
    filled.warnings.extend(warnings.list);
    for p in placed {
        if p.slot == HEAD_LINKS {
            filled.head_links.push(p.html);
        } else {
            filled
                .items
                .entry(p.slot.to_owned())
                .or_default()
                .push(p.html);
        }
    }
    filled
}

/// The item rule (DEC-20 D8): a `head-link` only in `head-links`, a `link`
/// anywhere else.
fn item_fits(item: ContributionItem, slot: &str) -> bool {
    (item == ContributionItem::HeadLink) == (slot == HEAD_LINKS)
}

/// The item's HTML (01 §3.2 step 2: v1 items are structured and rendered
/// here, never raw HTML; A5). `Ok(None)` for an item install refuses (a
/// `head-link` without `rel`, a `link` without a label, a `rel` outside
/// [`ALLOWED_RELS`], an `href` template that breaks the install rule):
/// snapshots can be hand-edited, and head links are outside step 7's
/// check (04 M7, T8.6; phase 12 security review). `Err` says how the
/// expanded `href` breaks the install rule (04 M7).
fn render(
    c: &Contribution,
    instance: &IndexedEntry,
    page_path: &str,
) -> Result<Option<String>, String> {
    let rel = c.rel.as_deref().filter(|r| !r.trim().is_empty());
    if rel.is_some_and(|r| !ALLOWED_RELS.contains(&r)) || href_ok(&c.href).is_err() {
        return Ok(None);
    }
    let url = relative_url(page_path, instance.path.as_str());
    let href = expand_href(&c.href, &instance.title, &url)?;
    href_ok(&href).map_err(|why| format!("href '{href}' {why}"))?;
    let label = c
        .label
        .as_deref()
        .map(|text| expand(text, &instance.title, &url));
    Ok(match c.item {
        ContributionItem::HeadLink => rel.map(|rel| {
            let mut html = format!("<link rel=\"{}\" href=\"{}\"", esc(rel), esc(&href));
            if let Some(mime) = &c.mime {
                html.push_str(&format!(" type=\"{}\"", esc(mime)));
            }
            if let Some(label) = &label {
                html.push_str(&format!(" title=\"{}\"", esc(label)));
            }
            html.push('>');
            html
        }),
        ContributionItem::Link => label.filter(|l| !l.trim().is_empty()).map(|label| {
            // Only a page that loads JavaScript gets an item that needs
            // it; marked, the noscript style hides it from a reader who
            // has JavaScript off (requirement M7; phase 12 PROPOSAL,
            // accepted 2026-12-17).
            let li = if c.requires_js {
                "<li data-requires-js=\"\">"
            } else {
                "<li>"
            };
            let mut html = format!("{li}<a href=\"{}\"", esc(&href));
            if let Some(rel) = rel {
                html.push_str(&format!(" rel=\"{}\"", esc(rel)));
            }
            html.push_str(&format!(">{}</a></li>", esc(&label)));
            html
        }),
    })
}

/// [`expand`] for an `href`: `{title}` becomes one percent-encoded path
/// segment (RFC 3986 unreserved characters kept), so a title with a space
/// or a `/` still makes a working link that stays where the template put
/// it. A title that is `.` or `..` would be a dot segment and climb out of
/// the instance's folder, so it is refused (04 M7; phase 12 security
/// review).
fn expand_href(href: &str, title: &str, url: &str) -> Result<String, String> {
    if href.contains("{title}") && matches!(title, "." | "..") {
        return Err(format!(
            "href '{href}': the title '{title}' can't be a URL segment"
        ));
    }
    let mut segment = String::with_capacity(title.len());
    for b in title.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            segment.push(char::from(b));
        } else {
            segment.push_str(&format!("%{b:02X}"));
        }
    }
    Ok(expand(href, &segment, url))
}

/// Expands `{instance}` and `{title}` in `text` in one pass, so text a
/// title brings in is never expanded again (DEC-20 D8: the title as plain
/// text). `url` is the contributing instance's page relative to the page
/// being assembled, a folder ending in `/` ([`relative_url`]: `./`, `../`,
/// `a/`). Before a `/` its own trailing `/` is dropped, so
/// `{instance}/feed.xml` gives `./feed.xml`, `../feed.xml` or
/// `a/feed.xml`: the join adds no `//`, and the result stays page-relative
/// (05 B9). Before `?`, `#` or nothing, the folder URL is kept whole.
fn expand(text: &str, title: &str, url: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        if let Some(after) = after.strip_prefix("instance}") {
            let folder = if after.starts_with('/') {
                url.strip_suffix('/').unwrap_or(url)
            } else {
                url
            };
            out.push_str(folder);
            rest = after;
        } else if let Some(after) = after.strip_prefix("title}") {
            out.push_str(title);
            rest = after;
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A root module with a renderer: `module_keys` go in `[module]`, `rest`
    /// after `[renderer]`.
    fn manifest(id: &str, module_keys: &str, rest: &str) -> (String, String) {
        let src = format!(
            "[module]\nid = \"{id}\"\nversion = \"1.0.0\"\nhost-api = \"^0.1\"\n\
             format = \"f/1\"\n{module_keys}\n[renderer]\nwasm = \"renderer.wasm\"\n\
             sha256 = \"{}\"\n{rest}",
            "0".repeat(64)
        );
        (id.to_owned(), src)
    }

    /// A `[[contributions]]` table.
    fn contribution(name: &str, slot: &str, item: &str, fields: &str) -> String {
        format!(
            "[[contributions]]\nname = \"{name}\"\nslot = \"{slot}\"\nitem = \"{item}\"\n{fields}\n"
        )
    }

    /// The modules most tests use: `t.blog` (no JavaScript, inner slot
    /// `aside`), its child `t.kid`, `t.js` (requires JavaScript), `t.other`,
    /// and `t.feed`, which contributes.
    fn modules() -> Vec<(String, String)> {
        vec![
            manifest("t.blog", "", "[slots]\nprovides = [\"aside\"]\n"),
            manifest(
                "t.kid",
                "parent = { id = \"t.blog\", version = \"^1\" }",
                "",
            ),
            manifest("t.js", "requires-js = true", ""),
            manifest("t.other", "", ""),
            manifest(
                "t.feed",
                "",
                &[
                    contribution(
                        "feed",
                        "head-links",
                        "head-link",
                        "rel = \"alternate\"\nmime = \"application/atom+xml\"\n\
                         href = \"{instance}/feed.xml\"\nlabel = \"{title}\"\n\
                         target = { modules = [\"t.blog\"] }",
                    ),
                    contribution(
                        "subscribe",
                        "header",
                        "link",
                        "href = \"{instance}/feed.xml\"\nlabel = \"Subscribe\"\n\
                         target = { modules = [\"t.blog\"] }\norder = 100",
                    ),
                    contribution(
                        "live",
                        "footer",
                        "link",
                        "href = \"{instance}#live\"\nlabel = \"Live\"\nrequires-js = true",
                    ),
                    contribution(
                        "note",
                        "aside",
                        "link",
                        "href = \"{instance}\"\nlabel = \"Note\"\nrel = \"me\"",
                    ),
                    contribution(
                        "lost",
                        "sidebar",
                        "link",
                        "href = \"{instance}\"\nlabel = \"Lost\"",
                    ),
                ]
                .concat(),
            ),
        ]
    }

    /// An entry: logical path, module reference, title, extra header keys.
    type Entry<'a> = (&'a str, &'a str, &'a str, &'a str);

    /// A publish-profile index of `entries`, with a lock row per manifest
    /// and, when `slots` is given, a config whose `[slots]` holds it.
    fn site(manifests: &[(String, String)], slots: Option<&str>, entries: &[Entry]) -> SiteIndex {
        let mut lock = String::from("version = 1\n");
        for (id, _) in manifests {
            lock.push_str(&format!(
                "[[module]]\nid = \"{id}\"\nversion = \"1.0.0\"\nsha256 = \"{}\"\n\
                 source = \"package\"\n",
                "0".repeat(64)
            ));
        }
        let config = slots.map(|s| {
            format!(
                "url = \"https://example.org/\"\ntitle = \"T\"\nlang = \"en\"\n\
                 citation-style = \"apa\"\n[slots]\n{s}\n"
            )
        });
        let entries: Vec<serde_json::Value> = entries
            .iter()
            .map(|(path, module, title, extra)| {
                let (file, id) = if path.is_empty() {
                    ("_source/index.md".to_owned(), "root".to_owned())
                } else {
                    (format!("_source/{path}.md"), path.replace('/', "-"))
                };
                let source = format!(
                    "+++\nid = \"{id}\"\nmodule = \"{module}\"\n{extra}\n+++\n\
                     ::: title\n{title}\n:::\n::: body\nB\n:::\n"
                );
                serde_json::json!({"path": file, "source": source})
            })
            .collect();
        let manifests: Vec<serde_json::Value> = manifests
            .iter()
            .map(|(id, src)| serde_json::json!({"id": id, "version": "1.0.0", "source": src}))
            .collect();
        let snap = serde_json::json!({
            "version": 1, "profile": "publish", "config": config, "lock": lock,
            "manifests": manifests, "files": [], "entries": entries,
        });
        let index = SiteIndex::load(&serde_json::to_vec(&snap).unwrap()).unwrap();
        let problems: Vec<_> = index
            .diagnostics()
            .iter()
            .filter(|d| d.diagnostic.code == crate::diag::E_SITE_FILE)
            .collect();
        assert!(problems.is_empty(), "{problems:?}");
        index
    }

    fn fill_at(index: &SiteIndex, path: &str) -> Filled {
        let page = index.entries.get(path).expect("the page");
        let effective = index.effective(page).expect("the page's module resolves");
        fill(index, page, effective)
    }

    /// The labels of `<li><a …>LABEL</a></li>` items.
    fn labels(items: Option<&Vec<String>>) -> Vec<&str> {
        items
            .map(|v| v.as_slice())
            .unwrap_or_default()
            .iter()
            .map(|i| {
                // Labels are escaped, so the last `>` before `</a>` ends
                // the `<a …>` tag.
                let end = i.find("</a>").unwrap_or(i.len());
                let start = i[..end].rfind('>').map_or(0, |s| s + 1);
                &i[start..end]
            })
            .collect()
    }

    fn codes(f: &Filled) -> Vec<&str> {
        f.warnings.iter().map(|d| d.code.as_str()).collect()
    }

    const FEED: Entry = ("feeds/main", "t.feed@1", "Main feed", "");

    /// DEC-20 D8: a target matches the module and its descendants; no target
    /// means every page.
    #[test]
    fn a5_target_matches_descendants() {
        let i = site(
            &modules(),
            None,
            &[
                ("blog", "t.blog@1", "Blog", ""),
                ("kid", "t.kid@1", "Kid", ""),
                ("other", "t.other@1", "Other", ""),
                ("js", "t.js@1", "JS", ""),
                FEED,
            ],
        );
        let link = "<link rel=\"alternate\" href=\"../feeds/main/feed.xml\" \
                    type=\"application/atom+xml\" title=\"Main feed\">";
        let subscribe = "<li><a href=\"../feeds/main/feed.xml\">Subscribe</a></li>";
        for page in ["blog", "kid"] {
            let f = fill_at(&i, page);
            assert_eq!(f.head_links, [link], "{page}");
            assert_eq!(f.items.get("header"), Some(&vec![subscribe.to_owned()]));
        }
        for page in ["other", "js"] {
            let f = fill_at(&i, page);
            assert!(f.head_links.is_empty(), "{page}");
            assert_eq!(f.items.get("header"), None, "{page}");
        }
        // `live` has no target: it reaches the JavaScript page, which isn't
        // a t.blog page.
        let js = fill_at(&i, "js");
        assert_eq!(
            js.items.get("footer"),
            Some(&vec![
                "<li data-requires-js=\"\"><a href=\"../feeds/main/#live\">Live</a></li>"
                    .to_owned()
            ])
        );
        assert!(js.warnings.is_empty(), "{:?}", js.warnings);
    }

    /// A5, requirement M7: a `requires-js` contribution is left off a page
    /// whose module doesn't require JavaScript, with one warning naming it,
    /// its instance and the page; a page that requires JavaScript keeps it,
    /// marked `data-requires-js` so the noscript style hides it (phase 12
    /// PROPOSAL, accepted 2026-12-17).
    #[test]
    fn a5_requires_js_contribution_dropped_with_warning() {
        let i = site(
            &modules(),
            None,
            &[
                ("blog", "t.blog@1", "Blog", ""),
                ("js", "t.js@1", "JS", ""),
                FEED,
            ],
        );
        let blog = fill_at(&i, "blog");
        assert_eq!(blog.items.get("footer"), None);
        assert_eq!(codes(&blog), [W_SLOT_NEEDS_JS]);
        let message = &blog.warnings[0].message;
        for part in ["t.feed/live", "'feeds/main'", "'blog'"] {
            assert!(message.contains(part), "{part}: {message}");
        }
        let js = fill_at(&i, "js");
        assert_eq!(labels(js.items.get("footer")), ["Live"]);
        assert!(
            js.items.get("footer").is_some_and(|items| items
                .iter()
                .all(|li| li.starts_with("<li data-requires-js=\"\">"))),
            "{:?}",
            js.items
        );
        assert!(js.warnings.is_empty());
    }

    /// Manifests for ordering: `t.a` and `t.b` contribute to `footer` with
    /// and without `order`; labels say `<instance title> <name>`.
    fn order_modules() -> Vec<(String, String)> {
        let link = |name: &str, order: &str| {
            contribution(
                name,
                "footer",
                "link",
                &format!("href = \"{{instance}}\"\nlabel = \"{{title}} {name}\"\n{order}"),
            )
        };
        let mut m = modules();
        m.push(manifest(
            "t.b",
            "",
            &[
                link("ab", ""),
                link("zz", "order = 1"),
                link("aa", ""),
                link("mm", "order = 5"),
            ]
            .concat(),
        ));
        m.push(manifest(
            "t.a",
            "",
            &[
                link("bb", ""),
                link("big", "order = 2147483647"),
                link("zz", "order = 5"),
                link("neg", "order = -3"),
            ]
            .concat(),
        ));
        m
    }

    const ORDER_ENTRIES: [Entry; 4] = [
        ("blog", "t.blog@1", "Blog", ""),
        ("x/one", "t.b@1", "One", ""),
        ("x/two", "t.b@1", "Two", ""),
        ("y", "t.a@1", "Y", ""),
    ];

    /// DEC-20 D8: `order` ascending, absent after every number; ties break
    /// on the module id, then the instance path, then the name.
    #[test]
    fn a5_order_ties_break_on_module_instance_name() {
        let i = site(&order_modules(), None, &ORDER_ENTRIES);
        let f = fill_at(&i, "blog");
        assert_eq!(
            labels(f.items.get("footer")),
            [
                "Y neg", "One zz", "Two zz", "Y zz", "One mm", "Two mm", "Y big", "Y bb", "One aa",
                "One ab", "Two aa", "Two ab",
            ]
        );
        assert!(f.warnings.is_empty(), "{:?}", f.warnings);
    }

    /// Decision F: `hide` removes every instance of a contribution, `move`
    /// puts it in another slot, and `order.<slot>` puts the listed ones
    /// first in list order, the rest following by the default order.
    #[test]
    fn a5_override_hide_move_order() {
        let mut entries = ORDER_ENTRIES.to_vec();
        entries.push(FEED);
        let plain = site(&order_modules(), None, &entries);
        let before = fill_at(&plain, "blog");
        assert_eq!(labels(before.items.get("header")), ["Subscribe"]);
        assert!(labels(before.items.get("footer")).contains(&"One mm"));
        assert_eq!(codes(&before), [W_SLOT_NEEDS_JS]);

        let i = site(
            &order_modules(),
            Some(
                "hide = [\"t.b/mm\", \"t.feed/live\"]\n\
                 move = { \"t.feed/subscribe\" = \"footer\" }\n\
                 order = { footer = [\"t.a/bb\", \"t.feed/subscribe\", \"t.b/aa\"] }",
            ),
            &entries,
        );
        let f = fill_at(&i, "blog");
        assert_eq!(f.items.get("header"), None);
        assert_eq!(
            labels(f.items.get("footer")),
            [
                "Y bb",
                "Subscribe",
                "One aa",
                "Two aa",
                "Y neg",
                "One zz",
                "Two zz",
                "Y zz",
                "Y big",
                "One ab",
                "Two ab",
            ]
        );
        // A hidden contribution needs no warning, even one that needs
        // JavaScript.
        assert!(f.warnings.is_empty(), "{:?}", f.warnings);
    }

    /// Decision F: an override naming a contribution no entry contributes
    /// is ignored with one `W-SLOTS-OVERRIDE` per reference; one that
    /// exists elsewhere on the site, if not on this page, isn't.
    #[test]
    fn a5_override_unknown_reference_warns() {
        let i = site(
            &modules(),
            Some(
                "hide = [\"t.gone/x\"]\nmove = { \"t.feed/nope\" = \"footer\" }\n\
                 order = { header = [\"t.feed/subscribe\", \"t.gone/y\"] }",
            ),
            &[("js", "t.js@1", "JS", ""), FEED],
        );
        let f = fill_at(&i, "js");
        let got: Vec<(&str, Option<&str>)> = f
            .warnings
            .iter()
            .map(|d| (d.code.as_str(), d.field.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                (W_SLOTS_OVERRIDE, Some("slots.hide")),
                (W_SLOTS_OVERRIDE, Some("slots.move")),
                (W_SLOTS_OVERRIDE, Some("slots.order.header")),
            ]
        );
        for (d, name) in f
            .warnings
            .iter()
            .zip(["t.gone/x", "t.feed/nope", "t.gone/y"])
        {
            assert!(d.message.contains(name), "{name}: {}", d.message);
        }
        assert_eq!(labels(f.items.get("footer")), ["Live"]);
    }

    /// Decision F: a `move` that would put a `head-link` outside
    /// `head-links`, a `link` into it, or an item in a slot the page lacks
    /// is refused with one `W-SLOTS-OVERRIDE` per page, and the item stays.
    #[test]
    fn a5_move_breaking_item_rule_refused() {
        let i = site(
            &modules(),
            Some(
                "hide = [\"t.feed/live\"]\n\
                 move = { \"t.feed/feed\" = \"footer\", \"t.feed/subscribe\" = \"head-links\", \
                 \"t.feed/note\" = \"sidebar\" }",
            ),
            &[
                ("blog", "t.blog@1", "Blog", ""),
                FEED,
                ("feeds/more", "t.feed@1", "More", ""),
            ],
        );
        let f = fill_at(&i, "blog");
        assert_eq!(f.head_links.len(), 2);
        assert!(f.head_links.iter().all(|l| l.starts_with("<link ")));
        assert_eq!(labels(f.items.get("header")), ["Subscribe", "Subscribe"]);
        assert_eq!(labels(f.items.get("aside")), ["Note", "Note"]);
        assert_eq!(f.items.get("footer"), None);
        assert_eq!(f.items.get("sidebar"), None);
        assert_eq!(codes(&f), [W_SLOTS_OVERRIDE; 3], "{:?}", f.warnings);
        for (d, (name, to)) in f.warnings.iter().zip([
            ("t.feed/feed", "'footer'"),
            ("t.feed/subscribe", "'head-links'"),
            ("t.feed/note", "'sidebar'"),
        ]) {
            assert!(
                d.message.contains(name) && d.message.contains(to),
                "{}",
                d.message
            );
        }
        // A move the page can take is applied.
        let ok = site(
            &modules(),
            Some("move = { \"t.feed/note\" = \"after-entry\" }"),
            &[("js", "t.js@1", "JS", ""), FEED],
        );
        assert_eq!(
            labels(fill_at(&ok, "js").items.get("after-entry")),
            ["Note"]
        );
    }

    /// `{instance}` is the contributing page relative to the assembled one
    /// (05 B9): no `//` from the join, nothing from the site root.
    #[test]
    fn a5_instance_placeholder_expands_page_relative() {
        let cases = [
            // (page, instance, `{instance}/feed.xml`, `{instance}`)
            ("blog/a", "blog/a", "./feed.xml", "./"),
            ("blog", "blog/a", "a/feed.xml", "a/"),
            ("blog/a", "blog", "../feed.xml", "../"),
            ("blog/a", "blog/b", "../b/feed.xml", "../b/"),
            ("blog/a", "", "../../feed.xml", "../../"),
            ("", "blog/a", "blog/a/feed.xml", "blog/a/"),
            ("", "", "./feed.xml", "./"),
        ];
        for (page, instance, file, folder) in cases {
            let url = relative_url(page, instance);
            let e = |s: &str| expand(s, "T", &url);
            assert_eq!(e("{instance}/feed.xml"), file, "{page} -> {instance}");
            assert_eq!(e("{instance}"), folder);
            assert_eq!(e("{instance}?p=2"), format!("{folder}?p=2"));
            assert_eq!(e("{instance}#f"), format!("{folder}#f"));
            for s in [
                "{instance}/feed.xml",
                "{instance}",
                "{instance}?p=2",
                "{instance}#f",
            ] {
                let out = e(s);
                assert!(!out.contains("//") && !out.starts_with('/'), "{out}");
                assert_eq!(href_ok(&out), Ok(()), "{out}");
            }
        }

        let here = manifest(
            "t.here",
            "",
            &contribution(
                "here",
                "after-entry",
                "link",
                "href = \"{instance}/x\"\nlabel = \"{title}\"",
            ),
        );
        let i = site(
            &[here],
            None,
            &[
                ("", "t.here@1", "Root", ""),
                ("blog", "t.here@1", "Blog", ""),
                ("blog/a", "t.here@1", "A", ""),
                ("blog/b", "t.here@1", "B", ""),
            ],
        );
        let hrefs = |page: &str| -> Vec<String> {
            fill_at(&i, page).items["after-entry"]
                .iter()
                .map(|li| li.split('"').nth(1).unwrap_or_default().to_owned())
                .collect()
        };
        assert_eq!(hrefs("blog/a"), ["../../x", "../x", "./x", "../b/x"]);
        assert_eq!(hrefs(""), ["./x", "blog/x", "blog/a/x", "blog/b/x"]);
        assert_eq!(hrefs("blog"), ["../x", "./x", "a/x", "b/x"]);
    }

    /// 04 M7: every attribute value and text is escaped, and a title is
    /// plain text: placeholders in it aren't expanded.
    #[test]
    fn a5_attributes_escaped() {
        let m = manifest(
            "t.esc",
            "",
            &[
                contribution(
                    "feed",
                    "head-links",
                    "head-link",
                    "rel = \"alternate\"\nmime = 'a\"b<c>'\nhref = \"{instance}/f.xml?a=1&b=2\"\n\
                     label = \"{title}\"",
                ),
                contribution(
                    "me",
                    "header",
                    "link",
                    "rel = \"me\"\nhref = \"{instance}\"\nlabel = \"{title} & co\"",
                ),
            ]
            .concat(),
        );
        let title = "Q \"&<'> {instance}";
        let i = site(&[m], None, &[("p", "t.esc@1", title, "")]);
        assert_eq!(i.entries["p"].title, title);
        let f = fill_at(&i, "p");
        assert_eq!(
            f.head_links,
            [
                "<link rel=\"alternate\" href=\"./f.xml?a=1&amp;b=2\" type=\"a&quot;b&lt;c&gt;\" \
              title=\"Q &quot;&amp;&lt;&#x27;&gt; {instance}\">"
            ]
        );
        assert_eq!(
            f.items["header"],
            [
                "<li><a href=\"./\" rel=\"me\">Q &quot;&amp;&lt;&#x27;&gt; {instance} &amp; co</a></li>"
            ]
        );
    }

    /// Only entries in the publish view contribute: not drafts, not entries
    /// with blocking errors, and not entries whose module doesn't resolve.
    #[test]
    fn a5_drafts_do_not_contribute() {
        let entries = [
            ("blog", "t.blog@1", "Blog", ""),
            ("feeds/draft", "t.feed@1", "Draft", "draft = true"),
            ("feeds/bad", "t.feed@1", "Bad", "draft = \"yes\""),
            ("feeds/gone", "t.gone@1", "Gone", ""),
        ];
        let i = site(&modules(), Some("hide = [\"t.feed/live\"]"), &entries);
        let f = fill_at(&i, "blog");
        assert!(f.head_links.is_empty(), "{:?}", f.head_links);
        assert!(f.items.is_empty(), "{:?}", f.items);
        // No published entry contributes t.feed/live, so the override names
        // nothing on the site.
        assert_eq!(codes(&f), [W_SLOTS_OVERRIDE]);

        let mut with_one = entries.to_vec();
        with_one.push(FEED);
        let i = site(&modules(), None, &with_one);
        let f = fill_at(&i, "blog");
        assert_eq!(f.head_links.len(), 1);
        assert!(f.head_links[0].contains("title=\"Main feed\""));
    }

    /// 04 M7 (phase 12 security review): `{title}` in an `href` is one
    /// percent-encoded path segment, so a title with a space or a `/` makes
    /// a working link; a title that is `.` or `..` would climb, so that
    /// item is left off with `W-SLOT-HREF`. The expanded `href` is checked
    /// again with the install rule.
    #[test]
    fn a5_expanded_href_rechecked() {
        let m = manifest(
            "t.q",
            "",
            &contribution(
                "q",
                "footer",
                "link",
                "href = \"{instance}/{title}/x\"\nlabel = \"{title}\"",
            ),
        );
        let i = site(
            &[m],
            None,
            &[
                ("a", "t.q@1", "Fine", ""),
                ("b", "t.q@1", "Not fine/ok?", ""),
                ("c", "t.q@1", "..", ""),
            ],
        );
        let f = fill_at(&i, "a");
        assert_eq!(
            f.items["footer"],
            [
                "<li><a href=\"./Fine/x\">Fine</a></li>",
                "<li><a href=\"../b/Not%20fine%2Fok%3F/x\">Not fine/ok?</a></li>",
            ]
        );
        assert_eq!(codes(&f), [W_SLOT_HREF]);
        let message = &f.warnings[0].message;
        assert!(
            message.contains("t.q/q") && message.contains("'c'") && message.contains("'..'"),
            "{message}"
        );
    }

    /// 04 M7, T8.6 (phase 12 security review): head links are outside step
    /// 7, so the install rules a hand-edited snapshot could skip are checked
    /// again: a `rel` outside the allowed four and an `href` template that
    /// breaks the install rule leave the item off.
    #[test]
    fn t8_6_install_rules_rechecked_at_assembly() {
        let fields = [
            contribution(
                "pre",
                "head-links",
                "head-link",
                "rel = \"preconnect\"\nhref = \"https://x.example/\"",
            ),
            contribution(
                "canon",
                "head-links",
                "head-link",
                "rel = \"canonical\"\nhref = \"https://x.example/\"",
            ),
            contribution("tpl", "footer", "link", "href = \"{title}\"\nlabel = \"T\""),
            contribution(
                "ok",
                "head-links",
                "head-link",
                "rel = \"me\"\nhref = \"https://x.example/\"",
            ),
        ]
        .concat();
        let i = site(
            &[manifest("t.r", "", &fields)],
            None,
            &[("a", "t.r@1", "https://x.example/", "")],
        );
        let f = fill_at(&i, "a");
        assert_eq!(
            f.head_links,
            ["<link rel=\"me\" href=\"https://x.example/\">"]
        );
        assert!(f.items.is_empty(), "{:?}", f.items);
        assert!(f.warnings.is_empty(), "{:?}", f.warnings);
    }

    /// 01 §3.2 step 2: inner slots only on pages whose module provides
    /// them; a contribution to a slot the page lacks is left off silently.
    #[test]
    fn a5_inner_slots_only_when_provided() {
        let i = site(
            &modules(),
            Some("hide = [\"t.feed/live\"]"),
            &[
                ("blog", "t.blog@1", "Blog", ""),
                ("kid", "t.kid@1", "Kid", ""),
                ("js", "t.js@1", "JS", ""),
                FEED,
            ],
        );
        for page in ["blog", "kid"] {
            let f = fill_at(&i, page);
            assert_eq!(
                f.items.get("aside"),
                Some(&vec![
                    "<li><a href=\"../feeds/main/\" rel=\"me\">Note</a></li>".to_owned()
                ]),
                "{page}"
            );
            assert!(f.warnings.is_empty(), "{:?}", f.warnings);
        }
        let js = fill_at(&i, "js");
        assert_eq!(js.items.keys().collect::<Vec<_>>(), Vec::<&String>::new());
        assert!(js.warnings.is_empty(), "{:?}", js.warnings);
    }

    /// The snapshot's manifests may be hand-edited: an item install refuses
    /// (a head-link outside head-links, a link inside it, no rel, no label,
    /// an `href` template that breaks the install rule) is left off
    /// silently, as install already said why.
    #[test]
    fn a5_items_install_refuses_left_off() {
        let m = manifest(
            "t.bad",
            "",
            &[
                contribution("a", "header", "head-link", "rel = \"me\"\nhref = \"x\""),
                contribution("b", "head-links", "link", "href = \"x\"\nlabel = \"B\""),
                contribution("c", "head-links", "head-link", "href = \"x\""),
                contribution("d", "footer", "link", "href = \"x\""),
                contribution("e", "footer", "link", "href = \"x\"\nlabel = \" \""),
                contribution("f", "footer", "link", "href = \"/x\"\nlabel = \"F\""),
                contribution("ok", "footer", "link", "href = \"x\"\nlabel = \"OK\""),
            ]
            .concat(),
        );
        let i = site(&[m], None, &[("p", "t.bad@1", "P", "")]);
        let f = fill_at(&i, "p");
        assert!(f.head_links.is_empty());
        assert_eq!(f.items.keys().collect::<Vec<_>>(), ["footer"]);
        assert_eq!(labels(f.items.get("footer")), ["OK"]);
        assert!(f.warnings.is_empty(), "{:?}", f.warnings);
    }
}

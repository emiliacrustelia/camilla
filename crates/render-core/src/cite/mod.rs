//! Citations and bibliographies (spec §7.3, §7.4; B1, B4–B6; DEC-15,
//! DEC-16, DEC-23).
//!
//! - [`refs`]: the `references` part and `refs` values, checked.
//! - [`engine`]: Hayagriva with the two archived styles, and the HTML walk.
//! - [`Numbering`]: b-numbers in body order (N-CITE). Style-independent:
//!   APA keeps them in the model only.
//! - [`markup`]: the HTML of spec §7.3's markup table: markers, APA groups
//!   (N-CITE-GROUP; the groups themselves come from
//!   [`crate::annotate::segments::cite_groups`]), the citation list, the
//!   bibliography and the pop-up.

pub mod engine;
pub mod refs;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::OnceLock;

use model::{CitationStyle, Diagnostic};
use serde::Serialize;

pub use engine::{Cite, Cluster, E_CITE_ENGINE, Engine, FormatOutput, Piece, locator};
pub use refs::{
    E_REF_MISSING, E_REF_SYNTAX, MAX_REFERENCES, References, Uses, W_REF_UNUSED, is_ref_key,
};

use crate::annotate::{E_BUDGET, PartDoc};
use crate::diag::rc_error;
use crate::markdown::AtomKind;
use crate::render::esc;
use crate::unicode::is_py_space;

/// The engine, loaded on first use and kept for the life of the instance
/// (phase 10 decision C: the styles and every archived locale, once). In
/// `render-core.wasm` a static lives as long as the instance; natively, as
/// long as the process. It holds no state between calls.
pub fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(Engine::load)
}

/// A citation's locator (spec §7.3): the image description with backslash
/// escapes resolved and runs of whitespace collapsed to one space (the
/// checker's `locator`).
pub fn normalized_locator(alt: &str) -> String {
    let mut s = String::with_capacity(alt.len());
    let mut chars = alt.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(&n) = chars.peek()
            && n.is_ascii_punctuation()
        {
            s.push(n);
            chars.next();
            continue;
        }
        s.push(c);
    }
    s.split(is_py_space)
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The most citations (`cite:` atoms) one entry or `content.markdown`
/// call may hold (04 M9; phase 10 security review, the user, 2026-12-16).
/// With 250 references, 500 citations take at most 1.08 s in
/// render-core.wasm on an Apple M2 Max, which fits the 2 s default
/// deadline on a machine twice as slow; 5,000 took 2.25 s
/// (`crates/module-host/tests/cite_budget_wasm.rs`).
pub const MAX_CITATIONS: usize = 500;
/// The most citations in one group (N-CITE-GROUP; 04 M9; the same
/// decision). An APA group is one CSL cluster, which Hayagriva groups in
/// quadratic time: 100 take 0.74 s with 250 references, 1,000 take 2.41 s.
pub const MAX_GROUP_CITATIONS: usize = 100;

/// One citation atom, in body order (N-CITE).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiteAtom {
    /// Its atom index in the part.
    pub atom: usize,
    /// The reference key.
    pub key: String,
    /// The normalized locator; empty for none.
    pub locator: String,
    /// Its b-number's index in [`Numbering::list`] (b-number = index + 1).
    pub b: usize,
}

/// A note's form (N-CITE): a source's first b-number is full.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Form {
    /// The first b-number of its source.
    Full,
    /// A later b-number of a source.
    Short,
}

/// One b-number (N-CITE).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiteNote {
    /// The reference key.
    pub key: String,
    /// The normalized locator; empty for none.
    pub locator: String,
    /// Full or short.
    pub form: Form,
    /// The first citation with this b-number (index into
    /// [`Numbering::atoms`]): the list entry's back link.
    pub first: usize,
}

/// The b-numbers of a part's citations (N-CITE, B5).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Numbering {
    /// The citation atoms, in order.
    pub atoms: Vec<CiteAtom>,
    /// The b-numbers, in order.
    pub list: Vec<CiteNote>,
}

impl Numbering {
    /// Numbers a part's `cite:` atoms whose destination is valid (N-CITE):
    /// b1, b2, … in order; the same key and the same normalized locator
    /// reuse a b-number; a source's first b-number is full, later ones
    /// short.
    pub fn of(part: &PartDoc) -> Self {
        let md = &part.md;
        let clean = part.clean();
        let mut out = Self::default();
        let mut seen: BTreeMap<(String, String), usize> = BTreeMap::new();
        let mut sources: BTreeSet<String> = BTreeSet::new();
        // `images` is in atom order.
        for img in &md.images {
            if md.atoms.get(img.atom).map(|a| a.kind) != Some(AtomKind::Cite) {
                continue;
            }
            let dest = img.raw_dest.as_deref().unwrap_or(&img.dest);
            let Some(key) = dest.strip_prefix("cite:").filter(|k| is_ref_key(k)) else {
                continue;
            };
            let loc = normalized_locator(&md.image_alt(clean, img.atom));
            let n = out.atoms.len();
            let b = match seen.get(&(key.to_owned(), loc.clone())) {
                Some(&b) => b,
                None => {
                    let b = out.list.len();
                    let form = if sources.insert(key.to_owned()) {
                        Form::Full
                    } else {
                        Form::Short
                    };
                    out.list.push(CiteNote {
                        key: key.to_owned(),
                        locator: loc.clone(),
                        form,
                        first: n,
                    });
                    seen.insert((key.to_owned(), loc.clone()), b);
                    b
                }
            };
            out.atoms.push(CiteAtom {
                atom: img.atom,
                key: key.to_owned(),
                locator: loc,
                b,
            });
        }
        out
    }

    /// Whether there is no citation.
    pub fn is_empty(&self) -> bool {
        self.atoms.is_empty()
    }

    /// `E-BUDGET` when there are more than [`MAX_CITATIONS`] citations, or
    /// one of `groups` (first atom to last atom, N-CITE-GROUP) holds more
    /// than [`MAX_GROUP_CITATIONS`] (04 M9). Counted before any is
    /// formatted.
    pub fn over_budget(&self, groups: &BTreeMap<usize, usize>) -> Option<Diagnostic> {
        let n = self.atoms.len();
        if n > MAX_CITATIONS {
            return Some(rc_error(
                E_BUDGET,
                format!("there are {n} citations; an entry may have at most {MAX_CITATIONS}"),
            ));
        }
        // `atoms` is in atom order.
        groups.iter().find_map(|(&first, &last)| {
            let lo = self.atoms.partition_point(|c| c.atom < first);
            let hi = self.atoms.partition_point(|c| c.atom <= last);
            let m = hi.saturating_sub(lo);
            (m > MAX_GROUP_CITATIONS).then(|| {
                rc_error(
                    E_BUDGET,
                    format!(
                        "a citation group has {m} citations; a group may have at most \
                         {MAX_GROUP_CITATIONS}"
                    ),
                )
            })
        })
    }
}

/// The citation markup of one part and its entry (spec §7.3 markup table).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Markup {
    /// The marker of each citation atom outside an APA group, by atom.
    pub markers: BTreeMap<usize, String>,
    /// Each APA group's `span.cite-group`, by its first atom.
    pub groups: BTreeMap<usize, String>,
    /// The citation list (Chicago, with citations), as lines.
    pub list: Vec<String>,
    /// The bibliography (with references), as lines.
    pub bibliography: Vec<String>,
    /// Whether the entry has citations, so the pop-up goes last.
    pub popup: bool,
}

/// The shared pop-up element (spec §7.3).
pub const POPUP: &str =
    "<div class=\"cite-pop\" id=\"cite-pop\" role=\"tooltip\" aria-hidden=\"true\" hidden></div>";

/// An APA marker or group member (spec §7.3): a link to the bibliography
/// entry, described by its text (`reftext-KEY`, DEC-23). Keys are RefKeys,
/// which need no escaping; they are escaped anyway, as everything written
/// into an attribute is (phase 12 decision K, defence in depth).
fn apa_link(key: &str, n: usize, inner: &str) -> String {
    let key = esc(key);
    format!(
        "<a class=\"cite\" href=\"#ref-{key}\" id=\"cite-ref-{n}\" data-cite-ref=\"{key}\" \
         aria-describedby=\"reftext-{key}\">{inner}</a>"
    )
}

/// A Chicago marker (spec §7.3): `[bN]`, a link to its list entry.
fn chicago_marker(b: usize, n: usize) -> String {
    format!(
        "<a class=\"cite\" href=\"#cite-b{b}\" id=\"cite-ref-{n}\" data-cite=\"b{b}\" \
         aria-describedby=\"cite-b{b}-text\">[b{b}]</a>"
    )
}

/// The markup of `numbering`'s citations and of `refs`' bibliography in
/// `style` (spec §7.3, §7.4). `groups` are the part's adjacent-citation
/// groups, first atom to last atom (N-CITE-GROUP); APA renders each as one
/// parenthetical through one CSL cluster, split per member (DEC-15), and
/// Chicago gives each member its own marker. `cite-ref-N` counts the
/// citations in order, from 1.
pub fn markup(
    style: CitationStyle,
    refs: &References,
    numbering: &Numbering,
    groups: &BTreeMap<usize, usize>,
) -> Result<Markup, Vec<Diagnostic>> {
    let mut out = Markup {
        popup: !numbering.is_empty(),
        ..Markup::default()
    };
    if numbering.is_empty() && refs.is_empty() {
        return Ok(out);
    }
    let engine = engine();
    match style {
        CitationStyle::Apa => {
            // Clusters: a group, or one citation; members as indices into
            // `numbering.atoms`.
            let mut clusters: Vec<Vec<usize>> = Vec::new();
            let mut k = 0;
            while let Some(c) = numbering.atoms.get(k) {
                match groups.get(&c.atom) {
                    Some(&last) => {
                        let members: Vec<usize> = (k..numbering.atoms.len())
                            .take_while(|&j| numbering.atoms.get(j).is_some_and(|x| x.atom <= last))
                            .collect();
                        k += members.len().max(1);
                        clusters.push(members);
                    }
                    None => {
                        clusters.push(vec![k]);
                        k += 1;
                    }
                }
            }
            let requests: Vec<Vec<Cite<'_>>> = clusters
                .iter()
                .map(|m| {
                    m.iter()
                        .filter_map(|&j| numbering.atoms.get(j))
                        .map(|c| Cite {
                            key: &c.key,
                            locator: &c.locator,
                        })
                        .collect()
                })
                .collect();
            let f = engine.format(style, refs, &requests)?;
            for (members, cluster) in clusters.iter().zip(&f.clusters) {
                let Some((j0, first)) = members
                    .first()
                    .and_then(|&j| numbering.atoms.get(j).map(|c| (j, c)))
                else {
                    continue;
                };
                if members.len() == 1 {
                    let html = apa_link(&first.key, j0 + 1, &cluster.html);
                    out.markers.insert(first.atom, html);
                    continue;
                }
                let mut keys = Vec::new();
                let mut inner = String::new();
                for p in &cluster.pieces {
                    match p {
                        Piece::Glue(g) => inner.push_str(g),
                        Piece::Member(i, html) => {
                            let Some((j, c)) = members
                                .get(*i)
                                .and_then(|&j| numbering.atoms.get(j).map(|c| (j, c)))
                            else {
                                continue;
                            };
                            keys.push(c.key.as_str());
                            inner.push_str(&apa_link(&c.key, j + 1, html));
                        }
                    }
                }
                let html = format!(
                    "<span class=\"cite-group\" data-cite-refs=\"{}\">{inner}</span>",
                    esc(&keys.join(" "))
                );
                out.groups.insert(first.atom, html);
            }
            bibliography(&mut out.bibliography, "References", &f.bibliography);
        }
        CitationStyle::Chicago => {
            let requests: Vec<Vec<Cite<'_>>> = numbering
                .list
                .iter()
                .map(|n| {
                    vec![Cite {
                        key: &n.key,
                        locator: &n.locator,
                    }]
                })
                .collect();
            let f = engine.format(style, refs, &requests)?;
            for (n, c) in numbering.atoms.iter().enumerate() {
                out.markers.insert(c.atom, chicago_marker(c.b + 1, n + 1));
            }
            if !numbering.list.is_empty() {
                out.list.push(
                    "  <section class=\"cite-list\" aria-labelledby=\"cite-list-h\">".to_owned(),
                );
                out.list
                    .push("    <h2 id=\"cite-list-h\">Citations</h2>".to_owned());
                out.list.push("    <ol>".to_owned());
                for (k, (note, cluster)) in numbering.list.iter().zip(&f.clusters).enumerate() {
                    let b = k + 1;
                    let mut line = String::new();
                    let _ = write!(
                        line,
                        "      <li id=\"cite-b{b}\" data-cite=\"b{b}\"><span class=\"cite-label\">\
                         b{b}.</span> <span class=\"cite-text\" id=\"cite-b{b}-text\">{}</span> \
                         <a class=\"cite-back\" href=\"#cite-ref-{}\" aria-label=\"Back to \
                         citation b{b} in the text\">\u{21a9}</a></li>",
                        cluster.html,
                        note.first + 1
                    );
                    out.list.push(line);
                }
                out.list.push("    </ol>".to_owned());
                out.list.push("  </section>".to_owned());
            }
            bibliography(&mut out.bibliography, "Bibliography", &f.bibliography);
        }
    }
    Ok(out)
}

/// The citations of a fragment (spec §7.1, TR5): the body's citation atoms
/// in `range`, each as `<cite>` holding the style's short in-text form, and
/// each APA group of `groups` (first atom to last, already clipped to the
/// fragment) as one `<cite>`. No b-number, link or pop-up: the b-sequence
/// belongs to the source page (phase 11 decision E).
///
/// - APA: the parenthetical in-text form, `(Smith, 2020, p. 45)`; a group
///   `(Doe, 2021; Rivera, 2025)`.
/// - Chicago: the short note form in parentheses, without its final
///   period. Each source is cited once first, unseen, so that every
///   citation of the fragment is a subsequent one and Hayagriva gives it
///   CMOS's short form.
pub fn fragment_markup(
    style: CitationStyle,
    refs: &References,
    numbering: &Numbering,
    range: std::ops::Range<usize>,
    groups: &BTreeMap<usize, usize>,
) -> Result<Markup, Vec<Diagnostic>> {
    let lo = numbering.atoms.partition_point(|c| c.atom < range.start);
    let hi = numbering.atoms.partition_point(|c| c.atom < range.end);
    let atoms = numbering.atoms.get(lo..hi).unwrap_or_default();
    let mut out = Markup::default();
    if atoms.is_empty() {
        return Ok(out);
    }
    fn cite(c: &CiteAtom) -> Cite<'_> {
        Cite {
            key: &c.key,
            locator: &c.locator,
        }
    }
    let engine = engine();
    match style {
        CitationStyle::Apa => {
            // Each citation alone, then each group.
            let members: Vec<(usize, Vec<&CiteAtom>)> = groups
                .iter()
                .map(|(&first, &last)| {
                    let m = atoms
                        .iter()
                        .filter(|c| c.atom >= first && c.atom <= last)
                        .collect();
                    (first, m)
                })
                .filter(|(_, m): &(usize, Vec<&CiteAtom>)| !m.is_empty())
                .collect();
            let mut requests: Vec<Vec<Cite<'_>>> = atoms.iter().map(|c| vec![cite(c)]).collect();
            requests.extend(
                members
                    .iter()
                    .map(|(_, m)| m.iter().map(|c| cite(c)).collect()),
            );
            let f = engine.format(style, refs, &requests)?;
            for (c, cluster) in atoms.iter().zip(&f.clusters) {
                out.markers
                    .insert(c.atom, format!("<cite>{}</cite>", cluster.html));
            }
            for ((first, _), cluster) in members.iter().zip(f.clusters.iter().skip(atoms.len())) {
                out.groups
                    .insert(*first, format!("<cite>{}</cite>", cluster.html));
            }
        }
        CitationStyle::Chicago => {
            let keys: BTreeSet<&str> = atoms.iter().map(|c| c.key.as_str()).collect();
            let mut requests: Vec<Vec<Cite<'_>>> = keys
                .iter()
                .map(|key| vec![Cite { key, locator: "" }])
                .collect();
            requests.extend(atoms.iter().map(|c| vec![cite(c)]));
            let f = engine.format(style, refs, &requests)?;
            for (c, cluster) in atoms.iter().zip(f.clusters.iter().skip(keys.len())) {
                let text = cluster.html.trim_end();
                let text = text.strip_suffix('.').unwrap_or(text);
                out.markers.insert(c.atom, format!("<cite>({text})</cite>"));
            }
        }
    }
    Ok(out)
}

/// The bibliography section (spec §7.3): every item, in the style's order;
/// nothing without items.
fn bibliography(out: &mut Vec<String>, heading: &str, items: &[(String, String)]) {
    if items.is_empty() {
        return;
    }
    out.push("  <section class=\"bibliography\" aria-labelledby=\"bib-h\">".to_owned());
    out.push(format!("    <h2 id=\"bib-h\">{}</h2>", esc(heading)));
    out.push("    <ul>".to_owned());
    for (key, html) in items {
        let key = esc(key);
        out.push(format!(
            "      <li id=\"ref-{key}\"><span id=\"reftext-{key}\">{html}</span></li>"
        ));
    }
    out.push("    </ul>".to_owned());
    out.push("  </section>".to_owned());
}

/// The bibliography alone, for `content.bibliography` (01 §4.1; plan D1):
/// every item of `refs` in `style`; `""` without items.
pub fn bibliography_html(
    style: CitationStyle,
    refs: &References,
) -> Result<String, Vec<Diagnostic>> {
    if refs.is_empty() {
        return Ok(String::new());
    }
    let f = engine().format(style, refs, &[])?;
    let heading = match style {
        CitationStyle::Apa => "References",
        CitationStyle::Chicago => "Bibliography",
    };
    let mut lines = Vec::new();
    bibliography(&mut lines, heading, &f.bibliography);
    Ok(lines.join("\n"))
}

/// Formats references and citations in a style, for render-core's CSL
/// golden tests (spec §5.8, §7.3): `references` is a `references` part
/// (TOML); each cluster is a list of `(key, locator)` pairs, sent as one
/// CSL citation (in Chicago, cluster k is note k + 1). Returns each
/// cluster's HTML, split per member, and the bibliography in the style's
/// order, as the entry markup uses them.
pub fn format_toml(
    style: CitationStyle,
    references: &str,
    clusters: &[Vec<(&str, &str)>],
) -> Result<FormatOutput, Vec<Diagnostic>> {
    let (refs, mut diags) = References::from_toml(references);
    diags.extend(refs.over_budget());
    if !diags.is_empty() {
        return Err(diags);
    }
    let requests: Vec<Vec<Cite<'_>>> = clusters
        .iter()
        .map(|c| {
            c.iter()
                .map(|&(key, locator)| Cite { key, locator })
                .collect()
        })
        .collect();
    engine().format(style, &refs, &requests)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotate::{Doc, analyse};
    use crate::envelope::PartName;

    /// Phase 12 decision K: a key is escaped where it reaches `id`, `href`
    /// and `data-*`, though RefKeys hold nothing to escape.
    #[test]
    fn k_reference_keys_escaped_in_attributes() {
        let key = "a\"><b x=\"&";
        let link = apa_link(key, 1, "x");
        let mut bib = Vec::new();
        bibliography(&mut bib, "R", &[(key.to_owned(), "t".to_owned())]);
        for html in std::iter::once(&link).chain(&bib) {
            assert!(!html.contains("\"><b"), "{html}");
        }
        assert!(
            link.contains("href=\"#ref-a&quot;&gt;&lt;b x=&quot;&amp;\""),
            "{link}"
        );
        assert!(
            bib.iter().any(|l| l.contains("id=\"ref-a&quot;&gt;&lt;b")),
            "{bib:?}"
        );
    }

    const REFS: &str = "[smith2020]\ntype = \"book\"\ntitle = \"Margins and Meaning\"\n\
                        author = [{family = \"Smith\", given = \"Jane\"}]\n\
                        issued = {date-parts = [[2020]]}\n\n\
                        [doe2021]\ntype = \"article-journal\"\ntitle = \"Notes on Notes\"\n\
                        author = [{family = \"Doe\", given = \"John\"}]\n\
                        issued = {date-parts = [[2021]]}\n\n\
                        [essay2025]\ntype = \"webpage\"\ntitle = \"Thinking in the Margin\"\n\
                        author = [{family = \"Rivera\", given = \"Ana\"}]\n\
                        issued = {date-parts = [[2025]]}\n";

    fn doc(body: &str, notes: &str) -> Doc {
        let notes = if notes.is_empty() {
            String::new()
        } else {
            format!("::: notes\n{notes}:::\n")
        };
        let src = format!(
            "+++\nformat = \"blog-entry/1\"\n+++\n::: title\nT\n:::\n::: body\n{body}:::\n\
             {notes}::: references\n{REFS}:::\n"
        );
        let doc = analyse(&src);
        assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
        doc
    }

    fn bs(doc: &Doc) -> Vec<usize> {
        doc.cites.atoms.iter().map(|c| c.b + 1).collect()
    }

    fn groups(doc: &Doc) -> Vec<Vec<String>> {
        let Some(body) = doc.part(PartName::Body) else {
            return Vec::new();
        };
        body.cite_groups
            .iter()
            .map(|(&first, &last)| {
                doc.cites
                    .atoms
                    .iter()
                    .filter(|c| (first..=last).contains(&c.atom))
                    .map(|c| c.key.clone())
                    .collect()
            })
            .collect()
    }

    /// Spec §7.3, the checker's `locator`: escapes resolved, whitespace
    /// collapsed (v33).
    #[test]
    fn n_cite_locator_normalized() {
        assert_eq!(normalized_locator("p.  45 "), "p. 45");
        assert_eq!(normalized_locator(" p.\n45\t"), "p. 45");
        assert_eq!(normalized_locator("\\[p. 4\\]"), "[p. 4]");
        assert_eq!(normalized_locator("\\\\x \\a"), "\\x \\a");
        assert_eq!(normalized_locator(""), "");
    }

    /// N-CITE, B5 (v32): b-numbers in body order, separate from annotation
    /// numbers; the same key and locator reuse one.
    #[test]
    fn b5_same_key_and_locator_reuses_b_number() {
        let d = doc(
            "Smith []{ann-start=a}this ![p. 45](cite:smith2020)[]{ann-end=a}. Doe \
             ![](cite:doe2021).\n\nAgain ![p.  45](cite:smith2020), later \
             ![p. 50](cite:smith2020).\n",
            "[^a]: A.\n",
        );
        assert_eq!(bs(&d), [1, 2, 1, 3]);
        let list: Vec<(&str, &str, Form, usize)> = d
            .cites
            .list
            .iter()
            .map(|n| (n.key.as_str(), n.locator.as_str(), n.form, n.first))
            .collect();
        assert_eq!(
            list,
            [
                ("smith2020", "p. 45", Form::Full, 0),
                ("doe2021", "", Form::Full, 1),
                ("smith2020", "p. 50", Form::Short, 3),
            ]
        );
        assert_eq!(d.numbers.get("a"), Some(&1));
    }

    /// N-CITE, B5: a new locator is a new b-number, a short note.
    #[test]
    fn b5_new_locator_new_b_number_short_note() {
        let d = doc(
            "A ![p. 1](cite:smith2020) ![p. 2](cite:smith2020) ![](cite:smith2020).\n",
            "",
        );
        assert_eq!(bs(&d), [1, 2, 3]);
        let forms: Vec<Form> = d.cites.list.iter().map(|n| n.form).collect();
        assert_eq!(forms, [Form::Full, Form::Short, Form::Short]);
    }

    /// N-CITE-GROUP, DEC-15 (v40–v43): only whitespace between, one block,
    /// one element path, one cover set, no range anchor boundary.
    #[test]
    fn n_cite_group_boundaries() {
        let g = |body: &str, notes: &str| groups(&doc(body, notes));
        assert_eq!(
            g(
                "M ![](cite:smith2020) ![p. 4](cite:doe2021) and ![](cite:essay2025).\n",
                ""
            ),
            [["smith2020", "doe2021"]]
        );
        // A soft break is whitespace (v43).
        assert_eq!(
            g(
                "See []{ann-start=a}![](cite:smith2020)\n![](cite:doe2021) \
                 ![](cite:essay2025)[]{ann-end=a}.\n",
                "[^a]: A.\n"
            ),
            [["smith2020", "doe2021", "essay2025"]]
        );
        // A comma, an annotation boundary, a block, emphasis (v42).
        for (body, notes) in [
            ("C ![](cite:smith2020), ![](cite:doe2021).\n", ""),
            (
                "N []{ann-start=a}![](cite:smith2020)[]{ann-end=a} ![](cite:doe2021).\n",
                "[^a]: A.\n",
            ),
            ("E ![](cite:smith2020)\n\n![](cite:doe2021) s.\n", ""),
            ("*![](cite:smith2020)* ![](cite:doe2021).\n", ""),
        ] {
            assert!(g(body, notes).is_empty(), "{body}");
        }
    }

    /// N-CITE-GROUP: a range anchor that starts or ends between two
    /// citations parts them, so a fragment never splits a group.
    #[test]
    fn n_cite_group_stops_at_anchor_boundary() {
        for body in [
            "A ![](cite:smith2020) []{anchor-start=x}![](cite:doe2021)[]{anchor-end=x}.\n",
            "A []{anchor-start=x}![](cite:smith2020)[]{anchor-end=x} ![](cite:doe2021).\n",
        ] {
            assert!(groups(&doc(body, "")).is_empty(), "{body}");
        }
        assert_eq!(
            groups(&doc(
                "A []{anchor-start=x}![](cite:smith2020) ![](cite:doe2021)[]{anchor-end=x}.\n",
                ""
            )),
            [["smith2020", "doe2021"]]
        );
    }

    /// Spec §7.3 markup table, B5: a Chicago marker links to its list entry,
    /// which links back to the first citation with that b-number.
    #[test]
    fn b5_chicago_markers_and_list() {
        let d = doc(
            "A ![p. 45](cite:smith2020) ![](cite:doe2021). B ![p. 45](cite:smith2020).\n",
            "",
        );
        let groups = d
            .part(PartName::Body)
            .map(|p| p.cite_groups.clone())
            .unwrap();
        let m = markup(CitationStyle::Chicago, &d.refs, &d.cites, &groups).unwrap();
        let markers: Vec<&String> = m.markers.values().collect();
        assert_eq!(
            markers[2],
            "<a class=\"cite\" href=\"#cite-b1\" id=\"cite-ref-3\" data-cite=\"b1\" \
             aria-describedby=\"cite-b1-text\">[b1]</a>"
        );
        assert!(m.groups.is_empty());
        assert_eq!(
            m.list[3],
            "      <li id=\"cite-b1\" data-cite=\"b1\"><span class=\"cite-label\">b1.</span> \
             <span class=\"cite-text\" id=\"cite-b1-text\">Jane Smith, <i>Margins and \
             Meaning</i> (2020), 45.</span> <a class=\"cite-back\" href=\"#cite-ref-1\" \
             aria-label=\"Back to citation b1 in the text\">\u{21a9}</a></li>"
        );
        assert_eq!(m.list.len(), 3 + 2 + 2);
        assert_eq!(m.bibliography[1], "    <h2 id=\"bib-h\">Bibliography</h2>");
        assert_eq!(m.bibliography.len(), 3 + 3 + 2);
        assert!(m.popup);
    }

    /// Spec §7.3, B6, DEC-15 (v40): an APA group is one parenthetical, its
    /// members in rendered order, each keeping its own `cite-ref-N`.
    #[test]
    fn b6_apa_group_markup() {
        let d = doc(
            "M ![](cite:smith2020) ![p. 4](cite:doe2021) and ![](cite:essay2025).\n",
            "",
        );
        let groups = d
            .part(PartName::Body)
            .map(|p| p.cite_groups.clone())
            .unwrap();
        let m = markup(CitationStyle::Apa, &d.refs, &d.cites, &groups).unwrap();
        let first = d.cites.atoms[0].atom;
        assert_eq!(
            m.groups.get(&first).map(String::as_str),
            Some(
                "<span class=\"cite-group\" data-cite-refs=\"doe2021 smith2020\">(<a class=\"cite\" \
                 href=\"#ref-doe2021\" id=\"cite-ref-2\" data-cite-ref=\"doe2021\" \
                 aria-describedby=\"reftext-doe2021\">Doe, 2021, p. 4</a>; <a class=\"cite\" \
                 href=\"#ref-smith2020\" id=\"cite-ref-1\" data-cite-ref=\"smith2020\" \
                 aria-describedby=\"reftext-smith2020\">Smith, 2020</a>)</span>"
            )
        );
        assert_eq!(
            m.markers.get(&d.cites.atoms[2].atom).map(String::as_str),
            Some(
                "<a class=\"cite\" href=\"#ref-essay2025\" id=\"cite-ref-3\" \
                 data-cite-ref=\"essay2025\" aria-describedby=\"reftext-essay2025\">(Rivera, \
                 2025)</a>"
            )
        );
        assert!(m.list.is_empty());
        assert_eq!(m.bibliography[1], "    <h2 id=\"bib-h\">References</h2>");
    }

    /// Spec §7.4: without citations the bibliography still lists every item,
    /// and there is no pop-up.
    #[test]
    fn b4_bibliography_without_citations() {
        let d = doc("No citations.\n", "");
        let m = markup(CitationStyle::Apa, &d.refs, &d.cites, &BTreeMap::new()).unwrap();
        assert!(!m.popup && m.markers.is_empty() && m.list.is_empty());
        let ids: Vec<&String> = m
            .bibliography
            .iter()
            .filter(|l| l.starts_with("      <li"))
            .collect();
        assert_eq!(ids.len(), 3);
        assert!(ids[0].starts_with("      <li id=\"ref-doe2021\"><span id=\"reftext-doe2021\">"));
    }
}

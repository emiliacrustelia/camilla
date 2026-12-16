//! The CSL engine (B4; DEC-16; 01 §3.1 Citations row; phase 10 decision C,
//! plan D2, D3): Hayagriva with the archived APA 7 and CMOS 18
//! notes-bibliography styles and the archived locales, loaded once per
//! render-core instance, and render-core's own walk of Hayagriva's element
//! tree to HTML.
//!
//! - APA gets `cite-group-delimiter = ", "` (DEC-16), so collapsed years
//!   read "Smith, 2020, 2021".
//! - Plain-text locators map to CSL locators by their label (DEC-16, plan
//!   D3); unlabelled text is a page.
//! - The HTML walk (plan D2): italic is `<i>`, bold `<b>`, superscript and
//!   subscript `<sup>`/`<sub>`; any other formatting keeps only its text;
//!   links (URLs, DOIs) stay text; no inline `style` (G6). Text is escaped
//!   here.
//! - A cluster's members are split through `ElemMeta::Entry(i)` (spike S14):
//!   the text between them (parentheses, delimiters) is glue.
//!
//! No clock, randomness or I/O; Hayagriva's own hash maps serve lookups only
//! (S14), and `cargo xtask conformance` compares the output with wasmtime.

use std::collections::BTreeSet;
use std::fmt;

use hayagriva::archive::{ArchivedStyle, locales};
use hayagriva::citationberg::json::Item;
use hayagriva::citationberg::taxonomy::Locator;
use hayagriva::citationberg::{
    FontStyle, FontWeight, IndependentStyle, Locale, Style, VerticalAlign,
};
use hayagriva::{
    BibliographyDriver, BibliographyRequest, CitationItem, CitationRequest, ElemChild, ElemMeta,
    Formatted, LocatorPayload, SpecificLocator,
};
use model::{CitationStyle, Diagnostic};

use super::refs::{E_REF_MISSING, References};
use crate::diag::rc_error;

/// An archived style could not be loaded (an internal error: the archive
/// is built in, and a test loads both styles).
pub const E_CITE_ENGINE: &str = "E-CITE-ENGINE";

/// The loaded styles and locales (decision C: every archived locale, once
/// per instance).
pub struct Engine {
    apa: Option<IndependentStyle>,
    /// APA with grouping off, for [`Engine::format`]'s fallback.
    apa_ungrouped: Option<IndependentStyle>,
    chicago: Option<IndependentStyle>,
    locales: Vec<Locale>,
}

impl fmt::Debug for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Engine")
            .field("apa", &self.apa.is_some())
            .field("apa_ungrouped", &self.apa_ungrouped.is_some())
            .field("chicago", &self.chicago.is_some())
            .field("locales", &self.locales.len())
            .finish()
    }
}

/// An archived style, if it is an independent one (both of ours are).
fn independent(s: ArchivedStyle) -> Option<IndependentStyle> {
    match s.get() {
        Style::Independent(s) => Some(s),
        Style::Dependent(_) => None,
    }
}

/// One citation of a cluster: a key and its locator as written (already
/// normalized, spec §7.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cite<'a> {
    /// The reference key.
    pub key: &'a str,
    /// The locator; empty for none.
    pub locator: &'a str,
}

/// A piece of a rendered cluster, in rendered order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// Text outside any member (parentheses, delimiters), as HTML.
    Glue(String),
    /// Member `i` of the cluster (its index in the request), as HTML.
    Member(usize, String),
}

/// One rendered cluster.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cluster {
    /// The whole cluster as HTML.
    pub html: String,
    /// The same, split into glue and members.
    pub pieces: Vec<Piece>,
}

impl Cluster {
    /// Whether a member has no text, so its link would have none.
    fn has_empty_member(&self) -> bool {
        self.pieces
            .iter()
            .any(|p| matches!(p, Piece::Member(_, h) if h.trim().is_empty()))
    }
}

/// The output of one [`Engine::format`] call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormatOutput {
    /// One per requested cluster, in request order.
    pub clusters: Vec<Cluster>,
    /// Every reference, in the style's bibliography order: key and HTML.
    pub bibliography: Vec<(String, String)>,
}

/// A locator's label and its CSL locator (DEC-16, plan D3), longest first.
const LABELS: [(&str, Locator); 10] = [
    ("chap.", Locator::Chapter),
    ("para.", Locator::Paragraph),
    ("sec.", Locator::Section),
    ("fig.", Locator::Figure),
    ("vol.", Locator::Volume),
    ("pp.", Locator::Page),
    ("ll.", Locator::Line),
    ("p.", Locator::Page),
    ("l.", Locator::Line),
    ("\u{a7}", Locator::Section),
];

/// A plain-text locator as a CSL locator (DEC-16, plan D3): `p.`/`pp.`
/// page, `chap.` chapter, `sec.`/`§` section, `para.` paragraph, `fig.`
/// figure, `vol.` volume, `l.`/`ll.` line, each with or without a space
/// after it; anything else is a page.
pub fn locator(text: &str) -> Option<SpecificLocator<'_>> {
    if text.is_empty() {
        return None;
    }
    for (label, loc) in LABELS {
        if let Some(rest) = text.strip_prefix(label) {
            let rest = rest.trim_start();
            if !rest.is_empty() {
                return Some(SpecificLocator(loc, LocatorPayload::Str(rest)));
            }
        }
    }
    Some(SpecificLocator(Locator::Page, LocatorPayload::Str(text)))
}

impl Engine {
    /// Loads the two styles and the locales (about 50 ms natively, S14).
    pub fn load() -> Self {
        let mut apa = independent(ArchivedStyle::AmericanPsychologicalAssociation);
        if let Some(s) = apa.as_mut() {
            // DEC-16: CSL's default group delimiter, which Hayagriva doesn't
            // apply when the style sets none.
            s.citation.cite_group_delimiter = Some(", ".to_owned());
        }
        // Hayagriva groups cites only when the style sets a group delimiter
        // or `collapse` (`BibliographyDriver::finish`, step 3).
        // The fallback run needs only the clusters: grouping never changes
        // the bibliography, so the copy has none, which keeps the rerun's
        // cost down (04 M9, phase 10 security review).
        let apa_ungrouped = apa.clone().map(|mut s| {
            s.citation.cite_group_delimiter = None;
            s.citation.collapse = None;
            s.citation.after_collapse_delimiter = None;
            s.bibliography = None;
            s
        });
        Self {
            apa,
            apa_ungrouped,
            chicago: independent(ArchivedStyle::ChicagoNotes),
            locales: locales(),
        }
    }

    /// The loaded style for a site's `citation-style` (B4).
    pub fn style(&self, style: CitationStyle) -> Option<&IndependentStyle> {
        match style {
            CitationStyle::Apa => self.apa.as_ref(),
            CitationStyle::Chicago => self.chicago.as_ref(),
        }
    }

    /// Formats `clusters` and the bibliography of every item in `refs`.
    ///
    /// - Each cluster is one CSL citation; in a note style (Chicago),
    ///   cluster k is note k + 1, so it should be the citation of b-number
    ///   k + 1 (N-CITE).
    /// - Items no cluster cites still reach the bibliography (spec §7.4):
    ///   they are cited, hidden, after the clusters.
    ///
    /// A key that isn't a valid item of `refs` is E-REF-MISSING.
    ///
    /// Hayagriva 0.10.1 gives a grouped APA member no text when it can't
    /// tell an author's works apart ("(Smith, n.d., , 2020)"), which would
    /// leave a citation link with no text. Such a citation is taken from a
    /// second run with grouping off: "(Smith, n.d.; Smith, n.d.; Smith,
    /// 2020)" (phase 10 decision, the user, 2026-12-15). The second run
    /// happens only then.
    pub fn format(
        &self,
        style: CitationStyle,
        refs: &References,
        clusters: &[Vec<Cite<'_>>],
    ) -> Result<FormatOutput, Vec<Diagnostic>> {
        let no_style = || {
            vec![rc_error(
                E_CITE_ENGINE,
                "the citation style could not be loaded from the archive",
            )]
        };
        let csl = self.style(style).ok_or_else(no_style)?;
        let notes = style == CitationStyle::Chicago;
        let mut out = self.run(csl, notes, refs, clusters)?;
        if !notes && out.clusters.iter().any(Cluster::has_empty_member) {
            let plain = self.apa_ungrouped.as_ref().ok_or_else(no_style)?;
            let again = self.run(plain, false, refs, clusters)?;
            for (c, a) in out.clusters.iter_mut().zip(again.clusters) {
                if c.has_empty_member() {
                    *c = a;
                }
            }
        }
        Ok(out)
    }

    /// One Hayagriva run: the clusters, then the bibliography.
    fn run(
        &self,
        csl: &IndependentStyle,
        notes: bool,
        refs: &References,
        clusters: &[Vec<Cite<'_>>],
    ) -> Result<FormatOutput, Vec<Diagnostic>> {
        let mut driver: BibliographyDriver<'_, Item> = BibliographyDriver::new();
        for (k, cluster) in clusters.iter().enumerate() {
            let mut items = Vec::with_capacity(cluster.len());
            for c in cluster {
                let entry = refs.get(c.key).ok_or_else(|| {
                    vec![rc_error(
                        E_REF_MISSING,
                        format!("no valid reference '{}' to format", c.key),
                    )]
                })?;
                items.push(CitationItem::with_locator(entry, locator(c.locator)));
            }
            driver.citation(CitationRequest::new(
                items,
                csl,
                None,
                &self.locales,
                notes.then_some(k + 1),
            ));
        }
        // Only the items no cluster cites: Hayagriva groups one citation's
        // items by author in quadratic time.
        let cited: BTreeSet<&str> = clusters.iter().flatten().map(|c| c.key).collect();
        let hidden: Vec<CitationItem<'_, Item>> = refs
            .items()
            .filter(|(k, _)| !cited.contains(k))
            .map(|(_, e)| CitationItem::new(e, None, None, true, None))
            .collect();
        if !hidden.is_empty() {
            driver.citation(CitationRequest::new(hidden, csl, None, &self.locales, None));
        }
        let rendered = driver.finish(BibliographyRequest::new(csl, None, &self.locales));
        let mut out = FormatOutput::default();
        // DEC-16's delimiter, and the style's own between members.
        let group = csl.citation.cite_group_delimiter.as_deref();
        let layout = csl.citation.layout.delimiter.as_deref();
        for c in rendered.citations.iter().take(clusters.len()) {
            let mut raw = Vec::new();
            split(&c.citation.0, &mut raw);
            let pieces = repair_delimiters(raw, group, layout);
            let html = pieces
                .iter()
                .map(|p| match p {
                    Piece::Glue(g) | Piece::Member(_, g) => g.as_str(),
                })
                .collect();
            out.clusters.push(Cluster { html, pieces });
        }
        if let Some(b) = rendered.bibliography {
            for item in b.items {
                let mut s = String::new();
                if let Some(first) = &item.first_field {
                    s.push_str(&html(std::slice::from_ref(first)));
                    s.push(' ');
                }
                s.push_str(&html(&item.content.0));
                out.bibliography.push((item.key, s));
            }
        }
        Ok(out)
    }
}

/// A piece of a cluster as Hayagriva renders it: a member also says
/// whether it shows its names (a collapsed member doesn't).
enum Raw {
    Glue(String),
    Member(usize, String, bool),
}

/// Splits a cluster into glue and members (`ElemMeta::Entry(i)`).
fn split(children: &[ElemChild], pieces: &mut Vec<Raw>) {
    for ch in children {
        match ch {
            ElemChild::Elem(e) => match e.meta {
                Some(ElemMeta::Entry(i)) => pieces.push(Raw::Member(
                    i,
                    html(&e.children.0),
                    e.children.find_names().is_some(),
                )),
                _ => split(&e.children.0, pieces),
            },
            other => {
                let glue = html(std::slice::from_ref(other));
                match pieces.last_mut() {
                    Some(Raw::Glue(g)) => g.push_str(&glue),
                    _ => pieces.push(Raw::Glue(glue)),
                }
            }
        }
    }
}

/// Hayagriva 0.10.1 puts a set `cite-group-delimiter` before every member
/// that starts a new author group of one, not only between the members of
/// one group (`BibliographyDriver::finish`, step 3), so DEC-16's ", " gave
/// "(Doe, 2021, p. 4, Smith, 2020)". A member that starts a group shows
/// its names, and a collapsed member doesn't; so before a member that shows
/// names, the group delimiter becomes the layout delimiter again: "(Doe,
/// 2021, p. 4; Smith, 2020)" (v40), and "(Smith, 2020, 2021)" keeps ", "
/// (spec §7.3, DEC-16).
fn repair_delimiters(raw: Vec<Raw>, group: Option<&str>, layout: Option<&str>) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::with_capacity(raw.len());
    let mut seen_member = false;
    for r in raw {
        match r {
            Raw::Glue(g) => out.push(Piece::Glue(g)),
            Raw::Member(i, html, names) => {
                if seen_member
                    && names
                    && let (Some(group), Some(layout)) = (group, layout)
                    && let Some(Piece::Glue(g)) = out.last_mut()
                    && g.ends_with(group)
                {
                    g.truncate(g.len() - group.len());
                    g.push_str(layout);
                }
                seen_member = true;
                out.push(Piece::Member(i, html));
            }
        }
    }
    out
}

/// The tags a formatting maps to (plan D2), outermost first.
fn tags(f: &hayagriva::Formatting) -> Vec<&'static str> {
    let mut t = Vec::new();
    if f.font_style == FontStyle::Italic {
        t.push("i");
    }
    if f.font_weight == FontWeight::Bold {
        t.push("b");
    }
    match f.vertical_align {
        VerticalAlign::Sup => t.push("sup"),
        VerticalAlign::Sub => t.push("sub"),
        _ => {}
    }
    t
}

/// Writes runs of text, opening and closing tags only where the formatting
/// changes.
struct Writer {
    out: String,
    open: Vec<&'static str>,
}

impl Writer {
    fn text(&mut self, f: &Formatted) {
        if f.text.is_empty() {
            return;
        }
        let want = tags(&f.formatting);
        if want != self.open {
            self.close();
            for t in &want {
                self.out.push('<');
                self.out.push_str(t);
                self.out.push('>');
            }
            self.open = want;
        }
        crate::render::esc_into(&mut self.out, &f.text);
    }

    fn plain(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        self.close();
        crate::render::esc_into(&mut self.out, s);
    }

    fn close(&mut self) {
        while let Some(t) = self.open.pop() {
            self.out.push_str("</");
            self.out.push_str(t);
            self.out.push('>');
        }
    }

    fn children(&mut self, children: &[ElemChild]) {
        for ch in children {
            match ch {
                ElemChild::Text(t) => self.text(t),
                ElemChild::Elem(e) => self.children(&e.children.0),
                // Typst markup: render-core passes no Typst content, so this
                // is text.
                ElemChild::Markup(m) => self.plain(m),
                // URLs and DOIs stay text (plan D2).
                ElemChild::Link { text, .. } => self.text(text),
                ElemChild::Transparent { .. } => {}
            }
        }
    }
}

/// Element children as HTML (plan D2).
fn html(children: &[ElemChild]) -> String {
    let mut w = Writer {
        out: String::new(),
        open: Vec::new(),
    };
    w.children(children);
    w.close();
    w.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cite::engine;

    /// Phase 10 decision (the user, 2026-12-15): Hayagriva 0.10.1 gives a
    /// grouped APA member no text when it can't tell an author's undated
    /// works apart ("(Smith, n.d., , 2020)"). Such a citation is written
    /// ungrouped, so every member, and its link, has text.
    #[test]
    fn b6_apa_group_member_is_never_empty() {
        let refs = include_str!("../../tests/golden/csl/same-surname-coauthor.refs.toml");
        let (refs, ds) = References::from_toml(refs);
        assert!(ds.is_empty(), "{ds:?}");
        let cite = |key| Cite { key, locator: "" };
        // The golden's sequence: alone, the last citation is disambiguated.
        let mut clusters: Vec<Vec<Cite<'_>>> = [
            "smith-jane2020",
            "smith-kate2020",
            "smith-doe2020",
            "smith-nd-gloss",
            "smith-nd-asides",
        ]
        .into_iter()
        .map(|k| vec![cite(k)])
        .collect();
        clusters.push(vec![
            cite("smith-nd-gloss"),
            cite("smith-nd-asides"),
            cite("smith-jane2020"),
        ]);
        let out = engine()
            .format(CitationStyle::Apa, &refs, &clusters)
            .unwrap();
        let c = &out.clusters[5];
        assert!(
            c.pieces
                .iter()
                .all(|p| !matches!(p, Piece::Member(_, h) if h.trim().is_empty())),
            "{c:?}"
        );
        assert_eq!(c.html, "(Smith, n.d.; Smith, n.d.; Smith, 2020)");
        // The bibliography comes from the first run; the rerun has none.
        assert_eq!(out.bibliography.len(), 5, "{:?}", out.bibliography);
    }
    use hayagriva::ElemChildren;
    use hayagriva::citationberg::{FontVariant, TextDecoration};

    fn html_of(c: &ElemChildren) -> String {
        html(&c.0)
    }

    fn text(s: &str, f: hayagriva::Formatting) -> ElemChild {
        ElemChild::Text(Formatted {
            text: s.to_owned(),
            formatting: f,
        })
    }

    /// Plan D2: semantic tags, escaped text, no inline style; small caps
    /// and underline keep only their text; links stay text.
    #[test]
    fn d2_element_tree_to_html() {
        let plain = hayagriva::Formatting::default();
        let italic = hayagriva::Formatting {
            font_style: FontStyle::Italic,
            ..plain
        };
        let bold_sup = hayagriva::Formatting {
            font_weight: FontWeight::Bold,
            vertical_align: VerticalAlign::Sup,
            ..plain
        };
        let other = hayagriva::Formatting {
            font_variant: FontVariant::SmallCaps,
            text_decoration: TextDecoration::Underline,
            ..plain
        };
        let tree = ElemChildren(vec![
            text("A <b> & \"c\" ", plain),
            text("Margins", italic),
            text(" and", italic),
            text("2", bold_sup),
            text("caps", other),
            ElemChild::Link {
                text: Formatted {
                    text: "https://example.org/?a=1&b=2".to_owned(),
                    formatting: plain,
                },
                url: "https://example.org/?a=1&b=2".to_owned(),
            },
            ElemChild::Markup("<x>".to_owned()),
        ]);
        assert_eq!(
            html_of(&tree),
            "A &lt;b&gt; &amp; &quot;c&quot; <i>Margins and</i><b><sup>2</sup></b>caps\
             https://example.org/?a=1&amp;b=2&lt;x&gt;"
        );
    }

    /// DEC-16, plan D3: locator labels.
    #[test]
    fn d3_locator_labels() {
        let cases = [
            ("p. 45", Locator::Page, "45"),
            ("pp. 33–35", Locator::Page, "33–35"),
            ("p.45", Locator::Page, "45"),
            ("chap. 2", Locator::Chapter, "2"),
            ("sec. 4", Locator::Section, "4"),
            ("\u{a7} 4", Locator::Section, "4"),
            ("para. 3", Locator::Paragraph, "3"),
            ("fig. 1", Locator::Figure, "1"),
            ("vol. 2", Locator::Volume, "2"),
            ("l. 7", Locator::Line, "7"),
            ("ll. 7–9", Locator::Line, "7–9"),
            ("45", Locator::Page, "45"),
            ("p.", Locator::Page, "p."),
            ("preface", Locator::Page, "preface"),
        ];
        for (text, loc, value) in cases {
            let got = locator(text).unwrap();
            assert_eq!(got.0, loc, "{text}");
            assert_eq!(got.1, LocatorPayload::Str(value), "{text}");
        }
        assert!(locator("").is_none());
    }

    const REFS: &str = r#"
[smith2020]
type = "book"
title = "Margins and Meaning"
author = [{family = "Smith", given = "Jane"}]
issued = {date-parts = [[2020]]}

[smith2020b]
type = "book"
title = "Another 2020 Book"
author = [{family = "Smith", given = "Jane"}]
issued = {date-parts = [[2020]]}

[smith2021]
type = "book"
title = "More Margins"
author = [{family = "Smith", given = "Jane"}]
issued = {date-parts = [[2021]]}

[doe2021]
type = "article-journal"
title = "Notes on Notes"
author = [{family = "Doe", given = "John"}]
issued = {date-parts = [[2021]]}

[anon]
type = "book"
title = "Nameless Work"
issued = {date-parts = [[2019]]}

[essay2025]
type = "webpage"
title = "Thinking in the Margin"
author = [{family = "Rivera", given = "Ana"}]
issued = {date-parts = [[2025]]}
URL = "https://example.org/a?b=1&c=2"
"#;

    fn refs() -> References {
        let (refs, ds) = References::from_toml(REFS);
        assert!(ds.is_empty(), "{ds:?}");
        refs
    }

    fn cites<'a>(c: &[(&'a str, &'a str)]) -> Vec<Cite<'a>> {
        c.iter()
            .map(|&(key, locator)| Cite { key, locator })
            .collect()
    }

    fn htmls(f: &FormatOutput) -> Vec<&str> {
        f.clusters.iter().map(|c| c.html.as_str()).collect()
    }

    fn bib(f: &FormatOutput, key: &str) -> String {
        f.bibliography
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, h)| h.clone())
            .unwrap_or_default()
    }

    /// B4, phase 10 task 2: the archived styles are the ones
    /// THIRD_PARTY_NOTICES.md names, with their CSL title, id and authors,
    /// under CC BY-SA 3.0.
    #[test]
    fn b4_archived_styles_match_third_party_notices() {
        let notice = include_str!("../../../../THIRD_PARTY_NOTICES.md");
        let engine = Engine::load();
        for style in [CitationStyle::Apa, CitationStyle::Chicago] {
            let info = &engine.style(style).expect("an independent style").info;
            let authors: Vec<&str> = info.authors.iter().map(|a| a.name.as_str()).collect();
            let row = format!(
                "| {} | `{}` | {} |",
                info.title.value,
                info.id,
                authors.join(", ")
            );
            assert!(notice.contains(&row), "THIRD_PARTY_NOTICES.md lacks {row}");
            let rights = format!("{:?}", info.rights);
            assert!(rights.contains("by-sa/3.0"), "{rights}");
        }
        assert!(notice.contains("https://creativecommons.org/licenses/by-sa/3.0/"));
        assert!(!engine.locales.is_empty());
    }

    /// DEC-16 and v40: in APA, repeated authors collapse with ", " and
    /// different authors are kept apart with "; " (Hayagriva 0.10.1 needs
    /// [`repair_delimiters`] for the second).
    #[test]
    fn dec16_apa_group_delimiters() {
        let refs = refs();
        let f = engine()
            .format(
                CitationStyle::Apa,
                &refs,
                &[
                    cites(&[("smith2020", ""), ("doe2021", "p. 4")]),
                    cites(&[("smith2021", ""), ("doe2021", ""), ("smith2020", "")]),
                    cites(&[("anon", ""), ("doe2021", "")]),
                ],
            )
            .unwrap();
        assert_eq!(
            htmls(&f),
            [
                "(Doe, 2021, p. 4; Smith, 2020a)",
                "(Doe, 2021; Smith, 2020a, 2021)",
                "(Doe, 2021; <i>Nameless Work</i>, 2019)",
            ]
        );
        assert_eq!(
            f.clusters[0].pieces,
            [
                Piece::Glue("(".into()),
                Piece::Member(1, "Doe, 2021, p. 4".into()),
                Piece::Glue("; ".into()),
                Piece::Member(0, "Smith, 2020a".into()),
                Piece::Glue(")".into()),
            ]
        );
    }

    /// N-CITE, B5: CMOS 18 gives a source's later notes in short form and
    /// never "Ibid.", even for consecutive notes of one source.
    #[test]
    fn b5_cmos18_short_notes_without_ibid() {
        let refs = refs();
        let f = engine()
            .format(
                CitationStyle::Chicago,
                &refs,
                &[
                    cites(&[("smith2020", "p. 45")]),
                    cites(&[("smith2020", "p. 50")]),
                    cites(&[("smith2020", "")]),
                    cites(&[("doe2021", "")]),
                ],
            )
            .unwrap();
        assert_eq!(
            htmls(&f),
            [
                "Jane Smith, <i>Margins and Meaning</i> (2020), 45.",
                "Smith, <i>Margins and Meaning</i>, 50.",
                "Smith, <i>Margins and Meaning</i>.",
                "John Doe, <i>Notes on Notes</i>, 2021.",
            ]
        );
        assert!(htmls(&f).iter().all(|h| !h.contains("Ibid")));
    }

    /// Spec §7.4: every item reaches the bibliography, cited or not, in the
    /// style's order; text and URLs are escaped, and URLs stay text.
    #[test]
    fn b4_bibliography_holds_every_item() {
        let refs = refs();
        let f = engine()
            .format(CitationStyle::Chicago, &refs, &[cites(&[("doe2021", "")])])
            .unwrap();
        let keys: Vec<&str> = f.bibliography.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            [
                "doe2021",
                "anon",
                "essay2025",
                "smith2020b",
                "smith2020",
                "smith2021"
            ]
        );
        assert_eq!(
            bib(&f, "essay2025"),
            "Rivera, Ana. \u{201c}Thinking in the Margin.\u{201d} 2025. \
             https://example.org/a?b=1&amp;c=2."
        );
        let all: String = f.bibliography.iter().map(|(_, h)| h.as_str()).collect();
        assert!(!all.contains("style=") && !all.contains("<a "), "{all}");
    }

    /// A key that isn't a valid item is E-REF-MISSING, not a panic.
    #[test]
    fn e_ref_missing_when_formatting_an_unknown_key() {
        let refs = refs();
        let e = engine()
            .format(CitationStyle::Apa, &refs, &[cites(&[("nobody", "")])])
            .unwrap_err();
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].code, E_REF_MISSING);
    }

    /// Plan D8: Hayagriva 0.10.1 quirks, pinned so an upgrade shows.
    ///
    /// - APA `webpage` with a year only: the bibliography reads "(2025,)",
    ///   because the style's date group expects a month and day.
    /// - APA year suffixes follow citation order, not bibliography order:
    ///   "Margins and Meaning" is cited first and gets 2020a, but sorts
    ///   after "Another 2020 Book" (2020b).
    #[test]
    fn d8_hayagriva_quirks_pinned() {
        let refs = refs();
        let f = engine()
            .format(
                CitationStyle::Apa,
                &refs,
                &[
                    cites(&[("smith2020", ""), ("smith2020b", "")]),
                    cites(&[("essay2025", "")]),
                ],
            )
            .unwrap();
        assert_eq!(htmls(&f), ["(Smith, 2020a, 2020b)", "(Rivera, 2025)"]);
        assert_eq!(
            bib(&f, "essay2025"),
            "Rivera, A. (2025,). <i>Thinking in the Margin</i>. https://example.org/a?b=1&amp;c=2"
        );
        let order: Vec<&str> = f.bibliography.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            order,
            [
                "doe2021",
                "anon",
                "essay2025",
                "smith2020b",
                "smith2020",
                "smith2021"
            ]
        );
        assert_eq!(
            bib(&f, "smith2020b"),
            "Smith, J. (2020b). <i>Another 2020 Book</i>."
        );
        assert_eq!(
            bib(&f, "smith2020"),
            "Smith, J. (2020a). <i>Margins and Meaning</i>."
        );
    }
}

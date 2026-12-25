//! The fragment profile (spec §7.1, TR5; DEC-21; phase 11 task 2): an
//! anchor's atoms as plain HTML, the fallback copy of a transclusion.
//!
//! It follows the reference checker's `fragment_html`: each leaf block the
//! anchor touches, in order, keeps its block element and holds only its
//! covered atoms. Leaf blocks are written one after another, so a list,
//! block quote or table around them isn't kept: a list item's or a table
//! cell's text is a `<p>`, as the checker, which models no containers,
//! writes every text block that isn't a heading. There are no annotation
//! wrappers, numbers, note links or anchor spans. Formulas pass through as
//! `.math`, inline code and pictures as they are; citations become `<cite>`
//! text ([`cite::fragment_markup`]); a transclusion becomes
//! `p.tx-ref` (one level only, so there are no cycles) and an excerpt its
//! `<blockquote>` copy.
//!
//! Raw HTML is clipped like any atom, so a copy could hold an opening tag
//! without its end, or an end without its start, which would close or
//! swallow the embedding page's `div.tx`. A copy that holds raw HTML is
//! therefore passed through the `module` sanitizer profile, which parses
//! it on its own and writes it back balanced, as the page's module HTML is
//! (01 §3.2 step 1; phase 11 security review), without its `id` and `name`
//! attributes, which could repeat the embedding page's (phase 12 decision
//! J).

use std::collections::BTreeMap;
use std::ops::Range;

use model::{CitationStyle, Diagnostic};

use super::{Budget, Inline, SegAttrs, esc, img_html, math_tex};
use crate::annotate::segments::{Leaf, Segment, is_text, leaf_of, path_of};
use crate::annotate::{Doc, PartDoc, ex_dest, tx_dest};
use crate::cite::{self, Markup};
use crate::envelope::PartName;
use crate::links::Links;
use crate::markdown::{AtomKind, BlockKind, Markdown, NodeKind};
use crate::sanitize;

/// Anchor `id` of `doc` in the fragment profile (spec §7.1), or `None` when
/// `doc` has no such anchor. `doc` must have no errors: citations are
/// formatted with its references. `links` resolves the links to the author's
/// own entries as `doc`'s page does (spec §7.9).
pub(crate) fn fragment_html(
    doc: &Doc,
    id: &str,
    style: CitationStyle,
    links: Option<&dyn Links>,
) -> Result<Option<String>, Vec<Diagnostic>> {
    let Some(x) = doc.anchors.get(id) else {
        return Ok(None);
    };
    let Some(part) = doc.part(x.part) else {
        return Ok(None);
    };
    let range = x.gs..x.ge.min(part.md.atoms.len());
    let segs = segments(part, range.clone());
    // A citation group, clipped to the fragment: one segment of more than
    // one atom (N-CITE-GROUP).
    let groups: BTreeMap<usize, usize> = segs
        .iter()
        .filter(|s| s.solo && s.atoms.len() > 1)
        .map(|s| (s.atoms.start, s.atoms.end.saturating_sub(1)))
        .collect();
    let atoms = part.md.atoms.get(range.clone()).unwrap_or_default();
    let has_cites = atoms.iter().any(|a| a.kind == AtomKind::Cite);
    let has_html = atoms
        .iter()
        .any(|a| matches!(a.kind, AtomKind::InlineHtml | AtomKind::HtmlBlock));
    let cites = if part.name == PartName::Body && has_cites {
        Some(cite::fragment_markup(
            style, &doc.refs, &doc.cites, range, &groups,
        )?)
    } else {
        None
    };
    let html = write(doc, part, &segs, cites.as_ref(), links);
    if !has_html {
        return Ok(Some(html));
    }
    sanitize::sanitize_copy(&html)
        .map(Some)
        .map_err(|d| vec![*d])
}

/// The fragment's segments (the checker's): runs of text atoms with the
/// same leaf block and inline elements, every other atom alone, and each
/// citation group as one segment, cut at the fragment's end.
fn segments(part: &PartDoc, range: Range<usize>) -> Vec<Segment> {
    let md = &part.md;
    let mut segs: Vec<Segment> = Vec::new();
    let mut i = range.start;
    while i < range.end {
        let Some(a) = md.atoms.get(i) else { break };
        let leaf = leaf_of(md, i);
        let path = path_of(md, i);
        if let Some(&last) = part.cite_groups.get(&i) {
            let end = (last.min(range.end.saturating_sub(1)) + 1).max(i + 1);
            segs.push(Segment {
                atoms: i..end,
                leaf,
                path,
                solo: true,
            });
            i = end;
            continue;
        }
        let solo = !is_text(a.kind);
        match segs.last_mut() {
            Some(s) if !solo && !s.solo && s.leaf == leaf && s.path == path => s.atoms.end = i + 1,
            _ => segs.push(Segment {
                atoms: i..i + 1,
                leaf,
                path,
                solo,
            }),
        }
        i += 1;
    }
    segs
}

fn write(
    doc: &Doc,
    part: &PartDoc,
    segs: &[Segment],
    cites: Option<&Markup>,
    links: Option<&dyn Links>,
) -> String {
    let md = &part.md;
    let clean = part.clean();
    let derived: BTreeMap<usize, BlockKind> = md.blocks.iter().map(|b| (b.atom, b.kind)).collect();
    let none = BTreeMap::new();
    let numbers = BTreeMap::new();
    let budget = Budget::unlimited();
    let attrs = SegAttrs::new(&part.cover);
    let inline = Inline {
        md,
        clean,
        segs,
        attrs: &attrs,
        budget: &budget,
        anchor_starts: &none,
        ends_after: &none,
        numbers: &numbers,
        annotated: false,
        cites,
        media: None,
        links,
    };
    let mut out = String::new();
    let mut k = 0;
    while let Some(first) = segs.get(k) {
        let leaf = first.leaf;
        let n = segs
            .get(k..)
            .unwrap_or_default()
            .iter()
            .take_while(|s| s.leaf == leaf)
            .count();
        let block = k..k + n;
        let a = first.atoms.start;
        let kind = md.atoms.get(a).map(|x| x.kind);
        match (leaf, derived.get(&a)) {
            (Leaf::Atom(_), _) if kind == Some(AtomKind::CodeBlock) => {
                let text = md.code_block(a).map_or("", |c| c.text.as_str());
                out.push_str(&format!("<pre><code>{}</code></pre>", esc(text)));
            }
            (Leaf::Atom(_), _) if kind == Some(AtomKind::ThematicBreak) => out.push_str("<hr>"),
            // Raw HTML passes through, as on the page; the embedding
            // page's checks see it (01 §3.2 steps 1 and 7).
            (Leaf::Atom(_), _) if kind == Some(AtomKind::HtmlBlock) => {
                let x = md.atoms.get(a).map_or(0..0, |x| x.start..x.end);
                out.push_str(clean.get(x).unwrap_or_default());
            }
            (Leaf::Node(_), Some(BlockKind::Picture)) => {
                let (src, title) = md
                    .image(a)
                    .map_or(("", ""), |i| (i.dest.as_str(), i.title.as_str()));
                let alt = md.image_alt(clean, a);
                out.push_str(&format!(
                    "<figure>{}</figure>",
                    img_html(src, &alt, title, None)
                ));
            }
            (Leaf::Node(_), Some(BlockKind::DisplayMath)) => out.push_str(&format!(
                "<div class=\"math math-display\">{}</div>",
                esc(&math_tex(md, clean, a))
            )),
            (Leaf::Node(_), Some(BlockKind::Embed)) => out.push_str(&embed(doc, md, a)),
            (leaf, _) => {
                let tag = match leaf {
                    Leaf::Node(n) => match md.nodes.get(n).map(|x| &x.kind) {
                        Some(NodeKind::Heading(level)) => format!("h{}", (level + 1).min(6)),
                        _ => "p".to_owned(),
                    },
                    Leaf::Atom(_) => "p".to_owned(),
                };
                out.push_str(&format!("<{tag}>"));
                inline.run(&mut out, block);
                out.push_str(&format!("</{tag}>"));
            }
        }
        k += n.max(1);
    }
    out
}

/// An embed in a fragment: a transclusion as `p.tx-ref`, which the build
/// may turn into a link (spec §7.1), an excerpt as its `<blockquote>` copy
/// (spec §7.5).
fn embed(doc: &Doc, md: &Markdown, a: usize) -> String {
    let src = md
        .image(a)
        .map(|i| i.raw_dest.clone().unwrap_or_else(|| i.dest.clone()))
        .unwrap_or_default();
    if let Some(id) = ex_dest(&src) {
        return doc.captures.get(id).map_or_else(String::new, |c| {
            format!(
                "<blockquote cite=\"{}\">{}</blockquote>",
                esc(&c.source),
                c.html
            )
        });
    }
    tx_ref(&src)
}

/// A transclusion in the fragment profile (spec §7.1): `p.tx-ref`, which
/// names its source and expands nothing.
pub(super) fn tx_ref(src: &str) -> String {
    let (entry, anchor) = tx_dest(src).unwrap_or_default();
    format!(
        "<p class=\"tx-ref\" data-tx-entry=\"{}\" data-tx-anchor=\"{}\"></p>",
        esc(entry),
        esc(anchor)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotate::analyse;

    const EX3: &str = include_str!(
        "../../../../planning/design/annotation_ref/examples/ex3-margins-and-sources.md"
    );

    fn entry(body: &str, notes: &str) -> String {
        format!(
            "+++\nformat = \"blog-entry/1\"\n+++\n::: title\nT\n:::\n::: body\n{body}\n:::\n{notes}"
        )
    }

    fn frag(src: &str, id: &str, style: CitationStyle) -> String {
        let doc = analyse(src);
        assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
        fragment_html(&doc, id, style, None)
            .expect("formats")
            .expect("has the anchor")
    }

    /// Spec §7.1 (TR5): a partly covered block holds only its covered
    /// atoms, inside its inline elements; annotations add nothing.
    #[test]
    fn tr5_fragment_clips_blocks_and_drops_annotations() {
        let src = entry(
            "One []{ann-start=a}two *three []{anchor-start=k}four* `five`[]{ann-end=a} six.\n\n\
             Seven ![cat](c.png) eight[]{anchor-end=k} nine.",
            "::: notes\n[^a]: A note.\n:::\n",
        );
        assert_eq!(
            frag(&src, "k", CitationStyle::Chicago),
            "<p><em>four</em> <code>five</code> six.</p><p>Seven <img src=\"c.png\" \
             alt=\"cat\"> eight</p>"
        );
        let doc = analyse(&src);
        assert_eq!(
            fragment_html(&doc, "nope", CitationStyle::Chicago, None),
            Ok(None)
        );
    }

    /// Spec §7.1: a block anchor's fragment keeps the block element; a
    /// heading moves down a level as on the page; a container's leaf
    /// blocks are written one after another, as the checker writes them.
    #[test]
    fn tr5_block_anchors_keep_their_element() {
        let src = entry(
            "[]{anchor-block=h}## Setup\n\n\
             []{anchor-block=m}$$x^2$$\n\n\
             []{anchor-block=l}- one\n- *two*\n\n\
             []{anchor-block=q}> quoted\n> text\n\n\
             []{anchor-block=t}| a | b |\n|---|---|\n| c | d |\n\n\
             []{anchor-block=r}***",
            "",
        );
        let f = |id| frag(&src, id, CitationStyle::Chicago);
        assert_eq!(f("h"), "<h3>Setup</h3>");
        assert_eq!(f("m"), "<div class=\"math math-display\">x^2</div>");
        assert_eq!(f("l"), "<p>one</p><p><em>two</em></p>");
        assert_eq!(f("q"), "<p>quoted\ntext</p>");
        assert_eq!(f("t"), "<p>a</p><p>b</p><p>c</p><p>d</p>");
        assert_eq!(f("r"), "<hr>");
    }

    /// Spec §7.1: a transclusion in a fragment is `p.tx-ref` (one level
    /// only), an excerpt its `<blockquote>` copy (spec §7.5).
    #[test]
    fn tr5_nested_transclusion_and_excerpt() {
        let src = EX3
            .replace("An earlier post", "[]{anchor-start=k}An earlier post")
            .replace("![](ex:q1)", "![](ex:q1)[]{anchor-end=k}");
        assert_eq!(
            frag(&src, "k", CitationStyle::Chicago),
            "<p>An earlier post said it best:</p><p class=\"tx-ref\" \
             data-tx-entry=\"01jfz3k2q8m4v7x9b2c5d8e1f9\" data-tx-anchor=\"margins\"></p>\
             <p>And one essay puts it this way:</p><blockquote \
             cite=\"https://example.org/essay\"><p>The margin is where readers think.</p>\
             </blockquote>"
        );
    }

    /// Spec §7.1, §7.3 "Fragments" (phase 11 decision E): citations are
    /// `<cite>` text in the style's short in-text form, with no b-number,
    /// link or pop-up; Chicago's are short even for a source's first
    /// citation, APA groups one `<cite>`.
    #[test]
    fn tr5_citations_are_cite_text() {
        assert_eq!(
            frag(EX3, "claim", CitationStyle::Chicago),
            "<p>Margin notes help readers <cite>(Smith, <i>Margins and Meaning</i>, 45)</cite>, \
             though some disagree <cite>(Doe, <i>Notes on Notes</i>)</cite>.</p>"
        );
        assert_eq!(
            frag(EX3, "claim", CitationStyle::Apa),
            "<p>Margin notes help readers <cite>(Smith, 2020, p. 45)</cite>, though some \
             disagree <cite>(Doe, 2021)</cite>.</p>"
        );
        let refs = EX3
            .split("::: references\n")
            .nth(1)
            .and_then(|r| r.split(":::").next())
            .expect("references");
        let src = entry(
            "[]{anchor-start=k}See ![](cite:smith2020) ![p. 4](cite:doe2021) and \
             ![](cite:smith2020).[]{anchor-end=k}",
            &format!("::: references\n{refs}:::\n"),
        );
        assert_eq!(
            frag(&src, "k", CitationStyle::Apa),
            "<p>See <cite>(Doe, 2021, p. 4; Smith, 2020)</cite> and <cite>(Smith, 2020)</cite>.</p>"
        );
        assert_eq!(
            frag(&src, "k", CitationStyle::Chicago),
            "<p>See <cite>(Smith, <i>Margins and Meaning</i>)</cite> <cite>(Doe, <i>Notes on \
             Notes</i>, 4)</cite> and <cite>(Smith, <i>Margins and Meaning</i>)</cite>.</p>"
        );
    }

    /// Spec §7.1: anchors in the title render as a paragraph.
    #[test]
    fn tr5_title_anchor_is_a_paragraph() {
        let src = EX3.replace(
            "Margins and []{ann-start=t1}sources[]{ann-end=t1}",
            "[]{anchor-start=t}Margins and []{ann-start=t1}sources[]{ann-end=t1}[]{anchor-end=t}",
        );
        assert_eq!(
            frag(&src, "t", CitationStyle::Apa),
            "<p>Margins and sources</p>"
        );
    }
}

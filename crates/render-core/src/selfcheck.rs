//! The property behind the fuzz target and its stable proptest (04 T4.6;
//! phase 08 decision F). Built for render-core's own tests and, with the
//! `selfcheck` feature, for `fuzz/`; never part of render-core.wasm.

use std::ops::Range;

use model::{CitationStyle, Diagnostic};

use crate::annotate::{self, Doc, segments};
use crate::{Profile, editor, entry, write};

/// Checks one input against the guarantees render-core gives for any text:
///
/// - no export panics on it, valid or not, in either citation style
///   (04 T4.6);
/// - `parse-entry` accepts it exactly when the analysis finds no error;
/// - for a valid entry, each annotation's segments are exactly its atoms
///   (AN12, spec §3.1), in the source and in its canonical form;
/// - the canonical form `C` is a fixed point, `serialize(parse(C)) = C`
///   (RT2), and renders as the source does (RT3, spec §4.7).
///
/// Returns what failed, with the input, for the fuzzer or the proptest to
/// report.
pub fn check(src: &str) -> Result<(), String> {
    let _ = editor::markdown_html(src, Profile::Block, None, CitationStyle::Chicago);
    let _ = editor::markdown_html(src, Profile::Inline, None, CitationStyle::Chicago);
    let _ = editor::plain_text(src, Profile::Block);
    // APA too: its groups and the ungrouped fallback run take other paths
    // through the CSL engine (phase 10 security review).
    let _ = editor::markdown_html(src, Profile::Block, None, CitationStyle::Apa);
    let _ = editor::preview(src, CitationStyle::Apa);
    let rendered = editor::preview(src, CitationStyle::Chicago);
    let parsed = editor::parse_entry(src);
    let doc = annotate::analyse(src);
    if doc.has_errors() {
        return match parsed {
            Err(_) => Ok(()),
            Ok(_) => Err(format!(
                "parse-entry accepted an entry with errors: {src:?}"
            )),
        };
    }
    an12(&doc).map_err(|e| format!("{e} in {src:?}"))?;
    let split_break = splits_a_hard_break(&doc);
    let canonical = match write::serialize(entry::from_doc(&doc)) {
        Ok(c) => c,
        // Two model gaps the writer can't always cover (PROPOSAL in the
        // phase 08 PR): leaving out an empty link can leave a line break at
        // a paragraph's edge, or two in a row; and spans that end inside a
        // hard break, which the model holds as one item, can change their
        // numbering order once they enclose all of it. Parse-entry then
        // refuses with E-MODEL, as designed for a model it can't write.
        Err(e) if (has_empty_link(&doc) || split_break) && codes(&e) == entry::E_MODEL => {
            return match parsed {
                Err(p) if codes(&p) == entry::E_MODEL => Ok(()),
                _ => Err(format!(
                    "parse-entry opened an entry it can't write: {src:?}"
                )),
            };
        }
        Err(e) => {
            return Err(format!(
                "a valid entry can't be written ({}): {src:?}",
                codes(&e)
            ));
        }
    };
    drop(doc);
    let again = annotate::analyse(&canonical);
    if again.has_errors() {
        return Err(format!(
            "the canonical form has errors ({}): {canonical:?}",
            codes(&again.diagnostics)
        ));
    }
    an12(&again).map_err(|e| format!("{e} in the canonical form {canonical:?}"))?;
    let twice = write::serialize(entry::from_doc(&again)).map_err(|e| {
        format!(
            "the canonical form can't be written ({}): {canonical:?}",
            codes(&e)
        )
    })?;
    if twice != canonical {
        return Err(format!(
            "RT2: the canonical form isn't a fixed point: {canonical:?} became {twice:?}"
        ));
    }
    if !split_break
        && merged(editor::preview(&canonical, CitationStyle::Chicago)) != merged(rendered)
    {
        return Err(format!(
            "RT3: {src:?} and its canonical form {canonical:?} render differently"
        ));
    }
    parsed
        .map(|_| ())
        .map_err(|e| format!("parse-entry refused a valid entry ({}): {src:?}", codes(&e)))
}

/// A render with adjacent identical inline elements joined, nested ones of
/// one kind collapsed, and segment wrappers dropped. The model, like the
/// editor, can't tell `*a*_b_` from `*ab*`, `*_a_*` from `*a*`, or two
/// adjacent links to one place from one link, so the canonical form writes
/// them as one element (PROPOSAL in the phase 08 PR); RT3 is checked up to
/// that. Segments are checked by AN12 instead.
fn merged(r: Result<editor::Output, Vec<Diagnostic>>) -> Result<Option<String>, String> {
    let out = r.map_err(|e| codes(&e))?;
    Ok(out
        .page
        .map(|p| without_empty(&without_empty(&join_adjacent(&p.main), "a"), "p")))
}

/// `html` without `name` elements that hold nothing. The model has no place
/// for an empty link (`[](…)`, no atoms), nor for a paragraph that held only
/// one (PROPOSAL in the phase 08 PR).
fn without_empty(html: &str, name: &str) -> String {
    let open = format!("<{name}");
    let close = format!("</{name}>");
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(i) = rest.find(&open) {
        let (before, tag) = rest.split_at(i);
        out.push_str(before);
        let empty = tag
            .get(open.len()..)
            .is_some_and(|t| t.starts_with([' ', '>']))
            .then(|| tag.find('>'))
            .flatten()
            .filter(|&end| tag.get(end + 1..).is_some_and(|t| t.starts_with(&close)));
        match empty {
            Some(end) => {
                rest = tag.get(end + 1 + close.len()..).unwrap_or_default();
                // A block element takes its line's indentation with it, and
                // a container it leaves empty renders as `<x></x>`.
                if name == "p" {
                    out.truncate(out.trim_end().len());
                    let next = rest.trim_start();
                    let after_start_tag = out
                        .rfind('<')
                        .and_then(|i| out.get(i..))
                        .is_some_and(|t| !t.starts_with("</"));
                    if after_start_tag && next.starts_with("</") {
                        rest = next;
                    }
                }
            }
            None => {
                out.push_str(&open);
                rest = tag.get(open.len()..).unwrap_or_default();
            }
        }
    }
    out.push_str(rest);
    out
}

/// See [`merged`]: `</em><em>`, `</strong><strong>`, `</del><del>` and
/// `</a><a …>` with the same attributes are joined, an element inside one
/// of its own kind is dropped, and `<span class="ann-seg…">` wrappers
/// dropped.
fn join_adjacent(html: &str) -> String {
    const JOINABLE: [&str; 4] = ["em", "strong", "del", "a"];
    let mut out = String::with_capacity(html.len());
    // Open tags: whether each is a dropped segment span, and the text of
    // a joinable element's start tag.
    let mut open: Vec<(bool, Option<&str>)> = Vec::new();
    // The output length before the last closing tag of a joinable element,
    // and that element's start tag.
    let mut just_closed: Option<(usize, &str)> = None;
    let mut rest = html;
    while !rest.is_empty() {
        let (token, after) = match rest.strip_prefix('<').and_then(|r| r.find('>')) {
            Some(end) => rest.split_at(end + 2),
            None => rest.split_at(rest.find('<').filter(|&i| i > 0).unwrap_or(rest.len())),
        };
        rest = after;
        if !token.starts_with('<') {
            out.push_str(token);
            just_closed = None;
            continue;
        }
        let name: String = token
            .trim_start_matches(['<', '/'])
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        if let Some(_closing) = token.strip_prefix("</") {
            let (dropped, start) = open.pop().unwrap_or((false, None));
            if dropped {
                continue;
            }
            let before = out.len();
            out.push_str(token);
            just_closed = start.map(|s| (before, s));
            continue;
        }
        let nested = JOINABLE.contains(&name.as_str())
            && open
                .iter()
                .any(|(_, s)| s.is_some_and(|s| tag_name(s) == name));
        if token.starts_with("<span class=\"ann-seg") || nested {
            open.push((true, None));
            continue;
        }
        let void = matches!(
            name.as_str(),
            "br" | "img" | "hr" | "input" | "meta" | "link"
        );
        if !void {
            let joinable = JOINABLE.contains(&name.as_str()).then_some(token);
            open.push((false, joinable));
        }
        if let Some((before, start)) = just_closed.take()
            && start == token
        {
            out.truncate(before);
            continue;
        }
        out.push_str(token);
    }
    out
}

/// Whether a span starts or ends between a hard break's `\\` and its line
/// ending. The model has one item for the break's two atoms, so the
/// canonical form moves that marker past the whole break (PROPOSAL in the
/// phase 08 PR), and RT3's render comparison doesn't apply.
fn splits_a_hard_break(doc: &Doc) -> bool {
    doc.parts.iter().any(|part| {
        let md = &part.md;
        let ends = doc
            .ann
            .values()
            .filter(|s| s.part == part.name)
            .flat_map(|s| [s.gs, s.ge])
            .chain(
                doc.anchors
                    .values()
                    .filter(|s| s.part == part.name && s.block.is_none())
                    .flat_map(|s| [s.gs, s.ge]),
            )
            .collect::<Vec<_>>();
        md.atoms.iter().enumerate().any(|(i, a)| {
            a.kind == crate::markdown::AtomKind::Char
                && md.hard_breaks.contains(&a.start)
                && ends.contains(&(i + 1))
        })
    })
}

/// A tag's element name.
fn tag_name(tag: &str) -> String {
    tag.trim_start_matches(['<', '/'])
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect()
}

/// Whether a part has a link with no atoms (`[](…)`), which the model
/// leaves out.
fn has_empty_link(doc: &Doc) -> bool {
    doc.parts.iter().any(|part| {
        let md = &part.md;
        md.nodes.iter().any(|n| {
            matches!(n.kind, crate::markdown::NodeKind::Link(_))
                && md
                    .atoms
                    .iter()
                    .all(|a| a.end <= n.start || a.start >= n.end)
        })
    })
}

/// AN12 for every part of a valid analysis.
fn an12(doc: &Doc) -> Result<(), String> {
    for part in &doc.parts {
        let spans: Vec<(String, Range<usize>)> = doc
            .ann
            .iter()
            .filter(|(_, s)| s.part == part.name)
            .map(|(id, s)| (id.clone(), s.gs..s.ge))
            .collect();
        if spans.is_empty() {
            continue;
        }
        let bad = segments::self_check(part, &segments::build(part), &spans);
        if !bad.is_empty() {
            return Err(format!(
                "AN12: the segments of {bad:?} in {:?} aren't their atoms",
                part.name
            ));
        }
    }
    Ok(())
}

fn codes(ds: &[Diagnostic]) -> String {
    ds.iter()
        .map(|d| d.code.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests;

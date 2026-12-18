//! The `fragments` expectation (spec §5.2, §7.1, §7.2; TR5; phase 11 task
//! 7): each anchor's fallback copy, as `transclusion.embed` returns it for
//! the case's entry, against the checker's `fragment_html`.
//!
//! - The copy is the children of the `div.tx` that `embed` returns, which
//!   must name the anchor, carry a `data-tx-hash` and a page-relative
//!   `data-tx-src` (05 B9, 04 M7 prep).
//! - The copy must equal the expectation, except the text inside each
//!   `<cite>`: the checker writes stand-ins for Hayagriva's short forms, so
//!   a `<cite>` is compared by its place only, never as a CSL string (phase
//!   11 decision E, as the citation views do). The CSL goldens test the
//!   text.
//! - The expectation is the fragment-profile HTML, pictures as the source
//!   page has them. On the embedding page a relative picture `src` points
//!   at the source page's file, `data-tx-src` followed by the `src` (phase
//!   13 decision E, the spec §7.1 amendment), so the expectation is
//!   compared in that form ([`with_pictures_from`]).

use serde_json::Value;

use super::backend::Diag;
use super::{diag_summary, js, text_diff};

/// The value of attribute `name` in the start tag `open`.
fn attr<'a>(open: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    open.split_once(key.as_str())
        .and_then(|(_, v)| v.split_once('"'))
        .map(|(v, _)| v)
}

/// The `data-tx-src` of the `div.tx` that `div` starts with.
pub fn tx_src(div: &str) -> Option<&str> {
    div.split_once('>')
        .and_then(|(open, _)| attr(open, "data-tx-src"))
}

/// `html` with each relative picture `src` behind `base` (phase 13
/// decision E): a URL, an absolute path or a fragment stays as it is.
pub fn with_pictures_from(html: &str, base: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(at) = rest.find("<img ") {
        let (before, tag) = rest.split_at(at);
        out.push_str(before);
        let end = tag.find('>').map_or(tag.len(), |e| e + 1);
        let (tag, after) = tag.split_at(end);
        let relative = attr(tag, "src").is_some_and(|v| {
            !v.split(['#', '?']).next().unwrap_or_default().is_empty()
                && !v.starts_with(['/', '\\'])
                && !v.contains(':')
        });
        if relative {
            out.push_str(&tag.replacen(" src=\"", &format!(" src=\"{base}"), 1));
        } else {
            out.push_str(tag);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The children of `div.tx` for `anchor`, after checking its attributes.
pub fn copy_of<'a>(div: &'a str, anchor: &str) -> Result<&'a str, String> {
    let (open, rest) = div
        .split_once('>')
        .ok_or_else(|| format!("embed gave no element: {}", js(div)))?;
    if !open.starts_with("<div class=\"tx\" ") {
        return Err(format!("embed gave no div.tx: {}", js(open)));
    }
    let attr = |name: &str| attr(open, name);
    if attr("data-tx-anchor") != Some(anchor) {
        return Err(format!(
            "div.tx doesn't name anchor {}: {}",
            js(anchor),
            js(open)
        ));
    }
    match attr("data-tx-hash") {
        Some(h) if h.starts_with("sha256-") && h.len() == 71 => {}
        _ => return Err(format!("div.tx has no sha256 data-tx-hash: {}", js(open))),
    }
    match attr("data-tx-src") {
        Some(src) if !src.starts_with('/') && !src.contains(':') && !src.contains("//") => {}
        _ => {
            return Err(format!(
                "div.tx has no page-relative data-tx-src: {}",
                js(open)
            ));
        }
    }
    rest.strip_suffix("</div>")
        .ok_or_else(|| format!("div.tx isn't closed: {}", js(div)))
}

/// `html` with each `<cite>`'s contents replaced by `…`.
pub fn without_cite_text(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some((before, after)) = rest.split_once("<cite>") {
        out.push_str(before);
        out.push_str("<cite>…</cite>");
        rest = after.split_once("</cite>").map_or("", |(_, r)| r);
    }
    out.push_str(rest);
    out
}

/// Checks `want` (`{anchor: html}`) with `embed(anchor)`.
pub fn check(
    want: &Value,
    mut embed: impl FnMut(&str) -> Result<String, Vec<Diag>>,
) -> Result<(), String> {
    let want = want
        .as_object()
        .ok_or("fragments is not an object of anchor IDs")?;
    let mut errs = Vec::new();
    for (anchor, html) in want {
        let Some(html) = html.as_str() else {
            errs.push(format!("{anchor}: the expected fragment isn't a string"));
            continue;
        };
        let got = match embed(anchor) {
            Ok(div) => div,
            Err(ds) => {
                errs.push(format!("{anchor}: embed refused: {}", diag_summary(&ds)));
                continue;
            }
        };
        match copy_of(&got, anchor) {
            Ok(copy) => {
                let html = with_pictures_from(html, tx_src(&got).unwrap_or_default());
                let (g, w) = (without_cite_text(copy), without_cite_text(&html));
                if g != w {
                    errs.push(format!("{anchor}: {}", text_diff(&g, &w)));
                }
            }
            Err(e) => errs.push(format!("{anchor}: {e}")),
        }
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs.join("; "))
    }
}

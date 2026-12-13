#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The formula budget (DEC-17, S11; limits approved 2026-12-13): a formula
//! longer than 8,192 bytes of TeX or nesting deeper than 64 levels is
//! `E-MATH-BUDGET`, with the formula's range in the part's stored source
//! (DEC-20 D2).

use render_core::math::{E_MATH_BUDGET, MAX_FORMULA_BYTES, MAX_FORMULA_DEPTH};
use render_core::{Origin, RenderCore, Severity};
use serde_json::json;

fn nest(depth: usize) -> String {
    format!("{}x{}", r"\frac{".repeat(depth), "}{y}".repeat(depth))
}

fn load(title: &str, body: &str) -> RenderCore {
    let source =
        format!("+++\nid = \"e1\"\n+++\n::: title\n{title}\n:::\n\r\n::: body\r\n{body}\n:::\n");
    let snap = json!({"version": 1, "profile": "publish",
                      "entries": [{"path": "_source/e.md", "source": source}],
                      "files": ["_source/e.md"]});
    let mut rc = RenderCore::new();
    rc.load(snap.to_string().as_bytes()).unwrap();
    rc
}

fn budget_errors(rc: &RenderCore) -> Vec<render_core::Diagnostic> {
    rc.diagnostics()
        .into_iter()
        .filter(|d| d.diagnostic.code == E_MATH_BUDGET)
        .map(|d| d.diagnostic)
        .collect()
}

#[test]
fn dec17_formulas_within_the_budget_pass() {
    let body = format!(
        "Deep $${}$$ and long ${}$.",
        nest(MAX_FORMULA_DEPTH),
        "x".repeat(MAX_FORMULA_BYTES)
    );
    assert!(budget_errors(&load("T", &body)).is_empty());
}

#[test]
fn dec17_too_deep_is_e_math_budget_with_its_range() {
    let formula = format!("${}$", nest(MAX_FORMULA_DEPTH + 1));
    let body = format!("Text {formula} end.");
    let rc = load("T", &body);
    let errs = budget_errors(&rc);
    assert_eq!(errs.len(), 1, "{errs:?}");
    let d = &errs[0];
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(d.origin, Origin::RenderCore);
    assert_eq!(d.part.as_deref(), Some("body"));
    assert_eq!(d.entry.as_ref().map(|e| e.as_str()), Some("e1"));
    assert!(d.message.contains("65 levels"), "{}", d.message);
    let r = d.range.unwrap();
    assert_eq!((r.start(), r.end()), (5, 5 + formula.len() as u32));
    // The publish view fails closed only on what makes draft status
    // untrustworthy; a formula over budget fails the build later.
    assert!(rc.publish_view().is_ok());
}

#[test]
fn dec17_too_long_in_a_title_and_display_math() {
    let long = "x".repeat(MAX_FORMULA_BYTES + 1);
    let rc = load(&format!("${long}$"), &format!("$${long}$$"));
    let errs = budget_errors(&rc);
    let parts: Vec<_> = errs.iter().filter_map(|d| d.part.as_deref()).collect();
    assert_eq!(parts, ["title", "body"]);
    assert!(errs.iter().all(|d| d.message.contains("8193 bytes")));
}

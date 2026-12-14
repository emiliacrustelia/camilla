//! Entry budgets of the exports that take something other than one entry
//! source: `content.annotated`'s parts and `editor.serialize-entry`'s model
//! (04 M9; phase 08 decision D). The phase 08 security review found these
//! caps had no test; the entry source cap is in `annotate::tests` and the
//! nesting and count caps in module-host's `budget_corpus`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use render_core::annotate::{self, E_BUDGET, MAX_SOURCE_BYTES};
use render_core::editor;

fn codes(ds: &[render_core::Diagnostic]) -> Vec<&str> {
    ds.iter().map(|d| d.code.as_str()).collect()
}

/// The parts of `content.annotated` count together against the 4 MiB cap.
#[test]
fn m9_annotated_parts_share_the_source_cap() {
    let half = MAX_SOURCE_BYTES / 2;
    let parts = |body: usize| {
        vec![
            ("title".to_owned(), "x".repeat(half)),
            ("body".to_owned(), "x".repeat(body)),
        ]
    };
    let at_cap = annotate::analyse_parts(&parts(MAX_SOURCE_BYTES - half));
    assert!(!codes(&at_cap.diagnostics).contains(&E_BUDGET));
    let over = annotate::analyse_parts(&parts(MAX_SOURCE_BYTES - half + 1));
    assert_eq!(codes(&over.diagnostics), [E_BUDGET]);
}

/// `serialize-entry` refuses a model over four times the source cap before
/// parsing its JSON.
#[test]
fn m9_serialize_entry_caps_the_model() {
    let cap = MAX_SOURCE_BYTES * 4;
    // Valid JSON of exactly the cap: a model padded with whitespace.
    let model = r#"{"title":[],"subtitle":null,"body":[],"notes":{}}"#;
    let padded = format!("{model}{}", " ".repeat(cap - model.len()));
    let err = editor::serialize_entry(&format!("{padded} ")).unwrap_err();
    assert_eq!(codes(&err), [E_BUDGET]);
    // At the cap the model is read (and judged on its content).
    if let Err(e) = editor::serialize_entry(&padded) {
        assert!(!codes(&e).contains(&E_BUDGET), "{e:?}");
    }
}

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

/// The editor calls refuse a source over the cap before reading it, with
/// E-BUDGET alone: only the site index reads an oversized entry's envelope
/// (04 M12(a)). A paste of many short lines would otherwise build a line
/// map of the whole paste (phase 08 security review, second pass).
#[test]
fn m9_editor_calls_refuse_an_oversized_source_unread() {
    let paste = format!("::: body\n{}:::\n", "a\n".repeat(MAX_SOURCE_BYTES));
    assert_eq!(codes(&editor::parse_entry(&paste).unwrap_err()), [E_BUDGET]);
    assert_eq!(codes(&editor::preview(&paste).unwrap_err()), [E_BUDGET]);
    // The paste has an envelope error (no title part), reported under the
    // cap: E-BUDGET alone over it shows its envelope wasn't read.
    assert_eq!(
        codes(&editor::parse_entry("::: body\na\n:::\n").unwrap_err()),
        ["E-ENV"]
    );
}

/// `serialize-entry` refuses with E-BUDGET alone a model whose written
/// source would pass the cap. The writer's file always has a valid
/// envelope, so this pins the outcome, not that the size is checked
/// before the file is read back.
#[test]
fn m9_serialize_entry_refuses_a_source_over_the_cap() {
    let model = editor::parse_entry("::: title\nT\n:::\n::: body\nQQQ\n:::\n").unwrap();
    let model: serde_json::Value = serde_json::from_str(&model).unwrap();
    let big = model["model"]
        .to_string()
        .replace("QQQ", &"x".repeat(MAX_SOURCE_BYTES));
    assert_eq!(
        codes(&editor::serialize_entry(&big).unwrap_err()),
        [E_BUDGET]
    );
}

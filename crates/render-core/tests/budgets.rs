//! Entry budgets of the exports that take something other than one entry
//! source: `content.annotated`'s parts and `editor.serialize-entry`'s model
//! (04 M9; phase 08 decision D). The phase 08 security review found these
//! caps had no test; the entry source cap is in `annotate::tests` and the
//! nesting and count caps in module-host's `budget_corpus`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;

use render_core::annotate::{self, E_BUDGET, MAX_MODEL_BYTES, MAX_SOURCE_BYTES};
use render_core::editor;
use render_core::entry::{self, Block, BlockKindJson};

fn codes(ds: &[render_core::Diagnostic]) -> Vec<&str> {
    ds.iter().map(|d| d.code.as_str()).collect()
}

/// The parts of `content.annotated` count together against the source cap.
#[test]
fn m9_annotated_parts_share_the_source_cap() {
    let half = MAX_SOURCE_BYTES / 2;
    let parts = |body: usize| {
        vec![
            ("title".to_owned(), "x".repeat(half)),
            ("body".to_owned(), "x".repeat(body)),
        ]
    };
    let at_cap = annotate::analyse_parts(&parts(MAX_SOURCE_BYTES - half), None);
    assert!(!codes(&at_cap.diagnostics).contains(&E_BUDGET));
    let over = annotate::analyse_parts(&parts(MAX_SOURCE_BYTES - half + 1), None);
    assert_eq!(codes(&over.diagnostics), [E_BUDGET]);
}

/// `serialize-entry` refuses a model over its own cap, 16 MiB, before
/// parsing its JSON (DEC-24: no longer four times the source cap).
#[test]
fn m9_serialize_entry_caps_the_model() {
    let cap = MAX_MODEL_BYTES;
    assert_eq!(cap, 16 << 20);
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

/// RT4: `parse-entry` doesn't hand out a model that `serialize-entry`
/// would refuse. A model is up to about 16 times its source for dense
/// markup, and more where annotations overlap, as every item lists the
/// annotations over it: this 51 KB entry, 1,000 nested annotations over
/// 3,000 items, has a model of about 20 MB (DEC-24; security review of
/// DEC-24).
#[test]
fn rt4_parse_entry_refuses_a_model_over_the_cap() {
    let n = 1000;
    let starts: String = (1..=n).map(|i| format!("[]{{ann-start=a{i}}}")).collect();
    let ends: String = (1..=n)
        .rev()
        .map(|i| format!("[]{{ann-end=a{i}}}"))
        .collect();
    let notes: String = (1..=n).map(|i| format!("[^a{i}]: n\n\n")).collect();
    let src = format!(
        "::: title\nT\n:::\n::: body\n{starts}{}{ends}\n:::\n::: notes\n{notes}:::\n",
        "a*".repeat(3000)
    );
    assert!(src.len() < MAX_SOURCE_BYTES / 16);
    let err = editor::parse_entry(&src).unwrap_err();
    assert_eq!(codes(&err), ["E-MODEL"]);
    assert!(err[0].message.contains(E_BUDGET), "{err:?}");
    assert!(
        err[0].message.contains(&MAX_MODEL_BYTES.to_string()),
        "{err:?}"
    );
    // With fewer items the same entry is a model, and Save takes it back.
    let small = src.replace(&"a*".repeat(3000), &"a*".repeat(30));
    let json: serde_json::Value =
        serde_json::from_str(&editor::parse_entry(&small).unwrap()).unwrap();
    let model = json["model"].to_string();
    assert!(model.len() < MAX_MODEL_BYTES);
    editor::serialize_entry(&model).unwrap();
}

/// 04 M9, DEC-24: the model's items share the lists of IDs over them, one
/// per cover set, so the model costs the same however many annotations
/// cover its items; only its JSON writes each item's IDs out. When every
/// item had its own lists, 8 nested annotations over a dense entry at the
/// source cap exhausted `parse-entry`'s memory (module-host's
/// `budget_corpus`).
#[test]
fn m9_model_items_share_their_cover_lists() {
    let n = 50;
    let starts: String = (1..=n).map(|i| format!("[]{{ann-start=a{i}}}")).collect();
    let ends: String = (1..=n)
        .rev()
        .map(|i| format!("[]{{ann-end=a{i}}}"))
        .collect();
    let notes: String = (1..=n).map(|i| format!("[^a{i}]: n\n\n")).collect();
    // `a*a*…` alternates plain and italic items; `a\` and a line feed is a
    // hard break, whose item stands for two atoms (their lists' union).
    for (dense, min_items) in [("a*", 200), ("a\\\n", 200)] {
        let src = format!(
            "::: title\nT\n:::\n::: body\n{starts}{}x{ends}\n:::\n::: notes\n{notes}:::\n",
            dense.repeat(200)
        );
        let doc = annotate::analyse(&src);
        assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
        let model = entry::from_doc(&doc);
        let Some(Block {
            kind: BlockKindJson::Paragraph { content },
            ..
        }) = model.body.first()
        else {
            panic!("a paragraph: {model:?}");
        };
        assert!(
            content.len() >= min_items,
            "{dense:?}: {} items",
            content.len()
        );
        assert!(
            content.iter().all(|i| i.common().ann.len() == n),
            "{dense:?}"
        );
        let lists: BTreeSet<*const String> =
            content.iter().map(|i| i.common().ann.as_ptr()).collect();
        assert_eq!(
            lists.len(),
            1,
            "{dense:?}: every item holds the one shared list"
        );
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
    assert_eq!(
        codes(&editor::preview(&paste, render_core::CitationStyle::Chicago).unwrap_err()),
        [E_BUDGET]
    );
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

/// `serialize-entry` refuses a model whose content alone passes the source
/// cap before writing it. This one is under the model cap, but each `*`
/// is written escaped: 32 MiB of source, parsed back unit by unit, before
/// the size of the result was checked (DEC-24; security review of DEC-24).
#[test]
fn m9_serialize_entry_refuses_content_over_the_cap_unwritten() {
    let model = editor::parse_entry("::: title\nT\n:::\n::: body\nQQQ\n:::\n").unwrap();
    let model: serde_json::Value = serde_json::from_str(&model).unwrap();
    let stars = model["model"]
        .to_string()
        .replace("QQQ", &"*".repeat(MAX_MODEL_BYTES - 1024));
    assert!(stars.len() <= MAX_MODEL_BYTES);
    let err = editor::serialize_entry(&stars).unwrap_err();
    assert_eq!(codes(&err), [E_BUDGET]);
    assert!(err[0].message.contains("content alone"), "{err:?}");
}

/// Save refuses a part whose pieces pass the source cap before parsing it
/// back, which the bound on text alone misses: 400,000 items of one letter
/// and a hard break are 0.4 MB of text and 1.2 MB of source (security
/// review of DEC-24, second pass).
#[test]
fn m9_serialize_entry_refuses_a_part_over_the_cap_unparsed() {
    let model = editor::parse_entry("::: title\nT\n:::\n::: body\nQQQ\n:::\n").unwrap();
    let model: serde_json::Value = serde_json::from_str(&model).unwrap();
    let pairs = vec![r#"{"text":"a"},{"type":"hard_break"}"#; 400_000].join(",");
    let crafted = model["model"]
        .to_string()
        .replace(r#"{"text":"QQQ"}"#, &pairs);
    assert!(crafted.len() <= MAX_MODEL_BYTES);
    let err = editor::serialize_entry(&crafted).unwrap_err();
    assert_eq!(codes(&err), [E_BUDGET]);
    assert!(err[0].message.contains("body part alone"), "{err:?}");
}

/// Model JSON nested past serde_json's limit, 128 levels, is `E-MODEL`,
/// not a stack overflow (04 M9; security review of DEC-24).
#[test]
fn m9_deeply_nested_model_json_is_e_model() {
    let open = r#"{"type":"blockquote","content":["#.repeat(200);
    let close = "]}".repeat(200);
    let model = format!(
        r#"{{"front_matter":null,"title":[{{"text":"T"}}],"body":[{open}{{"type":"rule","ann":[]}}{close}]}}"#
    );
    let err = editor::serialize_entry(&model).unwrap_err();
    assert_eq!(codes(&err), ["E-MODEL"]);
    assert!(err[0].message.contains("recursion"), "{err:?}");
}

/// The bound counts what each item writes alone: the items of one link
/// share its destination, which the source holds once, so its copies in
/// the model don't count. 2,000 items under a 1,000-byte destination are
/// 2 MB of copies and a 7 KB source.
#[test]
fn m9_a_shared_link_destination_counts_once() {
    let href = format!("https://example.org/{}", "p".repeat(1000));
    let src = format!(
        "::: title\nT\n:::\n::: body\n[{}]({href})\n:::\n",
        "a*b*".repeat(1000)
    );
    let json: serde_json::Value =
        serde_json::from_str(&editor::parse_entry(&src).unwrap()).unwrap();
    let model = json["model"].to_string();
    assert!(model.matches(&href).count() >= 2000);
    assert_eq!(editor::serialize_entry(&model).unwrap(), src);
}

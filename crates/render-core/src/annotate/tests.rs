//! Unit tests for the annotation layer; the conformance suite
//! (`tests/conformance`) runs every `.case` file.

use super::*;

fn entry(body: &str, notes: &str) -> String {
    format!(
        "+++\nformat = \"blog-entry/1\"\n+++\n::: title\nT\n:::\n::: body\n{body}:::\n::: notes\n{notes}:::\n"
    )
}

fn codes(doc: &Doc) -> Vec<&str> {
    let mut v: Vec<&str> = doc.diagnostics.iter().map(|d| d.code.as_str()).collect();
    v.sort_unstable();
    v.dedup();
    v
}

#[test]
fn an3_an17_numbers_by_start_then_shorter_span() {
    // v11: same start, the span that ends first gets the lower number.
    let doc = analyse(&entry(
        "[]{ann-start=b}[]{ann-start=a}alpha[]{ann-end=a} beta[]{ann-end=b}\n",
        "[^a]: A.\n[^b]: B.\n",
    ));
    assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
    assert_eq!(doc.numbers.get("a"), Some(&1));
    assert_eq!(doc.numbers.get("b"), Some(&2));
}

#[test]
fn an8_marker_inside_a_formula_is_e_math() {
    let doc = analyse(&entry(
        "$a = b[]{ann-end=a} + d$ x[]{ann-start=a}y\n",
        "[^a]: A.\n",
    ));
    assert!(codes(&doc).contains(&E_MATH), "{:?}", codes(&doc));
}

#[test]
fn an16_marker_inside_code_is_e_code() {
    let doc = analyse(&entry(
        "Call `foo([]{ann-start=a}bar)` now[]{ann-end=a}.\n",
        "[^a]: A.\n",
    ));
    assert!(codes(&doc).contains(&E_CODE), "{:?}", codes(&doc));
}

#[test]
fn an7_missing_and_orphan_notes() {
    let doc = analyse(&entry("[]{ann-start=a}x[]{ann-end=a}\n", "[^z]: Z.\n"));
    assert_eq!(codes(&doc), [E_NOTE_MISSING, E_NOTE_ORPHAN]);
}

#[test]
fn spec_1_5_note_grammar() {
    let doc = analyse(&entry(
        "[]{ann-start=a}x[]{ann-end=a}\n",
        "[^a]: A.\nstray\n[^a]: again\n",
    ));
    assert_eq!(codes(&doc), [E_NOTE_DUP, E_NOTE_SYNTAX]);
    let empty = analyse(&entry("[]{ann-start=a}x[]{ann-end=a}\n", "[^a]:\n"));
    assert_eq!(codes(&empty), [W_NOTE_EMPTY]);
    let img = analyse(&entry(
        "[]{ann-start=a}x[]{ann-end=a}\n",
        "[^a]: ![x](x.png)\n",
    ));
    assert_eq!(codes(&img), [E_NOTE_CONTENT]);
}

#[test]
fn tr6_block_anchor_names_the_outermost_block() {
    let doc = analyse(&entry(
        "[]{anchor-block=l}- one\n- two\n\n[]{anchor-block=h}## Head\n",
        "",
    ));
    assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
    let body = doc.part(PartName::Body).expect("body");
    let l = doc.anchors.get("l").expect("l");
    assert!(matches!(
        l.block,
        Some(BlockRef::Node(n)) if matches!(body.md.nodes[n].kind, NodeKind::List(None))
    ));
    let h = doc.anchors.get("h").expect("h");
    assert!(matches!(
        h.block,
        Some(BlockRef::Node(n)) if body.md.nodes[n].kind == NodeKind::Heading(2)
    ));
    let bad = analyse(&entry("Some []{anchor-block=x}text.\n", ""));
    assert_eq!(codes(&bad), [E_ANCHOR_BLOCK]);
}

#[test]
fn m9_budget_caps_annotations() {
    let mut body = String::new();
    let mut notes = String::new();
    for i in 0..=MAX_ANNOTATIONS {
        body.push_str(&format!("[]{{ann-start=a{i}}}x[]{{ann-end=a{i}}} "));
        notes.push_str(&format!("[^a{i}]: n\n"));
    }
    body.push('\n');
    let doc = analyse(&entry(&body, &notes));
    assert_eq!(codes(&doc), [E_BUDGET]);
}

#[test]
fn m9_budget_caps_nesting() {
    let body = format!("{}x\n", "> ".repeat(MAX_NESTING + 1));
    let doc = analyse(&entry(&body, ""));
    assert_eq!(codes(&doc), [E_BUDGET]);
    let ok = format!("{}x\n", "> ".repeat(MAX_NESTING));
    assert!(!analyse(&entry(&ok, "")).has_errors());
}

/// 04 M9, DEC-24 follow-up: a body whose tables could hold more than
/// `MAX_TABLE_CELLS` cells is `E-BUDGET`, unparsed; at the cap it parses.
/// A padded table of 64 columns: each line without pipes is a row.
#[test]
fn m9_budget_caps_table_cells() {
    assert_eq!(MAX_TABLE_CELLS, 1 << 18);
    let table = |lines: usize| {
        format!(
            "|{}\n|{}\n{}",
            "a|".repeat(64),
            "-|".repeat(64),
            "x\n".repeat(lines - 2)
        )
    };
    let at = analyse(&entry(&table(4096), ""));
    assert!(!at.has_errors(), "{:?}", at.diagnostics);
    let cells = at
        .part(PartName::Body)
        .expect("body")
        .md
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::TableCell)
        .count();
    assert_eq!(cells, 64 * 4095);
    let over = analyse(&entry(&table(4097), ""));
    assert_eq!(codes(&over), [E_BUDGET]);
    assert!(
        over.diagnostics[0].message.contains("262208 cells"),
        "{:?}",
        over.diagnostics
    );
    let body = over.part(PartName::Body).expect("body");
    assert!(
        body.md.nodes.is_empty() && body.md.atoms.is_empty(),
        "unparsed"
    );
    // content.annotated: the same.
    let parts = [("body".to_owned(), table(4097))];
    assert_eq!(codes(&analyse_parts(&parts, None)), [E_BUDGET]);
}

/// Inline elements nest at most `MAX_NESTING` deep (04 M9; phase 08
/// decision D): `*a *a … x**…`, one emphasis per level.
#[test]
fn m9_budget_caps_inline_nesting() {
    let nested = |levels: usize| format!("{}x{}", "*a ".repeat(levels), "*".repeat(levels));
    let ok = analyse(&entry(&format!("a {} b\n", nested(MAX_NESTING)), ""));
    assert!(!ok.has_errors(), "{:?}", ok.diagnostics);
    let deep = analyse(&entry(&format!("a {} b\n", nested(MAX_NESTING + 1)), ""));
    assert_eq!(codes(&deep), [E_BUDGET]);
}

/// 04 M9 (phase 08 security review, second pass): block starts are kept
/// only at the offsets asked for, so one block anchor in an entry of many
/// blocks holds one offset, and the anchor still names its block.
#[test]
fn m9_block_starts_only_at_wanted_offsets() {
    let body = format!("{}[]{{anchor-block=b}}last\n", "a\n\n".repeat(1000));
    let doc = analyse(&entry(&body, ""));
    assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
    let p = doc.part(PartName::Body).expect("body");
    let block = doc
        .anchors
        .get("b")
        .and_then(|a| a.block)
        .expect("block anchor");
    let at = p.block_start(block);
    let starts = p.block_starts(&BTreeSet::from([at]));
    assert_eq!(starts.len(), 1);
    assert_eq!(starts.get(&at).and_then(|v| v.first()), Some(&block));
    assert!(p.block_starts(&BTreeSet::new()).is_empty());
    assert_eq!(p.blocks_at(at).first(), Some(&block));
}

#[test]
fn m9_budget_caps_source_size() {
    let body = format!("{}\n", "x".repeat(MAX_SOURCE_BYTES));
    let doc = analyse(&entry(&body, ""));
    assert_eq!(codes(&doc), [E_BUDGET]);
    // At the cap: no budget error.
    let fixed = entry("", "").len() + 1;
    let at_cap = format!("{}\n", "x".repeat(MAX_SOURCE_BYTES - fixed));
    let src = entry(&at_cap, "");
    assert_eq!(src.len(), MAX_SOURCE_BYTES);
    assert!(!codes(&analyse(&src)).contains(&E_BUDGET));
    // Over the cap, the envelope is still checked (04 M12(a)).
    let unclosed = format!("::: title\nT\n:::\n::: body\n{body}");
    assert_eq!(codes(&analyse(&unclosed)), [E_BUDGET, E_ENV]);
}

#[test]
fn an12_segments_hold_exactly_each_span() {
    let doc = analyse(&entry(
        "Plain **bold []{ann-start=a}start** and []{ann-start=b}after[]{ann-end=a} end[]{ann-end=b}.\n",
        "[^a]: A.\n[^b]: B.\n",
    ));
    assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
    let body = doc.part(PartName::Body).expect("body");
    let segs = segments::build(body);
    let spans: Vec<(String, Range<usize>)> = doc
        .ann
        .iter()
        .map(|(k, s)| (k.clone(), s.gs..s.ge))
        .collect();
    assert!(segments::self_check(body, &segs, &spans).is_empty());
    // The bold element ends a segment even though the cover set doesn't
    // change (spec §3.1 well-formed nesting).
    let texts: Vec<String> = segs
        .iter()
        .map(|s| {
            let a = &body.md.atoms[s.atoms.start];
            let b = &body.md.atoms[s.atoms.end - 1];
            body.clean()[a.start..b.end].to_owned()
        })
        .collect();
    assert!(texts.contains(&"start".to_owned()), "{texts:?}");
}

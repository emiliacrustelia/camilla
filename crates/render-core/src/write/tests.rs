//! Canonical writer tests (spec §1.9, §4.7). The conformance suite checks
//! every case's canonical form; these cover Markdown the cases don't.

use super::*;
use crate::annotate::analyse;

const EX1: &str =
    include_str!("../../../../planning/design/annotation_ref/examples/ex1-on-margins.md");

fn entry(body: &str, notes: &str) -> String {
    let notes = if notes.is_empty() {
        String::new()
    } else {
        format!("::: notes\n{notes}:::\n")
    };
    format!("+++\nformat = \"blog-entry/1\"\n+++\n::: title\nT\n:::\n::: body\n{body}:::\n{notes}")
}

fn canon(src: &str) -> String {
    let doc = analyse(src);
    assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
    canonical(&doc).unwrap_or_else(|e| panic!("{e:?}"))
}

/// RT2: a canonical source writes back byte for byte.
fn fixed_point(src: &str) {
    assert_eq!(canon(src), src);
}

#[test]
fn rt2_worked_example_1_is_a_fixed_point() {
    fixed_point(EX1);
}

#[test]
fn rt2_lists_quotes_tables_and_code_are_fixed_points() {
    fixed_point(&entry(
        "- one\n- two\n  - nested\n\n1. a\n\n2. b\n\n   more\n\n> quoted\n>\n> > inner\n\n\
         | a | b |\n| :-- | --: |\n| c | d |\n\n- [x] done\n- [ ] todo\n\n---\n\n\
         ```sh\ncargo build\n```\n\n- ```\n  code in item\n  ```\n",
        "",
    ));
}

#[test]
fn rt2_inline_spellings_are_fixed_points() {
    fixed_point(&entry(
        "*em* **strong** ~~gone~~ [link](https://example.org \"T\") ![i](a.png) \
         `co``de` $x^2$ <b>raw</b> <https://example.org> hard\\\nbreak\n",
        "",
    ));
}

#[test]
fn an5_noncanonical_spellings_are_rewritten() {
    let src = entry("Some _em_ and __strong__.\n\n* a\n* b\n\nHead\n====\n", "");
    let want = entry("Some *em* and **strong**.\n\n- a\n- b\n\n# Head\n", "");
    assert_eq!(canon(&src), want);
}

#[test]
fn spec_1_9_minimal_escapes() {
    // Text that would be syntax gets a backslash; text that wouldn't, none.
    let minimal = entry(
        "2 * 3 and snake_case and $30 and C:\\Users and a \\*b* and \\[x](y) and # no\n\n\
         \\# heading-like\n\n1\\. not a list\n",
        "",
    );
    fixed_point(&minimal);
    let extra = entry(
        "2 \\* 3 and snake\\_case and $30 and C:\\Users and a \\*b\\* and \\[x](y) and \\# no\n\n\
         \\# heading-like\n\n1\\. not a list\n",
        "",
    );
    assert_eq!(canon(&extra), minimal);
}

#[test]
fn spec_1_9_markers_sit_inside_delimiters() {
    // As case v20.
    let src = entry(
        "Plain []{ann-start=a}**bold**[]{ann-end=a} text.\n",
        "[^a]: A.\n",
    );
    let want = entry(
        "Plain **[]{ann-start=a}bold[]{ann-end=a}** text.\n",
        "[^a]: A.\n",
    );
    assert_eq!(canon(&src), want);
}

#[test]
fn bold_italic_nesting_survives() {
    // An italic delimiter next to a `*` is spelled `_`.
    fixed_point(&entry("**_both_** and _**em strong**_.\n", ""));
    assert_eq!(
        canon(&entry("***em strong***.\n", "")),
        entry("_**em strong**_.\n", "")
    );
}

#[test]
fn rt1_model_round_trip_through_json() {
    let doc = analyse(EX1);
    let m = entry::from_doc(&doc);
    let json = serde_json::to_string(&m).expect("json");
    let back: Model = serde_json::from_str(&json).expect("parses");
    assert_eq!(back, m);
    assert_eq!(serialize(back).expect("writes"), EX1);
}

#[test]
fn an15_discontiguous_coverage_is_refused() {
    let doc = analyse(&entry(
        "[]{ann-start=a}one[]{ann-end=a} two three\n",
        "[^a]: A.\n",
    ));
    let mut m = entry::from_doc(&doc);
    let BlockKindJson::Paragraph { content } = &mut m.body[0].kind else {
        panic!("paragraph");
    };
    // Cover "one" and "three" but not " two ".
    let Inline::Text(t) = &mut content[1] else {
        panic!("text")
    };
    let rest = t.text.clone();
    t.text = " two ".to_owned();
    content.push(Inline::Text(entry::Text {
        text: rest.trim_start_matches(" two ").to_owned(),
        common: Common {
            ann: vec!["a".to_owned()].into(),
            ..Default::default()
        },
    }));
    let codes: Vec<String> = serialize(m)
        .expect_err("refused")
        .into_iter()
        .map(|d| d.code)
        .collect();
    assert_eq!(codes, [E_DISCONTIGUOUS]);
}

#[test]
fn a1_cross_part_coverage_is_refused() {
    let doc = analyse(&entry("[]{ann-start=a}one[]{ann-end=a}\n", "[^a]: A.\n"));
    let mut m = entry::from_doc(&doc);
    let Inline::Text(t) = &mut m.title[0] else {
        panic!("text")
    };
    t.common.ann = vec!["a".to_owned()].into();
    let codes: Vec<String> = serialize(m)
        .expect_err("refused")
        .into_iter()
        .map(|d| d.code)
        .collect();
    assert_eq!(codes, [E_CROSS_PART]);
}

/// 04 M9, DEC-24 follow-up: Save refuses a model whose body tables pass
/// the table-cell cap, before it parses the body back.
#[test]
fn m9_save_refuses_tables_over_the_cell_cap() {
    let doc = analyse(&entry("|a|\n|-|\n|x|\n", ""));
    let mut m = entry::from_doc(&doc);
    let BlockKindJson::Table { align, rows } = &mut m.body[0].kind else {
        panic!("a table: {:?}", m.body[0]);
    };
    let (cols, body_rows) = (1024, 256);
    let header = rows[0][0].clone();
    *align = vec![None; cols];
    *rows = std::iter::once(vec![header; cols])
        .chain(std::iter::repeat_n(vec![Vec::new(); cols], body_rows))
        .collect();
    assert!(cols * (body_rows + 1) > annotate::MAX_TABLE_CELLS);
    let ds = serialize(m).expect_err("refused");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, annotate::E_BUDGET, "{ds:?}");
}

#[test]
fn e_model_for_json_that_cannot_read_back() {
    let doc = analyse(&entry("x\n", ""));
    let mut m = entry::from_doc(&doc);
    m.body[0].kind = BlockKindJson::Heading {
        level: 9,
        content: vec![],
    };
    let codes: Vec<String> = serialize(m)
        .expect_err("refused")
        .into_iter()
        .map(|d| d.code)
        .collect();
    assert_eq!(codes, [E_MODEL]);
}

/// The model of `body`'s first block, as JSON.
fn first_block_json(body: &str) -> String {
    let doc = analyse(&entry(body, ""));
    assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
    let m = entry::from_doc(&doc);
    serde_json::to_string(&m.body[0]).expect("json")
}

// Regressions found by the T4.6 property test (`selfcheck`).

#[test]
fn spec_1_8_formula_tex_leaves_out_container_prefixes() {
    // Math is found in a paragraph's content, after block parsing: a
    // quote's `>` and an item's indent are not TeX.
    for (body, nested_tex) in [
        ("> $$\n> x\n> $$\n", "\"tex\":\"\\nx\\n\""),
        ("- $$\n  x\n  $$\n", "\"tex\":\"\\nx\\n\""),
        (
            "1. a\n   - > $$\n     > y\n     > $$\n",
            "\"tex\":\"\\ny\\n\"",
        ),
        ("> a $x$ and\n> $$\n> y\n> $$\n", "\"tex\":\"\\ny\\n\""),
    ] {
        assert!(first_block_json(body).contains(nested_tex), "{body:?}");
        fixed_point(&entry(body, ""));
    }
    // A lazy continuation line has no prefix to drop.
    assert_eq!(
        canon(&entry(">*$$\nx\n$$\n", "")),
        entry("> *$$\n> x\n> $$\n", "")
    );
}

#[test]
fn alt_text_code_and_raw_html_over_lines_leave_out_container_prefixes() {
    let json = first_block_json("> ![a\n> word](https://example.org)\n");
    assert!(json.contains("\"alt\":\"a\\nword\""), "{json}");
    let json = first_block_json("> `a\n> b`\n");
    assert!(json.contains("\"text\":\"a b\""), "{json}");
    let json = first_block_json("> <span\n> title=\"x\">t</span>\n");
    assert!(
        json.contains("\"raw\":\"<span\\ntitle=\\\"x\\\">\""),
        "{json}"
    );
    let json = first_block_json("- <div>\n  x\n  </div>\n");
    assert!(json.contains("\"raw\":\"<div>\\nx\\n</div>\""), "{json}");
    for body in [
        "> ![a\n> word](https://example.org)\n",
        "> <span\n> title=\"x\">t</span>\n",
        "- <div>\n  x\n  </div>\n",
    ] {
        fixed_point(&entry(body, ""));
    }
}

#[test]
fn a_lazy_line_keeps_a_setext_underline_inside_a_formula() {
    // `> ===` would end the paragraph as a setext underline, so the
    // formula's lines are written lazily, as in the source.
    fixed_point(&entry("> $a\n===\nb$\n", ""));
    fixed_point(&entry("- a $b\n===\nc$\n", ""));
}

#[test]
fn a_heading_with_a_line_feed_is_written_setext() {
    // Only a setext heading can hold a formula over lines or a hard break.
    fixed_point(&entry("$$\nx\n$$\n---\n", ""));
    fixed_point(&entry("a\\\nb\n===\n", ""));
    // A soft break in a heading is a space (docs/dev/entry-model.md).
    assert_eq!(canon(&entry("a\nb\n---\n", "")), entry("## a b\n", ""));
}

#[test]
fn a_rule_first_in_a_bullet_item_is_written_with_underscores() {
    // `- ---` is one thematic break, not an item holding one.
    assert_eq!(canon(&entry("* ---\n", "")), entry("- ___\n", ""));
    fixed_point(&entry("- ___\n", ""));
    fixed_point(&entry("- []{anchor-block=k}___\n", ""));
}

#[test]
fn a_backslash_before_a_line_feed_stays_escaped() {
    // Written as `\` and a line feed it would read as a hard break.
    let src = entry("\\\\\n*\n", "");
    fixed_point(&src);
    let json = first_block_json("\\\\\n*\n");
    assert!(!json.contains("hard_break"), "{json}");
}

#[test]
fn nested_elements_of_one_kind_count_once() {
    // As in the editor, whose mark sets hold each mark once.
    let json = first_block_json("*_a_* b\n");
    assert!(json.contains("\"marks\":[\"italic\"]"), "{json}");
    assert_eq!(canon(&entry("*_a_* b\n", "")), entry("*a* b\n", ""));
    fixed_point(&canon(&entry("~~**word*\u{a0}_**\u{a0}x\n", "")));
    fixed_point(&canon(&entry("**_*&#42;* _* \n", "")));
}

#[test]
fn a_hard_break_keeps_what_covers_either_of_its_atoms() {
    // The model has one item for the `\` and the line ending: an anchor
    // over the `\` alone is kept, and its markers enclose the whole break.
    let c = canon(&entry(
        "[]{ann-start=a}word[]{anchor-start=r}\\[]{anchor-end=r}[]{ann-end=a}\nnext\n",
        "[^a]: N.\n",
    ));
    assert_eq!(
        c,
        entry(
            "[]{ann-start=a}word[]{anchor-start=r}\\\n[]{ann-end=a}[]{anchor-end=r}next\n",
            "[^a]: N.\n"
        )
    );
    fixed_point(&c);
}

#[test]
fn spec_7_1_a_table_cell_is_not_a_block() {
    let doc = analyse(&entry(
        "| a | b |\n|---|---|\n| c | d |\n[]{anchor-block=k}x\n",
        "",
    ));
    assert!(
        doc.diagnostics
            .iter()
            .any(|d| d.code == annotate::E_ANCHOR_BLOCK),
        "{:?}",
        doc.diagnostics
    );
    fixed_point(&entry(
        "[]{anchor-block=k}| a | b |\n| --- | --- |\n| c | d |\n",
        "",
    ));
}

#[test]
fn three_lists_in_a_row_alternate_their_markers() {
    let c = canon(&entry("- a\n* b\n- c\n\n1. d\n2) e\n3. f\n", ""));
    assert_eq!(c, entry("- a\n\n* b\n\n- c\n\n1. d\n\n2) e\n\n3. f\n", ""));
    fixed_point(&c);
}

#[test]
fn a_rule_under_a_paragraph_in_a_tight_item_is_written_with_underscores() {
    let c = canon(&entry("- a\n  - - -\n", ""));
    assert_eq!(c, entry("- a\n  ___\n", ""));
    fixed_point(&c);
}

#[test]
fn a_heading_with_a_line_feed_in_alt_html_or_a_title_is_written_setext() {
    for body in [
        "![a\nb](https://example.org)\n---\n",
        "<span\nclass=\"x\">a</span>\n---\n",
        "[a](https://example.org \"t\nu\")\n---\n",
    ] {
        let c = canon(&entry(body, ""));
        assert!(c.contains("\n---\n"), "{c}");
        fixed_point(&c);
    }
}

#[test]
fn an_empty_link_leaves_no_paragraph() {
    // `[](…)` has no atoms; a paragraph of only that has nothing to write.
    let c = canon(&entry(
        "[](https://example.org)\n\nx [](u) y\n\n- [](u)\n\n- [](u)\n",
        "",
    ));
    assert_eq!(c, entry("x  y\n\n-\n-\n", ""));
    fixed_point(&c);
}

#[test]
fn serialize_leaves_out_the_editors_empty_paragraphs() {
    let src = entry("a\n", "");
    let mut model = entry::from_doc(&analyse(&src));
    let empty = Block {
        kind: BlockKindJson::Paragraph {
            content: Vec::new(),
        },
        anchor_block: None,
    };
    model.body.insert(0, empty.clone());
    model.body.push(empty);
    assert_eq!(serialize(model).as_deref(), Ok(src.as_str()));
}

#[test]
fn an_info_string_with_a_backtick_takes_a_tilde_fence() {
    let c = canon(&entry("~~~~```\nx\n~~~~\n", ""));
    assert_eq!(c, entry("~~~```\nx\n~~~\n", ""));
    fixed_point(&c);
}

#[test]
fn spec_1_8_a_closing_dollar_at_a_quote_line_start_follows_the_bare_marker() {
    let c = canon(&entry("> $a\n>$ b\n", ""));
    assert_eq!(c, entry("> $a\n>$ b\n", ""));
    let c = canon(&entry("> $*| a | b |\n|---|---|\n| c | d |\n>$x^2$\n", ""));
    fixed_point(&c);
}

#[test]
fn spec_7_1_a_list_item_is_not_a_block() {
    // As the reference checker: an item's start is no block's start unless
    // the list starts there.
    for body in [
        "- a\n[]{anchor-block=k}- b\n",
        "- []{anchor-block=k}a\n- b\n",
    ] {
        let doc = analyse(&entry(body, ""));
        assert!(
            doc.diagnostics
                .iter()
                .any(|d| d.code == annotate::E_ANCHOR_BLOCK),
            "{body:?}: {:?}",
            doc.diagnostics
        );
    }
    fixed_point(&entry("[]{anchor-block=k}- a\n- b\n", ""));
}

#[test]
fn a_backtick_in_alt_text_takes_longer_code_span_fences() {
    // The escapes start over with the longer fence: the `*` needs none.
    let c = canon(&entry("\\*![`](https://example.org)``word``\n", ""));
    assert_eq!(c, entry("*![`](https://example.org)``word``\n", ""));
    fixed_point(&c);
}

#[test]
fn a_list_first_in_a_dash_item_starts_with_a_star() {
    let c = canon(&entry("word\n- - *\n", ""));
    assert_eq!(c, entry("word\n\n- * -\n", ""));
    fixed_point(&c);
    fixed_point(&canon(&entry("- - a\n  * b\n  - c\n", "")));
}

#[test]
fn blocks_that_would_run_on_keep_a_blank_line_in_a_tight_item() {
    for body in [
        "- > a\n\n  > b\n",
        "- | a |\n  |---|\n\n  | b |\n  |---|\n",
        "- <div>\n\n  > b\n",
        "- a\n  <!-- c -->\n  > b\n",
    ] {
        let c = canon(&entry(body, ""));
        fixed_point(&c);
        let model = |s: &str| entry::from_doc(&analyse(s)).body;
        assert_eq!(model(&c), model(&entry(body, "")), "{body:?}");
    }
}

#[test]
fn an_info_string_keeps_its_escapes() {
    for body in ["```\\\\*word\n```\n", "```a&amp;b\n```\n"] {
        let src = entry(body, "");
        let c = canon(&src);
        fixed_point(&c);
        let model = |s: &str| entry::from_doc(&analyse(s)).body;
        assert_eq!(model(&c), model(&src), "{c}");
    }
}

#[test]
fn a_formula_over_lazy_lines_stays_lazy_when_a_table_forms_first() {
    let src = entry(
        "> [# _~~$__*\\| a | b |\n|---|---|\n| c | d |\nword**$x^2$wordword[`*_\n",
        "",
    );
    let c = canon(&src);
    fixed_point(&c);
    let model = |s: &str| entry::from_doc(&analyse(s)).body;
    assert_eq!(model(&c), model(&src), "{c}");
}

#[test]
fn longer_code_span_fences_start_the_escapes_over() {
    let src = entry(
        "*word![`word](https://example.org)``*word*word$$word$``\\**[*word``\n",
        "",
    );
    let c = canon(&src);
    fixed_point(&c);
    assert!(!c.contains("&#119;"), "{c}");
    let model = |s: &str| entry::from_doc(&analyse(s)).body;
    assert_eq!(model(&c), model(&src), "{c}");
}

#[test]
fn a_line_ending_pulldown_cmark_leaves_in_text_is_a_line_break() {
    // After a `\`, a hard break, as CommonMark reads it.
    let json = first_block_json("[*\\\n](https://example.org)\n");
    assert!(json.contains("hard_break"), "{json}");
    for body in [
        "[*\\\n](https://example.org)\n",
        "[*\\\n](https://example.org)\\\n---\n**w\n",
        "[***_*  \n](https://example.org)word\n",
    ] {
        let src = entry(body, "");
        let c = canon(&src);
        fixed_point(&c);
        let model = |s: &str| entry::from_doc(&analyse(s)).body;
        assert_eq!(model(&c), model(&src), "{c}");
    }
}

#[test]
fn an_italic_next_to_a_literal_underscore_keeps_its_stars() {
    let src = entry("**word![`](https://example.org)```\n*  \n_* \n", "");
    let c = canon(&src);
    fixed_point(&c);
    let model = |s: &str| entry::from_doc(&analyse(s)).body;
    assert_eq!(model(&c), model(&src), "{c}");
}

#[test]
fn s13_a_backtick_in_a_formula_keeps_a_fence_line_a_paragraph() {
    // Unmasked, `$`$` puts a backtick in the info string, so the line is no
    // fence; the masked pass must read it the same way.
    let src = entry(">```$`$word\\\nwordword\n", "");
    let json = first_block_json(">```$`$word\\\nwordword\n");
    assert!(json.contains("```"), "{json}");
    let c = canon(&src);
    fixed_point(&c);
}

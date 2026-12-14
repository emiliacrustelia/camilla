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
    assert_eq!(serialize(&back).expect("writes"), EX1);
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
            ann: vec!["a".to_owned()],
            ..Default::default()
        },
    }));
    let codes: Vec<String> = serialize(&m)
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
    t.common.ann = vec!["a".to_owned()];
    let codes: Vec<String> = serialize(&m)
        .expect_err("refused")
        .into_iter()
        .map(|d| d.code)
        .collect();
    assert_eq!(codes, [E_CROSS_PART]);
}

#[test]
fn e_model_for_json_that_cannot_read_back() {
    let doc = analyse(&entry("x\n", ""));
    let mut m = entry::from_doc(&doc);
    m.body[0].kind = BlockKindJson::Heading {
        level: 9,
        content: vec![],
    };
    let codes: Vec<String> = serialize(&m)
        .expect_err("refused")
        .into_iter()
        .map(|d| d.code)
        .collect();
    assert_eq!(codes, [E_MODEL]);
}

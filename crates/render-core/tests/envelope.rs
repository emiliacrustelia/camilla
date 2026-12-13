#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The L1 envelope (spec §1.3, §1.10; DEC-20 D2, D7): the conformance
//! cases read from `planning/design/annotation_ref/cases/` at test time, and
//! the edge cases of phase 06 task 2.

use std::collections::BTreeSet;
use std::path::Path;

use render_core::envelope::{PartName, parse};
use render_core::json::header_json;
use render_core::{ByteRange, Origin};
use serde_json::Value;

/// Reads a `.case` file as `annref.py read_case` does: the `source` and
/// `expect` sections, trailing empty lines removed, each ending in `\n`.
fn case(name: &str) -> (String, Value) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../planning/design/annotation_ref/cases")
        .join(format!("{name}.case"));
    let raw = std::fs::read_to_string(&path).unwrap();
    let mut sections: Vec<(String, Vec<&str>)> = Vec::new();
    for line in raw.split('\n') {
        if let Some(sec) = line.strip_prefix("----- ") {
            sections.push((sec.to_owned(), Vec::new()));
        } else if let Some((_, lines)) = sections.last_mut() {
            lines.push(line);
        }
    }
    let text = |want: &str| {
        let (_, lines) = sections.iter().find(|(k, _)| k == want).unwrap();
        let mut lines = lines.clone();
        while lines.last() == Some(&"") {
            lines.pop();
        }
        lines.join("\n") + "\n"
    };
    (
        text("source"),
        serde_json::from_str(&text("expect")).unwrap(),
    )
}

fn codes(src: &str) -> Vec<String> {
    parse(src)
        .diagnostics
        .iter()
        .map(|d| d.code.clone())
        .collect()
}

/// The checker's error codes that L1 owns.
fn expected_envelope_errors(expect: &Value) -> BTreeSet<String> {
    expect["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap().to_owned())
        .filter(|c| c == "E-ENV" || c == "E-HEADER-TYPE")
        .collect()
}

#[test]
fn case_e17_missing_body() {
    let (src, expect) = case("e17_missing_body");
    let got: BTreeSet<String> = codes(&src).into_iter().collect();
    assert_eq!(got, expected_envelope_errors(&expect));
    let env = parse(&src);
    assert!(
        env.diagnostics
            .iter()
            .all(|d| d.origin == Origin::RenderCore)
    );
}

#[test]
fn case_e19_parts_out_of_order() {
    let (src, expect) = case("e19_parts_out_of_order");
    // E-ENV stops at the first envelope error.
    assert_eq!(codes(&src), ["E-ENV"]);
    assert_eq!(
        codes(&src).into_iter().collect::<BTreeSet<_>>(),
        expected_envelope_errors(&expect)
    );
}

#[test]
fn case_e24_front_matter_not_toml() {
    let (src, expect) = case("e24_front_matter_not_toml");
    assert_eq!(codes(&src), ["E-ENV"]);
    assert_eq!(
        codes(&src).into_iter().collect::<BTreeSet<_>>(),
        expected_envelope_errors(&expect)
    );
    // No part reported, so the range counts from the file start: the
    // front matter's content.
    let env = parse(&src);
    let d = &env.diagnostics[0];
    assert_eq!(d.part, None);
    assert_eq!(d.range, ByteRange::new(4, 26).ok());
    assert_eq!(&src[4..26], "format = blog-entry/1\n");
}

#[test]
fn case_v26_meta_from_front_matter_envelope() {
    let (src, expect) = case("v26_meta_from_front_matter");
    assert_eq!(expect["valid"], true);
    let env = parse(&src);
    assert!(env.diagnostics.is_empty(), "{:?}", env.diagnostics);
    let names: Vec<PartName> = env.parts.iter().map(|p| p.name).collect();
    assert_eq!(
        names,
        [
            PartName::Title,
            PartName::Subtitle,
            PartName::Body,
            PartName::Notes
        ]
    );
    let h = header_json(env.header.as_ref().unwrap());
    let meta = &expect["meta"];
    assert_eq!(h["description"], meta["description"]);
    assert_eq!(h["image"], meta["image"]);
    assert_eq!(h["image_alt"], meta["image_alt"]);
    assert_eq!(h["date"], meta["published"]);
    assert_eq!(h["updated"], meta["modified"]);
    assert_eq!(
        env.front_matter.as_deref().map(|f| f.lines().next()),
        Some(Some("format = \"blog-entry/1\""))
    );
}

#[test]
fn case_v27_meta_body_fallback_envelope() {
    let (src, expect) = case("v27_meta_body_fallback");
    assert_eq!(expect["valid"], true);
    let env = parse(&src);
    assert!(env.diagnostics.is_empty(), "{:?}", env.diagnostics);
    assert!(env.part(PartName::Subtitle).is_none());
    assert_eq!(
        env.part(PartName::Title).map(|p| p.text.as_str()),
        Some("No subtitle\n")
    );
    let h = header_json(env.header.as_ref().unwrap());
    assert_eq!(h.get("description"), None);
    assert_eq!(h["format"], "blog-entry/1");
}

#[test]
fn spec_1_3_bom_is_dropped_once() {
    let src = "\u{feff}::: title\nT\n:::\n::: body\nB\n:::\n";
    let env = parse(src);
    assert!(env.diagnostics.is_empty(), "{:?}", env.diagnostics);
    assert_eq!(env.part(PartName::Title).unwrap().stored_start(), 13);
    // A second BOM is content, not a fence.
    assert_eq!(codes(&format!("\u{feff}{src}")), ["E-ENV"]);
}

#[test]
fn spec_1_3_crlf_is_normalised_and_ranges_are_stored_bytes() {
    let src = "::: title\r\nT\r\n:::\r\n::: body\r\nab\r\ncd\r\n:::\r\n";
    let env = parse(src);
    assert!(env.diagnostics.is_empty(), "{:?}", env.diagnostics);
    let body = env.part(PartName::Body).unwrap();
    assert_eq!(body.text, "ab\ncd\n");
    assert_eq!(body.stored_start(), 29);
    // `c` is clean offset 3 and stored offset 4 in the part (after `\r\n`).
    assert_eq!(body.stored_offset(3), 33);
    assert_eq!(body.stored_range(3, 5), ByteRange::new(4, 6).ok());
    assert_eq!(&src[33..35], "cd");

    // An unclosed part in a CRLF file: the range is the fence line.
    let src = "::: title\r\nT\r\n:::\r\n::: body\r\nB\r\n";
    let env = parse(src);
    assert_eq!(env.diagnostics.len(), 1);
    let r = env.diagnostics[0].range.unwrap();
    assert_eq!(&src[r.start() as usize..r.end() as usize], "::: body");
}

#[test]
fn spec_1_3_unclosed_part() {
    let src = "::: title\nT\n:::\n::: body\nB\n";
    let env = parse(src);
    assert_eq!(codes(src), ["E-ENV"]);
    assert_eq!(env.diagnostics[0].range, ByteRange::new(16, 24).ok());
}

#[test]
fn spec_1_10_escaped_fence_is_unescaped_once() {
    let src = "::: title\nT\n:::\n::: body\n\\:::\n\\\\::: x\n:::\n";
    let env = parse(src);
    assert!(env.diagnostics.is_empty(), "{:?}", env.diagnostics);
    let body = env.part(PartName::Body).unwrap();
    assert_eq!(body.text, ":::\n\\::: x\n");
    // Clean offset 0 is the first `:` after the dropped backslash.
    assert_eq!(body.stored_offset(0), body.stored_start() + 1);
    // The second line: clean 4, stored 5 + 1 dropped.
    assert_eq!(body.stored_offset(4), body.stored_start() + 6);
    assert_eq!(&src[body.stored_offset(4)..], "\\::: x\n:::\n");
}

#[test]
fn spec_1_3_empty_subtitle_is_absent() {
    for sub in ["", "  \n", "\n\n"] {
        let src = format!("::: title\nT\n:::\n::: subtitle\n{sub}:::\n::: body\nB\n:::\n");
        let env = parse(&src);
        assert!(env.diagnostics.is_empty(), "{sub:?}: {:?}", env.diagnostics);
        assert!(env.part(PartName::Subtitle).is_none(), "{sub:?}");
    }
}

#[test]
fn spec_1_3_unknown_part_is_e_env() {
    let src = "::: title\nT\n:::\n::: sidebar\nx\n:::\n::: body\nB\n:::\n";
    assert_eq!(codes(src), ["E-ENV"]);
    // Fences are exact: two spaces is not a fence.
    let src = "::: title\nT\n:::\n:::  body\nB\n:::\n";
    assert!(codes(src).iter().all(|c| c == "E-ENV"));
}

#[test]
fn spec_1_3_front_matter_fence_inside_a_part_is_content() {
    let src = "::: title\nT\n:::\n::: body\n+++\nx = 1\n+++\n:::\n";
    let env = parse(src);
    assert!(env.diagnostics.is_empty(), "{:?}", env.diagnostics);
    assert_eq!(env.front_matter, None);
    assert_eq!(env.part(PartName::Body).unwrap().text, "+++\nx = 1\n+++\n");
}

#[test]
fn spec_1_3_missing_title_and_body_are_both_reported() {
    let src = "+++\nformat = \"x/1\"\n+++\n";
    assert_eq!(src.len(), 23);
    let env = parse(src);
    assert_eq!(codes(src), ["E-ENV", "E-ENV"]);
    // Empty ranges at the insertion point: after the front matter.
    for d in &env.diagnostics {
        assert_eq!(d.range, ByteRange::new(23, 23).ok());
    }
    let src = "::: subtitle\nS\n:::\n";
    assert_eq!(codes(src), ["E-ENV", "E-ENV"]);
}

#[test]
fn a7_header_type_errors_come_from_the_header() {
    let src = "+++\ndraft = \"yes\"\n+++\n::: title\nT\n:::\n::: body\nB\n:::\n";
    let env = parse(src);
    assert_eq!(codes(src), ["E-HEADER-TYPE"]);
    assert_eq!(env.diagnostics[0].origin, Origin::RenderCore);
}

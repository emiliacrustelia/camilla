#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Conformance of the atoms with the reference checker (spec §5.8, S13):
//! the clean text of every case and example span part, and the §1.8 edge
//! cases, with the oracle's atoms as `annref.py` computes them.
//!
//! The corpus is generated, not committed: run the S13 tools first
//! (`spikes/01-wasm/parsers/tools/oracle_atoms.py` and
//! `oracle_body_atoms.py`, see `planning/spikes/S13-markdown-parser.md`
//! Method step 1), then `cargo test -p render-core -- --ignored`.

use std::path::{Path, PathBuf};

use render_core::Profile;
use render_core::markdown::{AtomKind, parse};

fn corpus(dir: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spikes/01-wasm/parsers/corpus")
        .join(dir)
}

fn oracle_kind(kind: AtomKind) -> &'static str {
    match kind {
        AtomKind::Char | AtomKind::Escape | AtomKind::Entity => "text",
        AtomKind::SoftBreak => "soft",
        AtomKind::InlineMath => "math",
        AtomKind::DisplayMath => "mathd",
        AtomKind::CodeSpan => "code",
        AtomKind::CodeBlock => "codeblock",
        AtomKind::Image => "image",
        AtomKind::Cite => "cite",
        AtomKind::Embed => "embed",
        AtomKind::InlineHtml | AtomKind::Autolink | AtomKind::HtmlBlock => "html",
        AtomKind::ThematicBreak => "rule",
    }
}

fn check_dir(dir: &str, skip: &[&str]) -> (usize, Vec<String>) {
    let mut fails = Vec::new();
    let mut n = 0;
    let mut files: Vec<_> = std::fs::read_dir(corpus(dir))
        .expect("corpus missing: run the S13 oracle tools first")
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .collect();
    files.sort();
    for md in files {
        let name = md.file_stem().unwrap().to_string_lossy().into_owned();
        if skip.iter().any(|s| name.starts_with(s)) {
            continue;
        }
        let text = std::fs::read_to_string(&md).unwrap();
        let want = std::fs::read_to_string(md.with_extension("atoms")).unwrap();
        let profile = if name.ends_with(".title") || name.ends_with(".subtitle") {
            Profile::Inline
        } else {
            Profile::Block
        };
        let got: String = parse(&text, profile)
            .atoms
            .iter()
            .map(|a| format!("{} {} {}\n", oracle_kind(a.kind), a.start, a.end))
            .collect();
        n += 1;
        if got != want {
            fails.push(format!("{name}:\n{text}\n--- want\n{want}--- got\n{got}"));
        }
    }
    (n, fails)
}

#[test]
#[ignore = "needs the S13 oracle corpus (generated, not committed)"]
fn s13_case_parts_match_the_oracle() {
    let (n, fails) = check_dir("oracle", &[]);
    assert!(n > 100, "only {n} parts");
    assert!(
        fails.is_empty(),
        "{} of {n} differ:\n{}",
        fails.len(),
        fails.join("\n")
    );
}

#[test]
#[ignore = "needs the S13 oracle corpus (generated, not committed)"]
fn s13_math_edge_cases_match_the_oracle() {
    // m28 (table), m32 (block quote), m33 (list item) are outside the
    // oracle's Markdown subset (S13 results table).
    let (n, fails) = check_dir("math", &["m28", "m32", "m33"]);
    assert!(n > 30, "only {n} cases");
    assert!(
        fails.is_empty(),
        "{} of {n} differ:\n{}",
        fails.len(),
        fails.join("\n")
    );
}

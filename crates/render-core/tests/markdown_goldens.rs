#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Markdown beyond the reference checker's subset (spec §5.7): lists, block
//! quotes, tables, setext headings, indented code, rules and HTML blocks,
//! with annotations and anchors that cross list items and quote blocks
//! (phase 08 task 10).
//!
//! Each `tests/golden/markdown/NAME.in.md` is an entry. Its goldens are the
//! rendered article (`NAME.out.html`), the canonical form (`NAME.out.md`)
//! and `parse-entry`'s result (`NAME.out.json`). `UPDATE_GOLDEN=1` rewrites
//! them; review the diff. Every case must also keep RT2 and RT3 (spec §4.7)
//! exactly: its canonical form is a fixed point, and reads and renders as
//! the source does.

use std::path::{Path, PathBuf};

use render_core::{annotate, editor, entry, write};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/markdown")
}

fn cases() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_string_lossy().ends_with(".in.md"))
        .collect();
    v.sort();
    v
}

fn main_html(src: &str) -> String {
    let out = editor::preview(src, render_core::CitationStyle::Chicago)
        .unwrap_or_else(|e| panic!("preview: {e:?}"));
    out.page.expect("a page").main
}

fn model(src: &str) -> String {
    let doc = annotate::analyse(src);
    assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
    serde_json::to_string(&entry::from_doc(&doc)).unwrap()
}

/// Spec §5.7: the goldens match, and RT2 and RT3 hold.
#[test]
fn spec_5_7_markdown_goldens() {
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    let mut failures = Vec::new();
    let all = cases();
    assert!(all.len() >= 6, "the golden cases are missing");
    for case in &all {
        let name = case
            .file_name()
            .unwrap()
            .to_string_lossy()
            .replace(".in.md", "");
        let src = std::fs::read_to_string(case).unwrap();
        let html = main_html(&src);
        let canonical = write::canonical(&annotate::analyse(&src))
            .unwrap_or_else(|e| panic!("{name}: can't be written: {e:?}"));
        let parsed = editor::parse_entry(&src).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let parsed: serde_json::Value = serde_json::from_str(&parsed).unwrap();
        let json = format!("{}\n", serde_json::to_string_pretty(&parsed).unwrap());

        // RT2: the canonical form writes itself.
        let again = write::canonical(&annotate::analyse(&canonical)).unwrap();
        if again != canonical {
            failures.push(format!(
                "{name}: RT2: the canonical form isn't a fixed point"
            ));
        }
        // RT3: it reads as the same model and renders the same.
        if model(&canonical) != model(&src) {
            failures.push(format!("{name}: RT3: the canonical form reads differently"));
        }
        if main_html(&canonical) != html {
            failures.push(format!(
                "{name}: RT3: the canonical form renders differently"
            ));
        }

        for (ext, text) in [
            ("out.html", &html),
            ("out.md", &canonical),
            ("out.json", &json),
        ] {
            let path = dir().join(format!("{name}.{ext}"));
            if update {
                std::fs::write(&path, text).unwrap();
                continue;
            }
            match std::fs::read_to_string(&path) {
                Ok(want) if &want == text => {}
                Ok(_) => failures.push(format!("{name}.{ext} differs:\n{text}")),
                Err(e) => failures.push(format!(
                    "{name}.{ext}: {e}; write it with UPDATE_GOLDEN=1 and review it"
                )),
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

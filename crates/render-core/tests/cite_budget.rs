//! Budget measurement for citations (phase 10 plan D7; 04 M9): an entry
//! whose `references` part is near the 1 MiB source cap, every item cited
//! once, many items sharing an author and a year (so APA disambiguates
//! with year suffixes), rendered natively in APA and in Chicago. It
//! reports timings. Since the measurement, an entry with more than
//! `MAX_REFERENCES` (250) references is E-BUDGET before the CSL engine
//! runs (the user's decision, 2026-12-15), so larger sizes check that
//! refusal, and the `Engine::format` line times the engine alone. Run it
//! in release:
//!
//! ```sh
//! cargo test -p render-core --release --test cite_budget -- --ignored --nocapture
//! ```

use std::fmt::Write as _;
use std::time::Instant;

use render_core::CitationStyle;
use render_core::annotate::MAX_SOURCE_BYTES;
use render_core::cite::{Cite, MAX_REFERENCES, References};
use render_core::editor;

/// The `references` part of an [`entry`].
fn refs_part(src: &str) -> &str {
    src.split("::: references\n")
        .nth(1)
        .and_then(|r| r.strip_suffix(":::\n"))
        .unwrap_or_default()
}

/// An entry with `n` items: 50 family names, 8 years, so about n / 400
/// items share each author and year.
fn entry(n: usize) -> String {
    let mut body = String::new();
    let mut refs = String::new();
    for i in 0..n {
        let _ = write!(body, "![](cite:k{i}) x ");
        let _ = write!(
            refs,
            "[k{i}]\ntype=\"book\"\ntitle=\"T{i}\"\nauthor=[{{family=\"F{}\"}}]\n\
             issued={{date-parts=[[{}]]}}\n",
            i % 50,
            2000 + i % 8
        );
    }
    format!(
        "+++\nformat = \"blog-entry/1\"\n+++\n::: title\nBudget\n:::\n::: body\n{body}\n:::\n\
         ::: references\n{refs}:::\n"
    )
}

#[test]
#[ignore = "a measurement, run in release with --ignored --nocapture"]
fn d7_references_near_the_source_cap() {
    // Load the styles and locales first, so they aren't in the timings.
    let warm = Instant::now();
    let _ = render_core::cite::engine();
    println!("engine load: {:?}", warm.elapsed());
    // `CITE_BUDGET_SIZES=1000,2000` measures other sizes.
    let sizes: Vec<usize> = std::env::var("CITE_BUDGET_SIZES")
        .ok()
        .map(|v| v.split(',').filter_map(|n| n.trim().parse().ok()).collect())
        .unwrap_or_else(|| vec![5_000, 10_000]);
    for n in sizes {
        let src = entry(n);
        assert!(
            src.len() <= MAX_SOURCE_BYTES,
            "{n} items: {} bytes",
            src.len()
        );
        for style in [CitationStyle::Apa, CitationStyle::Chicago] {
            let t = Instant::now();
            let out = editor::preview(&src, style);
            let took = t.elapsed();
            let main = out
                .as_ref()
                .ok()
                .and_then(|o| o.page.as_ref())
                .map_or(0, |p| p.main.len());
            println!(
                "{n} items, {} source bytes, {style:?}: {took:?}, {main} article bytes, {}",
                src.len(),
                if out.is_ok() { "ok" } else { "refused" }
            );
            if n > MAX_REFERENCES {
                let codes: Vec<String> = out
                    .err()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|d| d.code)
                    .collect();
                assert!(codes.iter().any(|c| c == "E-BUDGET"), "{codes:?}");
            } else {
                assert!(
                    out.is_ok(),
                    "{:?}",
                    out.err().map(|d| d.into_iter().take(3).collect::<Vec<_>>())
                );
            }
            // The CSL engine's share: the same clusters and bibliography
            // through `Engine::format` alone (Chicago: one per b-number).
            let refs = refs_part(&src);
            let (refs, _) = References::from_toml(refs);
            let keys: Vec<String> = (0..n).map(|i| format!("k{i}")).collect();
            let clusters: Vec<Vec<Cite<'_>>> = keys
                .iter()
                .map(|k| {
                    vec![Cite {
                        key: k,
                        locator: "",
                    }]
                })
                .collect();
            let t = Instant::now();
            let f = render_core::cite::engine().format(style, &refs, &clusters);
            println!("  Engine::format alone: {:?}", t.elapsed());
            assert!(f.is_ok());
        }
    }
}

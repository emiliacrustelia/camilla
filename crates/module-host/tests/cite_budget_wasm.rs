//! Citation cost in render-core.wasm (04 M9; phase 10 plan D7): one
//! `content.annotated` call on an entry that cites every one of `n`
//! references, timed in wasmtime under the largest deadline a manifest may
//! set. A measurement, not a check: run it with
//!
//! cargo test -p module-host --release --test cite_budget_wasm -- --ignored --nocapture
//!
//! after `cargo xtask build-wasm`. `CITE_BUDGET_SIZES=100,200` measures
//! other sizes. Without a site config the style is Chicago, the slower one
//! natively (`crates/render-core/tests/cite_budget.rs`).
//!
//! Measured on an Apple M2 Max before the cap (2026-12-15), Chicago:
//! 100 references 0.3 s, 250 0.9 s, 500 1.4–1.8 s, 1,000 2.8–3.6 s,
//! 2,000 7.7 s; about 3 ms a reference whether or not authors collide.
//! The user then capped an entry at `MAX_REFERENCES` (250), so 251 now
//! ends in E-BUDGET before the CSL engine runs.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod common;

use std::fmt::Write as _;
use std::time::Instant;

use module_host::HostEngine;
use module_host::limits::MAX_DEADLINE_MS;
use module_host::rc::{RenderCoreHost, TrapKind};

/// The parts of an entry with `n` references, all cited: 50 family names
/// and 8 years, as in render-core's native measurement; with
/// `CITE_BUDGET_DISTINCT=1`, every author differs, so nothing needs
/// disambiguating.
fn parts(n: usize) -> Vec<(String, String)> {
    let distinct = std::env::var("CITE_BUDGET_DISTINCT").is_ok_and(|v| v == "1");
    let authors = if distinct { n.max(1) } else { 50 };
    let mut body = String::new();
    let mut refs = String::new();
    for i in 0..n {
        let _ = write!(body, "![](cite:k{i}) x ");
        let _ = write!(
            refs,
            "[k{i}]\ntype=\"book\"\ntitle=\"T{i}\"\nauthor=[{{family=\"F{}\"}}]\n\
             issued={{date-parts=[[{}]]}}\n",
            i % authors,
            2000 + i % 8
        );
    }
    vec![
        ("title".to_owned(), "Budget".to_owned()),
        ("body".to_owned(), body),
        ("references".to_owned(), refs),
    ]
}

#[test]
#[ignore = "a measurement, run in release with --ignored --nocapture"]
fn d7_citations_in_wasm() {
    let engine = HostEngine::new().unwrap();
    let component = common::render_core_component(&engine);
    let sizes: Vec<usize> = std::env::var("CITE_BUDGET_SIZES")
        .ok()
        .map(|v| v.split(',').filter_map(|n| n.trim().parse().ok()).collect())
        .unwrap_or_else(|| vec![1, 100, 250, 251]);
    for n in sizes {
        // A fresh instance each time, so the first call includes loading
        // the styles and locales, as a new render-core instance would.
        let mut rc = RenderCoreHost::new(&engine, &component).unwrap();
        let parts = parts(n);
        let bytes: usize = parts.iter().map(|(_, s)| s.len()).sum();
        for run in ["first", "second"] {
            rc.start_top_level(MAX_DEADLINE_MS);
            let t = Instant::now();
            let r = rc.invoke(|b, s| b.site_module_content().call_annotated(s, &parts, None));
            let ms = t.elapsed().as_millis();
            let how = match r {
                Ok(Ok(_)) => "ok".to_owned(),
                Ok(Err(ds)) => format!(
                    "refused {:?}",
                    ds.into_iter().map(|d| d.code).collect::<Vec<_>>()
                ),
                Err(t) if t.kind == TrapKind::Deadline => t.diagnostic.code.clone(),
                Err(t) => format!("trap {}", t.diagnostic.code),
            };
            println!("{n:>6} items {bytes:>8} bytes {run:6} {ms:>6} ms {how}");
        }
    }
}

/// An entry source with these parts (empty ones left out).
fn source(body: &str, refs: &str, excerpts: &str) -> String {
    let mut s = format!(
        "+++\nid = \"d0\"\nmodule = \"t.echo@0\"\n+++\n::: title\nT\n:::\n::: body\n{body}\n:::\n"
    );
    if !refs.is_empty() {
        let _ = write!(s, "::: references\n{refs}:::\n");
    }
    if !excerpts.is_empty() {
        let _ = write!(s, "::: excerpts\n{excerpts}:::\n");
    }
    s
}

fn book(key: &str, family: &str, given: &str, year: Option<u32>) -> String {
    let issued = year.map_or(String::new(), |y| {
        format!("issued={{date-parts=[[{y}]]}}\n")
    });
    format!(
        "[{key}]\ntype=\"book\"\ntitle=\"T {key}\"\nauthor=[{{family=\"{family}\", given=\"{given}\"}}]\n{issued}"
    )
}

fn capture(id: &str, words: usize) -> String {
    format!(
        "[{id}]\nref = \"src\"\nsource = \"https://example.org/essay\"\n\
         captured = 2026-12-10T14:03:00Z\nhtml = '''<p>{}is where readers think.</p>'''\n\n\
         [{id}.selector.quote]\nexact = \"is where readers think\"\n\n",
        "word ".repeat(words)
    )
}

/// The patterns the phase 10 security review named (04 M9): many
/// citations (one cluster each), long APA groups, the APA fallback run at
/// the reference cap, and excerpts. Each runs `snapshot.load` (the index),
/// then `render-preview` and `content.annotated` with the site loaded
/// (APA, the fixture config), then `content.annotated` in a fresh instance
/// with no site (Chicago), all at the largest deadline.
/// `CITE_REVIEW_FILTER` keeps the patterns whose name contains it.
///
/// Measured 2026-12-15 (release host, Apple silicon), slowest call each:
/// - one reference, 1,000 / 2,000 / 5,000 citations with distinct
///   locators: 0.53 / 0.95 / 2.25 s (Chicago); 40,000 is
///   `E-BUDGET-DEADLINE` in every call;
/// - one APA group of 100 / 500 / 1,000 / 5,000 (250 references): 0.74 /
///   1.27 / 2.41 / 9.45 s;
/// - 250 references and 500 / 1,000 citations: 1.08 / 1.24 s (distinct
///   locators, Chicago), 0.94 / 1.39 s (groups of 100, APA);
/// - 250 references with the APA fallback run: 0.57 s, against 0.54 s
///   without it (the rerun renders no bibliography);
/// - excerpts: one capture of 900 KB, 0.13 s; 2,000 small ones, 0.24 s;
///   `snapshot.load` at most 27 ms (the index skips the HTML checks).
#[test]
#[ignore = "a measurement, run in release with --ignored --nocapture"]
fn d7_review_patterns_in_wasm() {
    let engine = HostEngine::new().unwrap();
    let component = common::render_core_component(&engine);
    let one_ref = book("k0", "Rivera", "Ana", Some(2025));
    let many_refs: String = (0..250)
        .map(|i| {
            book(
                &format!("k{i}"),
                &format!("F{}", i % 50),
                "A",
                Some(2000 + i % 8),
            )
        })
        .collect();
    let mut patterns: Vec<(String, String)> = Vec::new();
    for n in [500usize, 1_000, 2_000, 5_000, 20_000, 40_000] {
        let body: String = (0..n).map(|i| format!("![p. {i}](cite:k0) x ")).collect();
        patterns.push((
            format!("{n} citations, distinct locators"),
            source(&body, &one_ref, ""),
        ));
    }
    for n in [50usize, 100, 250, 500, 1_000, 5_000] {
        let body: String = (0..n).map(|i| format!("![](cite:k{})", i % 250)).collect();
        patterns.push((format!("one group of {n}"), source(&body, &many_refs, "")));
    }
    for n in [500usize, 1_000] {
        let body: String = (0..n)
            .map(|i| format!("![p. {i}](cite:k{}) x ", i % 250))
            .collect();
        patterns.push((
            format!("250 refs, {n} cites, distinct loc."),
            source(&body, &many_refs, ""),
        ));
        let body: String = (0..n / 100)
            .map(|g| {
                (0..100)
                    .map(|i| format!("![p. {g}](cite:k{})", (g * 100 + i) % 250))
                    .collect::<String>()
                    + " x "
            })
            .collect();
        patterns.push((
            format!("250 refs, {n} cites in groups of 100"),
            source(&body, &many_refs, ""),
        ));
    }
    for trigger in [false, true] {
        let mut refs: String = (0..246)
            .map(|i| {
                book(
                    &format!("k{i}"),
                    &format!("F{}", i % 50),
                    "A",
                    Some(2000 + i % 8),
                )
            })
            .collect();
        refs.push_str(&book("jane", "Smith", "Jane", Some(2020)));
        refs.push_str(&book("kate", "Smith", "Kate", Some(2020)));
        refs.push_str(&book("gloss", "Smith", "Jane", None));
        refs.push_str(&book("asides", "Smith", "Jane", None));
        let mut body: String = (0..246).map(|i| format!("![](cite:k{i}) x ")).collect();
        body.push_str(if trigger {
            "![](cite:jane) x ![](cite:kate) x ![](cite:gloss)![](cite:asides)"
        } else {
            "![](cite:jane) x ![](cite:kate) x ![](cite:gloss) x ![](cite:asides)"
        });
        patterns.push((
            format!("250 refs, APA rerun {}", if trigger { "on" } else { "off" }),
            source(&body, &refs, ""),
        ));
    }
    let src_ref = "[src]\ntype=\"webpage\"\ntitle=\"Essay\"\nURL=\"https://example.org/essay\"\n";
    patterns.push((
        "one capture of ~900 KB".to_owned(),
        source("![](ex:q0)", src_ref, &capture("q0", 180_000)),
    ));
    for n in [500usize, 2_000] {
        let body: String = (0..n).map(|i| format!("![](ex:q{i})\n\n")).collect();
        let ex: String = (0..n).map(|i| capture(&format!("q{i}"), 20)).collect();
        patterns.push((format!("{n} small captures"), source(&body, src_ref, &ex)));
    }
    let codes = |ds: Vec<module_host::rc::bindings::exports::site::module::types::Diagnostic>| {
        ds.into_iter().map(|d| d.code).collect::<Vec<_>>()
    };
    let id = "d0".to_owned();
    let only = std::env::var("CITE_REVIEW_FILTER").unwrap_or_default();
    for (name, src) in patterns.into_iter().filter(|(n, _)| n.contains(&only)) {
        let size = src.len();
        if size > render_core::annotate::MAX_SOURCE_BYTES {
            println!("{name:36} {size:>8} bytes: over the source cap, skipped");
            continue;
        }
        let parts: Vec<(String, String)> = src
            .split("\n::: ")
            .skip(1)
            .filter_map(|p| {
                let (name, rest) = p.split_once('\n')?;
                Some((
                    name.to_owned(),
                    rest.strip_suffix("\n:::")
                        .or_else(|| rest.strip_suffix("\n:::\n"))
                        .unwrap_or(rest)
                        .to_owned(),
                ))
            })
            .collect();
        let mut row = format!("{name:36} {size:>8} bytes");
        let mut rc = RenderCoreHost::new(&engine, &component).unwrap();
        let t = Instant::now();
        let load = rc.load_snapshot(&common::snapshot(&[("_source/blog/d0.md", src.clone())]));
        let how = match load {
            Ok(Ok(_)) => "ok".to_owned(),
            Ok(Err(ds)) => format!("{:?}", ds.into_iter().map(|d| d.code).collect::<Vec<_>>()),
            Err(t) => t.diagnostic.code.clone(),
        };
        let _ = write!(row, " | load {:>6} ms {how}", t.elapsed().as_millis());
        rc.start_top_level(MAX_DEADLINE_MS);
        let t = Instant::now();
        let r = rc.invoke(|b, s| b.site_module_editor().call_render_preview(s, &id));
        let how = match r {
            Ok(Ok(_)) => "ok".to_owned(),
            Ok(Err(ds)) => format!(
                "{:?}",
                codes(ds)
                    .into_iter()
                    .collect::<std::collections::BTreeSet<_>>()
            ),
            Err(t) => t.diagnostic.code.clone(),
        };
        let _ = write!(row, " | preview {:>6} ms {how}", t.elapsed().as_millis());
        rc.start_top_level(MAX_DEADLINE_MS);
        let t = Instant::now();
        let r = rc.invoke(|b, s| b.site_module_content().call_annotated(s, &parts, None));
        let how = match r {
            Ok(Ok(_)) => "ok".to_owned(),
            Ok(Err(ds)) => format!(
                "{:?}",
                codes(ds)
                    .into_iter()
                    .collect::<std::collections::BTreeSet<_>>()
            ),
            Err(t) => t.diagnostic.code.clone(),
        };
        let _ = write!(
            row,
            " | annotated apa {:>6} ms {how}",
            t.elapsed().as_millis()
        );
        let mut rc = RenderCoreHost::new(&engine, &component).unwrap();
        rc.start_top_level(MAX_DEADLINE_MS);
        let t = Instant::now();
        let r = rc.invoke(|b, s| b.site_module_content().call_annotated(s, &parts, None));
        let how = match r {
            Ok(Ok(_)) => "ok".to_owned(),
            Ok(Err(ds)) => format!(
                "{:?}",
                codes(ds)
                    .into_iter()
                    .collect::<std::collections::BTreeSet<_>>()
            ),
            Err(t) => t.diagnostic.code.clone(),
        };
        let _ = write!(
            row,
            " | annotated chicago {:>6} ms {how}",
            t.elapsed().as_millis()
        );
        println!("{row}");
    }
}

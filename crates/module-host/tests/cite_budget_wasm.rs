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

//! Transclusion cost in render-core.wasm (04 M9; phase 11 decision G):
//! fragments rendered on demand, with the cache, timed in wasmtime under
//! the largest deadline a manifest may set. A measurement, not a check:
//! run it with
//!
//! cargo test -p module-host --release --test tx_budget_wasm -- --ignored --nocapture
//!
//! after `cargo xtask build-wasm`. `TX_BUDGET_FILTER` keeps the patterns
//! whose name contains it.
//!
//! Measured 2026-12-16 (release host, Apple silicon), `render-preview` of
//! the embedding page:
//! - one source of 1 MiB with 1,000 anchors, 10 / 100 / 1,000 embeds:
//!   47 / 54 / 100 ms; one anchor over a whole 1 MiB source: 69 ms;
//! - embeds alternating between two sources of 1 MiB, 10 / 50 / 200 /
//!   1,000: 458 ms / 2.3 s / 9.1 s / `E-BUDGET-DEADLINE` while the cache
//!   kept one analysed source, so each embed analysed its source again
//!   (about 45 ms for 1 MiB); 93 / 95 / 103 / 154 ms once a render found
//!   its copies source by source (`Site::prefetch`);
//! - twenty sources of 100 KB, 20 / 200 / 2,000 embeds round robin: 91 ms
//!   / 936 ms / 9.2 s before, 90 / 100 / 201 ms after;
//! - dense markup (DEC-24's patterns), an anchor over a whole source near
//!   the cap embedded by a page of the same markup: 261–699 ms, no trap;
//!   formulas end in `E-BUDGET` (the page's 16 MiB output);
//! - copies of raw HTML are sanitized: a page embedding 1 / 4 / 16 anchors,
//!   each over a whole source of dense inline HTML (`<b>x</b> `): 274 /
//!   888 / 3,358 ms (past the 2 s default deadline, inside the 10 s
//!   maximum); 64 such anchors stop at 3,757 ms with `E-BUDGET` (the
//!   page's output), so the output budget bounds the work;
//! - entries of 55,665 distinct `tx:` references: 1.1 s each to load
//!   (16 passed the deadline) while `check_embeds` scanned every block per
//!   embed, and 32 exhausted memory while each reference was kept as two
//!   strings and an inverse map; now 104 ms each, 32 entries 3.1 s, then
//!   `render-preview` 282 ms (55,665 pictures: 66 ms);
//! - `transclusion.embed` as its own top-level call analyses its source
//!   each time (the cache lasts one call): at most 66 ms for 1 MiB.
//!   Within a module's call, embeds of the same source share it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod common;

use std::fmt::Write as _;
use std::time::Instant;

use module_host::HostEngine;
use module_host::limits::MAX_DEADLINE_MS;
use module_host::rc::{RenderCoreHost, TrapKind};

/// A source entry's body: `anchors` block anchors, each on a paragraph of
/// `words` words, with an inline formula and emphasis to render.
fn source_body(anchors: usize, words: usize) -> String {
    let para = "word ".repeat(words);
    (0..anchors)
        .map(|i| format!("[]{{anchor-block=a{i}}}*Para* {i} $x^2$ {para}\n\n"))
        .collect()
}

/// A page that embeds `tx:SRC#aI` for each (source, anchor) pair.
fn page_body(pairs: &[(&str, usize)]) -> String {
    pairs
        .iter()
        .map(|(s, i)| format!("![](tx:{s}#a{i})\n\n"))
        .collect()
}

struct Pattern {
    name: String,
    entries: Vec<(String, String)>,
    /// The page to preview, and the embeds to call one by one.
    page: &'static str,
    embeds: Vec<(String, String)>,
}

fn pattern(
    name: String,
    sources: &[(&str, usize, usize)],
    pairs: &[(&str, usize)],
    calls: usize,
) -> Pattern {
    let mut entries: Vec<(String, String)> = sources
        .iter()
        .map(|(id, anchors, words)| {
            (
                format!("_source/blog/{id}.md"),
                common::entry(id, "t.echo@0", "S", &source_body(*anchors, *words)),
            )
        })
        .collect();
    entries.push((
        "_source/blog/page.md".to_owned(),
        common::entry("page", "t.echo@0", "P", &page_body(pairs)),
    ));
    let embeds = pairs
        .iter()
        .take(calls)
        .map(|(s, i)| ((*s).to_owned(), format!("a{i}")))
        .collect();
    Pattern {
        name,
        entries,
        page: "page",
        embeds,
    }
}

fn outcome<T, D: std::fmt::Debug>(r: Result<Result<T, D>, module_host::rc::Trapped>) -> String {
    match r {
        Ok(Ok(_)) => "ok".to_owned(),
        Ok(Err(d)) => format!("refused {d:?}").chars().take(80).collect(),
        Err(t) if t.kind == TrapKind::Deadline => t.diagnostic.code.clone(),
        Err(t) => format!("trap {}", t.diagnostic.code),
    }
}

/// Each pattern: `snapshot.load`, `render-preview` of the page (its body
/// embeds), then `transclusion.embed` for each listed pair, each as its own
/// top-level call in the same instance (the cache stays, as between a
/// module's calls on one snapshot).
#[test]
#[ignore = "a measurement, run in release with --ignored --nocapture"]
fn g_transclusion_cost_in_wasm() {
    let engine = HostEngine::new().unwrap();
    let component = common::render_core_component(&engine);
    let mut patterns = Vec::new();
    // One source of about 1 MiB with 1,000 anchors; the page embeds n.
    for n in [10usize, 100, 1_000] {
        let pairs: Vec<(&str, usize)> = (0..n).map(|i| ("s0", i)).collect();
        patterns.push(pattern(
            format!("1 source ~1 MiB, {n} embeds"),
            &[("s0", 1_000, 200)],
            &pairs,
            n,
        ));
    }
    // Two such sources, embeds alternating: the one-entry analysis cache
    // misses on every embed.
    for n in [10usize, 50, 200, 1_000] {
        let pairs: Vec<(&str, usize)> = (0..n)
            .map(|i| (if i % 2 == 0 { "s0" } else { "s1" }, i / 2))
            .collect();
        patterns.push(pattern(
            format!("2 sources ~1 MiB, {n} alternating"),
            &[("s0", 1_000, 200), ("s1", 1_000, 200)],
            &pairs,
            n,
        ));
    }
    // Smaller sources: 20 of about 100 KB, 100 anchors each, round robin.
    for n in [20usize, 200, 2_000] {
        let ids: Vec<String> = (0..20).map(|i| format!("s{i}")).collect();
        let pairs: Vec<(&str, usize)> = (0..n)
            .map(|i| (ids[i % 20].as_str(), i / 20 % 100))
            .collect();
        let sources: Vec<(&str, usize, usize)> =
            ids.iter().map(|id| (id.as_str(), 100, 200)).collect();
        patterns.push(pattern(
            format!("20 sources ~100 KB, {n} round robin"),
            &sources,
            &pairs,
            n,
        ));
    }
    // One anchor over a whole source of about 1 MiB, embedded twice.
    let whole = format!(
        "[]{{anchor-start=w}}*Whole* {}[]{{anchor-end=w}}",
        "word ".repeat(200_000)
    );
    patterns.push(Pattern {
        name: "1 anchor over ~1 MiB, 2 embeds".to_owned(),
        entries: vec![
            (
                "_source/blog/s0.md".to_owned(),
                common::entry("s0", "t.echo@0", "S", &whole),
            ),
            (
                "_source/blog/page.md".to_owned(),
                common::entry("page", "t.echo@0", "P", "![](tx:s0#w)\n\n![](tx:s0#w)"),
            ),
        ],
        page: "page",
        embeds: vec![("s0".to_owned(), "w".to_owned()); 2],
    });

    // Dense markup (DEC-24's patterns): an anchor over a whole source near
    // the 1 MiB cap, embedded by a page of the same markup near the cap,
    // so render-preview holds both analyses at once (security review).
    let room = render_core::annotate::MAX_SOURCE_BYTES - 2048;
    for (name, unit) in [
        ("a*", "a*"),
        ("[a", "[a"),
        ("emphasis", "a *b* "),
        ("links", "[l](u) "),
        ("code spans", "`a"),
        ("formulas", "$x$ "),
        ("html", "<b>x</b> "),
        ("hard breaks", "a\\\n"),
        ("paragraphs", "a\n\n"),
        ("list items", "- a\n"),
        ("quotes", "> a\n\n"),
        ("table rows", "|a|b|\n"),
    ] {
        let dense = unit.repeat((room - 64) / unit.len());
        patterns.push(Pattern {
            name: format!("dense {name}, anchor over all"),
            entries: vec![
                (
                    "_source/blog/s0.md".to_owned(),
                    common::entry(
                        "s0",
                        "t.echo@0",
                        "S",
                        &format!("[]{{anchor-start=w}}x {dense}x[]{{anchor-end=w}}"),
                    ),
                ),
                (
                    "_source/blog/page.md".to_owned(),
                    common::entry("page", "t.echo@0", "P", &format!("![](tx:s0#w)\n\n{dense}")),
                ),
            ],
            page: "page",
            embeds: vec![("s0".to_owned(), "w".to_owned())],
        });
    }
    // Copies of raw HTML are sanitized (security re-review): k anchors,
    // each over a whole source of dense inline HTML, embedded by one page,
    // so a render sanitizes k copies of about 1 MiB until the cache (16
    // MiB) or the page's output budget stops it.
    let html = "<b>x</b> ".repeat((room - 64 - 16 * 40) / 9);
    for k in [1usize, 4, 16, 64] {
        let starts: String = (0..k).map(|i| format!("[]{{anchor-start=w{i}}}")).collect();
        let ends: String = (0..k)
            .rev()
            .map(|i| format!("[]{{anchor-end=w{i}}}"))
            .collect();
        let page: String = (0..k).map(|i| format!("![](tx:s0#w{i})\n\n")).collect();
        patterns.push(Pattern {
            name: format!("dense html, {k} anchors over all"),
            entries: vec![
                (
                    "_source/blog/s0.md".to_owned(),
                    common::entry("s0", "t.echo@0", "S", &format!("{starts}x {html}x{ends}")),
                ),
                (
                    "_source/blog/page.md".to_owned(),
                    common::entry("page", "t.echo@0", "P", &page),
                ),
            ],
            page: "page",
            embeds: (0..k).map(|i| ("s0".to_owned(), format!("w{i}"))).collect(),
        });
    }
    // Many distinct references (security review): entries of about 1 MiB
    // of `tx:` embeds, each to its own anchor, which the index keeps as
    // inbound references; the source has 1,000 of the anchors.
    for k in [1usize, 4, 8, 16, 32] {
        let refs: String = (0..)
            .map(|i| format!("![](tx:s0#a{i})\n\n"))
            .scan(0usize, |n, s| {
                *n += s.len();
                (*n < room).then_some(s)
            })
            .collect();
        let mut entries = vec![(
            "_source/blog/s0.md".to_owned(),
            common::entry("s0", "t.echo@0", "S", &source_body(1_000, 20)),
        )];
        for p in 0..k {
            entries.push((
                format!("_source/blog/p{p}.md"),
                common::entry(&format!("p{p}"), "t.echo@0", "P", &refs),
            ));
        }
        let n = refs.matches("tx:").count();
        patterns.push(Pattern {
            name: format!("{k} entries of {n} refs"),
            entries,
            page: "p0",
            embeds: Vec::new(),
        });
    }
    // The same number of pictures, for comparison: what the embeds cost
    // before transclusion adds anything.
    let pictures: String = (0..55_665).map(|i| format!("![](a{i}.png)\n\n")).collect();
    patterns.push(Pattern {
        name: "1 entry of 55665 pictures".to_owned(),
        entries: vec![(
            "_source/blog/p0.md".to_owned(),
            common::entry("p0", "t.echo@0", "P", &pictures),
        )],
        page: "p0",
        embeds: Vec::new(),
    });

    let only = std::env::var("TX_BUDGET_FILTER").unwrap_or_default();
    for p in patterns.into_iter().filter(|p| p.name.contains(&only)) {
        let biggest = p.entries.iter().map(|(_, s)| s.len()).max().unwrap_or(0);
        let mut row = format!("{:36} max {:>8} bytes", p.name, biggest);
        if biggest > render_core::annotate::MAX_SOURCE_BYTES {
            println!("{row}: over the source cap, skipped");
            continue;
        }
        let entries: Vec<(&str, String)> = p
            .entries
            .iter()
            .map(|(path, s)| (path.as_str(), s.clone()))
            .collect();
        let mut rc = RenderCoreHost::new(&engine, &component).unwrap();
        let t = Instant::now();
        let load = rc.load_snapshot(&common::snapshot(&entries));
        let _ = write!(
            row,
            " | load {:>5} ms {}",
            t.elapsed().as_millis(),
            outcome(load)
        );
        let id = p.page.to_owned();
        rc.start_top_level(MAX_DEADLINE_MS);
        let t = Instant::now();
        let r = rc.invoke(|b, s| b.site_module_editor().call_render_preview(s, &id));
        let _ = write!(
            row,
            " | preview {:>6} ms {}",
            t.elapsed().as_millis(),
            outcome(r)
        );
        let (mut slowest, mut total, mut last) = (0u128, 0u128, String::from("-"));
        for (src, anchor) in &p.embeds {
            rc.start_top_level(MAX_DEADLINE_MS);
            let t = Instant::now();
            let r = rc.invoke(|b, s| b.site_module_transclusion().call_embed(s, src, anchor));
            let ms = t.elapsed().as_millis();
            slowest = slowest.max(ms);
            total += ms;
            last = outcome(r.map(|r| r.map_err(|d| d.code)));
        }
        let _ = write!(
            row,
            " | {} embeds {:>6} ms total, slowest {:>5} ms, last {last}",
            p.embeds.len(),
            total,
            slowest
        );
        println!("{row}");
    }
}

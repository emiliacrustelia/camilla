//! Assembly cost in render-core.wasm (04 M9; phase 12 decision L):
//! `build.assemble-page` and `build.fragments` at their caps, timed in
//! wasmtime under the largest deadline a manifest may set. A measurement,
//! not a check: run it with
//!
//! cargo test -p module-host --release --test assembly_budget_wasm -- --ignored --nocapture
//!
//! after `cargo xtask build-wasm`. `ASSEMBLY_BUDGET_FILTER` keeps the
//! patterns whose name contains it. The site is the host fixtures'
//! publish site (`tests/host/_snapshots/assembly-site-publish.json`) with
//! the pattern's entries added.
//!
//! Measured 2026-12-17 (release host, Apple silicon):
//! - `assemble-page` of a 1 MiB page part: 43–847 ms (dense inline
//!   elements the slowest). At 8 and 15.5 MiB most markup passes the
//!   sanitizer's 500,000 nodes and is refused with `E-BUDGET` in 43–570 ms;
//!   text-heavy markup doesn't: 8 MiB of `&amp;` takes 5.7 s and 15.5 MiB
//!   reaches the 10 s deadline (`E-BUDGET-DEADLINE`). 8 MiB of empty inner
//!   slot placeholders: 1.4 s.
//! - 100 / 1,000 / 5,000 entries contributing to every page: 3 / 35 /
//!   184 ms, for pages of 19 KB / 187 KB / 951 KB.
//! - `.xml` aux files, checked at assembly (follow-up review; measured
//!   2026-12-17 on the final check, with the machine's load average near
//!   100): 16 MiB of `=` 72 ms, of CDATA sections 188 ms; 499,990
//!   processing instructions 62 ms, elements 115 ms; 250,000 nested
//!   elements 132 ms; 32 namespaces in scope of 499,950 elements 332 ms;
//!   four files of 16 MiB of `=` 365 ms. No memory trap.
//! - `site-outputs`, the one call for the whole site that `fragments`
//!   replaced, grew with the site: 1 / 16 / 64 entries of about 1 MiB, each
//!   with an anchor over its whole body, took 85 ms / 1.4 s / trap
//!   `E-BUDGET-MEMORY`; with raw HTML, 16 entries reached the deadline.
//! - `fragments` (measured 2026-12-17, after the change): one such entry
//!   takes 78–80 ms of text or 746–754 ms of raw HTML, in a site of 1, 16
//!   or 64 of them; only `snapshot.load` grows with the site (27 ms to
//!   1.6 s for text, 70 ms to 4.3 s for raw HTML). One entry's file near
//!   its 16 MiB cap, 8 / 15 / 16 anchors over 1 MiB: 489 / 892 / 946 ms of
//!   text, 5.5 s / deadline / deadline of raw HTML (phase 13 sets the
//!   build's deadline).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod common;

use std::fmt::Write as _;
use std::time::Instant;

use module_host::HostEngine;
use module_host::limits::MAX_DEADLINE_MS;
use module_host::rc::bindings::exports::site::module::build::SharedFile;
use module_host::rc::bindings::exports::site::module::types::{HeadMeta, Output, Page};
use module_host::rc::{RenderCoreHost, TrapKind};
use serde_json::{Value, json};

const MIB: usize = 1024 * 1024;

fn site(extra: &[(String, String)]) -> Vec<u8> {
    let path = common::root().join("tests/host/_snapshots/assembly-site-publish.json");
    let mut snap: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let entries = snap["entries"].as_array_mut().unwrap();
    for (p, s) in extra {
        entries.push(json!({ "path": p, "source": s }));
    }
    serde_json::to_vec(&snap).unwrap()
}

fn shared() -> Vec<SharedFile> {
    [
        ("rt:ann-focus", "shared/rt/ann-focus.1a2b3c.js"),
        ("rt:cite-popup", "shared/rt/cite-popup.4d5e6f.js"),
        ("rt:tx-refresh", "shared/rt/tx-refresh.7a8b9c.js"),
        ("rt:list-search", "shared/rt/list-search.0d1e2f.js"),
        ("katex:css", "shared/katex/0.18.10/katex.min.css"),
        (
            "lib:t.page/lib/widget.js",
            "shared/lib/t.page/widget.3c4d5e.js",
        ),
        (
            "lib:t.page/lib/widget.css",
            "shared/lib/t.page/widget.6f7a8b.css",
        ),
        ("media:_source/media/cover.png", "media/cover.9c0d1e.png"),
        (
            "media:_source/blog/cover.png",
            "blog/margins/cover.2b3c4d.png",
        ),
    ]
    .iter()
    .map(|(k, p)| SharedFile {
        key: (*k).to_owned(),
        path: (*p).to_owned(),
    })
    .collect()
}

fn output(main: String, libraries: &[&str]) -> Output {
    Output {
        page: Some(Page {
            main,
            head: HeadMeta {
                title: "T".to_owned(),
                description: Some("D".to_owned()),
                image: None,
                image_alt: None,
                published: None,
                modified: None,
            },
            libraries: libraries.iter().map(|l| (*l).to_owned()).collect(),
            search_index: None,
        }),
        aux_files: Vec::new(),
    }
}

fn outcome<T, D: std::fmt::Debug>(r: Result<Result<T, D>, module_host::rc::Trapped>) -> String {
    match r {
        Ok(Ok(_)) => "ok".to_owned(),
        Ok(Err(d)) => format!("refused {d:?}").chars().take(110).collect(),
        Err(t) if t.kind == TrapKind::Deadline => t.diagnostic.code.clone(),
        Err(t) => format!("trap {}", t.diagnostic.code),
    }
}

enum Call {
    /// `assemble-page` of entry `id` with this output.
    Assemble { id: &'static str, out: Box<Output> },
    /// `fragments` of entry `id`, reporting the result's size.
    Fragments { id: &'static str },
}

struct Pattern {
    name: String,
    entries: Vec<(String, String)>,
    call: Call,
}

fn patterns() -> Vec<Pattern> {
    let mut v = Vec::new();
    // A page part near the 16 MiB input cap, of markup that is cheap or
    // dear to sanitize, scan for vocabulary, fill and check (phase 09:
    // 16 MiB of `&amp;` took 1.3 s to sanitize and 2.5 s to assert,
    // native). The assembled page must stay within 16 MiB too, so the
    // largest part leaves room for the head and the slots.
    for (name, unit, id, libs) in [
        (
            "text",
            "<p>word word word word word word word</p>\n",
            "plain",
            &[][..],
        ),
        ("&amp;", "&amp;", "plain", &[]),
        ("inline elements", "<b>x</b> ", "plain", &[]),
        (
            "annotation vocabulary",
            "<span class=\"ann-entry cite math\" data-ann-entry=\"\" data-tx-src=\"../a/\">x</span>",
            "plain",
            &[],
        ),
        (
            "custom elements",
            "<x-widget data-n=\"1\">w</x-widget>",
            "margins",
            &["widget"][..],
        ),
        (
            "inner slots",
            "<site-slot name=\"aside\"></site-slot>",
            "margins",
            &["widget"],
        ),
        ("nested divs", "<div>", "plain", &[]),
    ] {
        for mib in [1usize, 8, 15] {
            let size = mib * MIB + MIB / 2 * usize::from(mib == 15);
            let main = unit.repeat(size / unit.len());
            v.push(Pattern {
                name: format!("part {mib:>2}.{} MiB {name}", if mib == 15 { 5 } else { 0 }),
                entries: Vec::new(),
                call: Call::Assemble {
                    id,
                    out: Box::new(output(main, libs)),
                },
            });
        }
    }
    // Many contributing entries: n instances of t.contrib, each putting a
    // feed link in head-links, links in the header and the footer, one
    // hidden, one moved and one that needs JavaScript.
    for n in [100usize, 1_000, 5_000] {
        let entries = (0..n)
            .map(|i| {
                (
                    format!("_source/c/c{i}.md"),
                    common::entry(&format!("c{i}"), "t.contrib@0", &format!("C {i}"), "x"),
                )
            })
            .collect();
        v.push(Pattern {
            name: format!("{n} contributing entries"),
            entries,
            call: Call::Assemble {
                id: "plain",
                out: Box::new(output("<p>x</p>".to_owned(), &[])),
            },
        });
    }
    // `.xml` aux files near the 16 MiB cap, each with a plain page
    // (phase 12 follow-up review, 04 M9): text roxmltree reserves
    // attribute slots for, many CDATA sections, processing instructions
    // or elements at the node cap, deep nesting, the namespace cap times
    // the node cap, and several files at once (render-core doesn't cap
    // their number; phase 13's host does).
    let xml_room = 16 * MIB - 64;
    let fill = |open: &str, unit: &str, close: &str| {
        let n = (xml_room - open.len() - close.len()) / unit.len();
        format!("{open}{}{close}", unit.repeat(n))
    };
    let deep = 250_000;
    let namespaces: String = (0..32)
        .map(|i| format!(" xmlns:p{i}=\"urn:{i}\""))
        .collect();
    for (name, files) in [
        ("xml aux 16 MiB of '='", vec![fill("<r>", "=", "</r>")]),
        (
            "xml aux 16 MiB of CDATA sections",
            vec![fill("<r>", "<![CDATA[x]]>", "</r>")],
        ),
        (
            "xml aux 499,990 processing instructions",
            vec![format!("<r>{}</r>", "<?p?>".repeat(499_990))],
        ),
        (
            "xml aux 499,990 elements",
            vec![format!("<r>{}</r>", "<a/>".repeat(499_990))],
        ),
        (
            "xml aux 250,000 nested elements",
            vec![format!("{}{}", "<a>".repeat(deep), "</a>".repeat(deep))],
        ),
        (
            "xml aux 32 namespaces x 499,950 elements",
            vec![format!("<r{namespaces}>{}</r>", "<a/>".repeat(499_950))],
        ),
        (
            "xml aux 4 files of 16 MiB of '='",
            vec![fill("<r>", "=", "</r>"); 4],
        ),
    ] {
        let mut out = output("<p>x</p>".to_owned(), &[]);
        out.aux_files = files
            .into_iter()
            .enumerate()
            .map(|(i, f)| (format!("f{i}.xml"), f.into_bytes()))
            .collect();
        v.push(Pattern {
            name: name.to_owned(),
            entries: Vec::new(),
            call: Call::Assemble {
                id: "plain",
                out: Box::new(out),
            },
        });
    }
    // fragments.json, one entry per call: one entry of about 1 MiB with
    // one anchor over its whole body, in sites of k such entries (the
    // call's cost shouldn't grow with k); and one entry whose overlapping
    // anchors reach the 16 MiB file cap.
    let room = render_core::annotate::MAX_SOURCE_BYTES - 4096;
    let whole = |body: &str, anchors: usize| {
        let starts: String = (0..anchors)
            .map(|i| format!("[]{{anchor-start=w{i}}}"))
            .collect();
        let ends: String = (0..anchors)
            .rev()
            .map(|i| format!("[]{{anchor-end=w{i}}}"))
            .collect();
        format!("{starts}x {body}x{ends}")
    };
    for (name, unit) in [("text", "word "), ("raw html", "<b>x</b> ")] {
        let body = unit.repeat((room - 1024) / unit.len());
        for k in [1usize, 16, 64] {
            let entries = (0..k)
                .map(|i| {
                    (
                        format!("_source/f/f{i}.md"),
                        common::entry(&format!("f{i}"), "t.plain@1", "F", &whole(&body, 1)),
                    )
                })
                .collect();
            v.push(Pattern {
                name: format!("fragments 1 of {k} x 1 MiB {name}"),
                entries,
                call: Call::Fragments { id: "f0" },
            });
        }
        for a in [8usize, 15, 16] {
            v.push(Pattern {
                name: format!("fragments 1 entry, {a} anchors over 1 MiB {name}"),
                entries: vec![(
                    "_source/f/f0.md".to_owned(),
                    common::entry("f0", "t.plain@1", "F", &whole(&body, a)),
                )],
                call: Call::Fragments { id: "f0" },
            });
        }
    }
    v
}

/// Each pattern in a fresh instance: `snapshot.load` of the site with the
/// pattern's entries, then the call, timed.
#[test]
#[ignore = "a measurement, run in release with --ignored --nocapture"]
fn l_assembly_cost_in_wasm() {
    let engine = HostEngine::new().unwrap();
    let component = common::render_core_component(&engine);
    let files = shared();
    let only = std::env::var("ASSEMBLY_BUDGET_FILTER").unwrap_or_default();
    for p in patterns().into_iter().filter(|p| p.name.contains(&only)) {
        let mut row = format!("{:52}", p.name);
        let mut rc = RenderCoreHost::new(&engine, &component).unwrap();
        let snap = site(&p.entries);
        let t = Instant::now();
        let load = rc.load_snapshot(&snap);
        let _ = write!(
            row,
            " | load {:>3} MiB {:>5} ms {}",
            snap.len() / MIB,
            t.elapsed().as_millis(),
            outcome(load)
        );
        rc.start_top_level(MAX_DEADLINE_MS);
        let t = Instant::now();
        let (what, size) = match &p.call {
            Call::Assemble { id, out } => {
                let id = (*id).to_owned();
                let r = rc.invoke(|b, s| {
                    b.site_module_build()
                        .call_assemble_page(s, &id, out, &files)
                });
                let size = match &r {
                    Ok(Ok(a)) => a.html.len(),
                    _ => 0,
                };
                (outcome(r), size)
            }
            Call::Fragments { id } => {
                let id = (*id).to_owned();
                let r = rc.invoke(|b, s| b.site_module_build().call_fragments(s, &id));
                let size = match &r {
                    Ok(Ok(j)) => j.as_ref().map_or(0, String::len),
                    _ => 0,
                };
                (outcome(r), size)
            }
        };
        let _ = write!(
            row,
            " | call {:>6} ms {:>9} bytes {what}",
            t.elapsed().as_millis(),
            size
        );
        println!("{row}");
    }
}

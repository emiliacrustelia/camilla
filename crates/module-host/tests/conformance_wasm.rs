//! The annotation conformance suite against `render-core.wasm` in wasmtime,
//! compared with native render-core (AN6; spec §5.2, §5.8; DEC-15; 01 §3.6
//! item 1).
//!
//! The runner is render-core's own (`crates/render-core/tests/conformance/`),
//! included by path. Both backends run every case; the outcomes must be the
//! same and the transcripts (every call and its full output) byte-identical,
//! and then the suite must pass with only the recorded deferrals.
//!
//! Needs `target/render-core.wasm`: `cargo xtask conformance` builds it and
//! runs this test. A missing artifact fails with that instruction, never
//! skips (DEC-22).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

// Shared with `cargo test -p render-core --test conformance`, whose
// self-tests use the parts this test doesn't.
#[allow(dead_code)]
#[path = "../../render-core/tests/conformance/runner.rs"]
mod runner;

use module_host::HostEngine;
use module_host::rc::RenderCoreHost;
use module_host::rc::bindings::exports::site::module::types as wit;

use runner::backend::{Annotated, Backend, Diag, HeadMeta, Output, Page, Query, Severity};
use runner::native::NativeBackend;
use runner::report;
use runner::{CaseReport, Outcome};

/// render-core.wasm behind the same [`Backend`] as native render-core: the
/// WIT calls, each a top-level call with its deadline (01 §4.3).
struct WasmBackend {
    rc: RenderCoreHost,
}

fn diag(d: wit::Diagnostic) -> Diag {
    Diag {
        severity: match d.severity {
            wit::Severity::Error => Severity::Error,
            wit::Severity::Warning => Severity::Warning,
            wit::Severity::Info => Severity::Info,
        },
        code: d.code,
        message: d.message,
        entry: d.entry,
        part: d.part,
        field: d.field,
        range: d.range,
    }
}

fn query(q: wit::Query) -> Query {
    Query {
        modules: q.modules,
        path_prefix: q.path_prefix,
        tags_all: q.tags_all,
        series: q.series,
        where_eq: q.where_eq,
        order_by: q.order_by,
        limit: q.limit,
    }
}

fn output(o: wit::Output) -> Output {
    Output {
        page: o.page.map(|p| Page {
            main: p.main,
            head: HeadMeta {
                title: p.head.title,
                description: p.head.description,
                image: p.head.image,
                image_alt: p.head.image_alt,
                published: p.head.published,
                modified: p.head.modified,
            },
            libraries: p.libraries,
            search_index: p.search_index.map(query),
        }),
        aux_files: o.aux_files,
    }
}

/// A trap is a failure of the call, reported like render-core's own
/// diagnostics (the host has already rebuilt the Store).
fn trapped(t: &module_host::rc::Trapped) -> Vec<Diag> {
    vec![Diag::backend_error(
        &t.diagnostic.code,
        t.diagnostic.message.clone(),
    )]
}

impl WasmBackend {
    fn call<T>(
        &mut self,
        f: impl FnOnce(
            &module_host::rc::bindings::RenderCore,
            &mut wasmtime::Store<module_host::rc::RcState>,
        ) -> wasmtime::Result<Result<T, Vec<wit::Diagnostic>>>,
    ) -> Result<T, Vec<Diag>> {
        match self.rc.call(f) {
            Ok(r) => r.map_err(|ds| ds.into_iter().map(diag).collect()),
            Err(t) => Err(trapped(&t)),
        }
    }
}

impl Backend for WasmBackend {
    fn name(&self) -> &'static str {
        "wasm"
    }

    fn load(&mut self, snapshot: &[u8]) -> Result<(), Vec<Diag>> {
        match self.rc.load_snapshot(snapshot) {
            Ok(r) => r.map_err(|ds| ds.iter().map(runner::native::diag).collect()),
            Err(t) => Err(trapped(&t)),
        }
    }

    fn parse_entry(&mut self, source: &str) -> Result<String, Vec<Diag>> {
        self.call(|b, s| b.site_module_editor().call_parse_entry(s, source))
    }

    fn serialize_entry(&mut self, model: &str) -> Result<String, Vec<Diag>> {
        // `json` and `entry-id` are aliases of `string`, bound as `&String`.
        let model = model.to_owned();
        self.call(|b, s| b.site_module_editor().call_serialize_entry(s, &model))
    }

    fn render_preview(&mut self, id: &str) -> Result<Output, Vec<Diag>> {
        let id = id.to_owned();
        self.call(|b, s| b.site_module_editor().call_render_preview(s, &id))
            .map(output)
    }

    fn annotated(
        &mut self,
        parts: &[(String, String)],
        refs: Option<&str>,
    ) -> Result<Annotated, Vec<Diag>> {
        let refs = refs.map(str::to_owned);
        self.call(|b, s| {
            b.site_module_content()
                .call_annotated(s, parts, refs.as_ref())
        })
        .map(|a| Annotated {
            header: a.header,
            body: a.body,
            notes: a.notes,
            citations: a.citations,
            bibliography: a.bibliography,
            numbers: a.numbers,
            plain_title: a.plain_title,
            plain_summary: a.plain_summary,
        })
    }

    fn embed(&mut self, entry: &str, anchor: &str) -> Result<String, Vec<Diag>> {
        let (entry, anchor) = (entry.to_owned(), anchor.to_owned());
        self.call(|b, s| {
            b.site_module_transclusion()
                .call_embed(s, &entry, &anchor)
                .map(|r| r.map_err(|d| vec![d]))
        })
    }
}

/// The (case, key) checks whose outcomes differ between the two runs.
fn outcome_differences(native: &[CaseReport], wasm: &[CaseReport]) -> Vec<String> {
    let short = |o: Option<&Outcome>| match o {
        None => "absent".to_owned(),
        Some(Outcome::Pass) => "pass".to_owned(),
        Some(Outcome::Skipped(p)) => format!("skipped (phase {p})"),
        Some(Outcome::Fail(m)) => format!("fail: {m}"),
    };
    let mut out = Vec::new();
    if native.len() != wasm.len() {
        out.push(format!(
            "{} cases natively, {} in wasm",
            native.len(),
            wasm.len()
        ));
    }
    for (n, w) in native.iter().zip(wasm) {
        if n == w {
            continue;
        }
        if n.name != w.name {
            out.push(format!("case {} natively, {} in wasm", n.name, w.name));
            continue;
        }
        let keys: std::collections::BTreeSet<&str> = n
            .checks
            .iter()
            .chain(&w.checks)
            .map(|c| c.key.as_str())
            .collect();
        for key in keys {
            let find = |r: &CaseReport| {
                r.checks
                    .iter()
                    .find(|c| c.key == key)
                    .map(|c| c.outcome.clone())
            };
            let (a, b) = (find(n), find(w));
            if a != b {
                out.push(format!(
                    "{} {key}: native {}, wasm {}",
                    n.name,
                    short(a.as_ref()),
                    short(b.as_ref())
                ));
            }
        }
    }
    out
}

/// Every case through render-core.wasm: the same outcomes as native, a
/// byte-identical transcript (spec §5.8), and every non-deferred check
/// passing while every deferred one still fails (AN6, phase 08 decision A).
#[test]
fn an6_conformance_wasm_matches_native() {
    let dir = runner::cases_dir(env!("CARGO_MANIFEST_DIR"));
    let engine = HostEngine::new().unwrap();
    let mut wasm = WasmBackend {
        rc: common::render_core(&engine),
    };
    let w = runner::run(&mut wasm, &dir).unwrap();
    let n = runner::run(&mut NativeBackend::new(), &dir).unwrap();
    let eval = report::evaluate(&w);
    eprintln!("{}", eval.text);

    let mut problems = Vec::new();
    if w.transcript != n.transcript {
        problems.push(format!(
            "the transcripts differ (native {} bytes, wasm {} bytes); first difference, {}",
            n.transcript.len(),
            w.transcript.len(),
            runner::text_diff(&w.transcript, &n.transcript)
                .replacen("got", "wasm", 1)
                .replacen("expected", "native", 1)
        ));
    }
    problems.extend(outcome_differences(&n.cases, &w.cases));
    problems.extend(eval.problems.iter().map(|p| format!("wasm: {p}")));
    assert!(
        problems.is_empty(),
        "{} conformance problems:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

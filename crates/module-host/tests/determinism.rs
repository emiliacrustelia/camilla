//! The determinism corpus (01 §3.6 items 4a and 4b; phase 07 task 12 and
//! decision H; DEC-16, S05).
//!
//! Each case in `tests/determinism/cases/<name>.json` is a list of calls to
//! render-core's exports: snapshot loads and deltas, site queries, headers
//! and the config, the publish view, module diagnostics, and the functions
//! later phases build.
//!
//! - **4a.** Every case runs twice, each time in a fresh
//!   [`RenderCoreHost`]: a new `Engine`, Store and instance, and the second
//!   run compiles the component again. Both outputs must be byte-identical.
//! - **4b.** Each case's output is hashed (sha256) and compared with
//!   `tests/determinism/expected.json` (`{case: sha256}`). CI runs this on
//!   Linux x86-64, macOS aarch64 and Windows x86-64, each with the
//!   render-core.wasm it built itself, so equal hashes mean equal outputs
//!   across OSes and CPUs. On a mismatch the actual output of each failing
//!   case is written to `target/determinism/<case>.json`, whose sha256 is
//!   the reported hash. `UPDATE_GOLDEN=1` rewrites the file and writes every
//!   case's output there, for the review of the change.
//!
//! A missing `target/render-core.wasm` fails with the build instruction; it
//! never skips (decision G).
//!
//! # Case format
//!
//! ```json
//! { "about": "what the case covers (IDs)",
//!   "steps": [ { "call": "site.find", "query": { "order-by": ["-date"] } } ] }
//! ```
//!
//! Every step has `call` (`<interface>.<function>`), its arguments, and
//! optionally `note` (ignored) and `repeat` (run it that many times; `{i}`
//! in a reported message becomes the repetition number). The calls and
//! their arguments:
//!
//! | call | arguments |
//! |---|---|
//! | `snapshot.load` | `snapshot` (an object), `raw` (a string), `raw-hex`, or `generate` (`seed`, `entries`, `profile`) |
//! | `snapshot.apply-delta` | `delta` (an object) or `raw` |
//! | `snapshot.enter-call` | `module-id`, `instance` (optional) |
//! | `snapshot.exit-call` | none |
//! | `diagnostics.report` | `diagnostic`: `severity`, `code`, `message`, and optional `entry`, `part`, `field`, `range` |
//! | `site.get`, `site.header` | `id` |
//! | `site.find` | `query`: optional `modules`, `path-prefix`, `tags-all`, `series`, `where-eq` (`[key, json]` pairs), `order-by`, `limit` |
//! | `site.config`, `build.publish-view` | none |
//! | `content.plain-text` | `src`, `profile` |
//! | `editor.parse-entry` | `source` |
//! | `editor.serialize-entry` | `model` |
//! | `editor.render-preview` | `id` |
//! | `build.assemble-page` | `id`, `output` (`page`: `main`, `head`, `libraries`; `aux-files`: `[name, text]` pairs), `resources` (`[key, path]` pairs) |
//! | `build.fragments` | `id` |
//!
//! Inside a snapshot or a delta, a `source`, `config` or `lock` text may be
//! an array of lines instead of a string: the lines are joined with `\n`
//! and end with one. Non-ASCII text that an editor could renormalize (NFD,
//! bidi marks) is written as `\u` escapes.
//!
//! # Output format
//!
//! One line per step, `{"call":…,"result":…}`, between `[` and `]`, in
//! canonical JSON: object keys sorted by their UTF-8 bytes, no insignificant
//! whitespace, and integers only. A float never reaches the output: the one
//! float in the WIT (`entry-summary.part`) is written as its IEEE-754 bits,
//! `{"f64-bits":"0x…"}`, which also shows a NaN's payload and sign.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

use module_host::HostEngine;
use module_host::rc::RenderCoreHost;
use module_host::rc::bindings::exports::site::module::build::{
    Assembled, PublishFiles, SharedFile,
};
use module_host::rc::bindings::exports::site::module::content::Profile;
use module_host::rc::bindings::exports::site::module::site::EntrySummary;
use module_host::rc::bindings::exports::site::module::snapshot::Caller;
use module_host::rc::bindings::exports::site::module::types::{
    Diagnostic, HeadMeta, Output, Page, Query, Severity,
};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use wasmtime::component::Component;

// --- Paths -------------------------------------------------------------------

fn corpus_dir() -> PathBuf {
    common::root().join("tests/determinism")
}

fn expected_path() -> PathBuf {
    corpus_dir().join("expected.json")
}

fn failure_dir() -> PathBuf {
    common::root().join("target/determinism")
}

// --- Canonical JSON ----------------------------------------------------------

/// Writes `v` as canonical JSON: keys sorted by UTF-8 bytes, no whitespace,
/// integers only. Panics on a float: none may reach the output (01 §3.6
/// item 4, DEC-16).
fn canonical(v: &Value, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            assert!(
                n.is_i64() || n.is_u64(),
                "a float reached the determinism output: {n}"
            );
            out.push_str(&n.to_string());
        }
        Value::String(s) => out.push_str(&serde_json::to_string(s).unwrap()),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(k).unwrap());
                out.push(':');
                canonical(&map[k], out);
            }
            out.push('}');
        }
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

// --- WIT values as JSON ------------------------------------------------------

fn f64_json(x: f64) -> Value {
    json!({ "f64-bits": format!("{:#018x}", x.to_bits()) })
}

fn diagnostic_json(d: &Diagnostic) -> Value {
    let severity = match d.severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "info",
    };
    json!({
        "severity": severity,
        "code": d.code,
        "message": d.message,
        "entry": d.entry,
        "part": d.part,
        "field": d.field,
        "range": d.range.map(|(a, b)| json!([a, b])),
    })
}

fn diagnostics_json(ds: &[Diagnostic]) -> Value {
    Value::Array(ds.iter().map(diagnostic_json).collect())
}

fn summary_json(e: &EntrySummary) -> Value {
    json!({
        "id": e.id,
        "path": e.path,
        "url": e.url,
        "module": e.module,
        "title": e.title,
        "subtitle": e.subtitle,
        "date": e.date,
        "tags": e.tags,
        "series": e.series,
        "part": e.part.map(f64_json),
    })
}

fn publish_files_json(p: &PublishFiles) -> Value {
    json!({ "carry": p.carry, "local-only": p.local_only })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn query_json(q: &Query) -> Value {
    json!({
        "modules": q.modules,
        "path-prefix": q.path_prefix,
        "tags-all": q.tags_all,
        "series": q.series,
        "where-eq": q.where_eq.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        "order-by": q.order_by,
        "limit": q.limit,
    })
}

fn head_json(h: &HeadMeta) -> Value {
    json!({
        "title": h.title,
        "description": h.description,
        "image": h.image,
        "image-alt": h.image_alt,
        "published": h.published,
        "modified": h.modified,
    })
}

fn page_json(p: &Page) -> Value {
    json!({
        "main": p.main,
        "head": head_json(&p.head),
        "libraries": p.libraries,
        "search-index": p.search_index.as_ref().map(query_json),
    })
}

fn output_json(o: &Output) -> Value {
    json!({
        "page": o.page.as_ref().map(page_json),
        "aux-files": o.aux_files.iter().map(|(name, bytes)| json!([name, hex(bytes)])).collect::<Vec<_>>(),
    })
}

fn assembled_json(a: &Assembled) -> Value {
    json!({
        "path": a.path,
        "html": a.html,
        "plan": a.plan,
        "resources": a.resources,
        "warnings": diagnostics_json(&a.warnings),
    })
}

/// A step's `output` (phase 12): a page with `main`, an optional `head`
/// (`title`, `description`, `image`, `image-alt`, `published`, `modified`)
/// and `libraries`, or `null`; `aux-files` as `[name, text]` pairs.
fn output_from(step: &Step<'_>) -> Output {
    let o = step
        .get("output")
        .unwrap_or_else(|| step.fail("needs `output`"));
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let page = o.get("page").filter(|p| !p.is_null()).map(|p| {
        let h = p.get("head").cloned().unwrap_or(Value::Null);
        Page {
            main: s(p, "main").unwrap_or_default(),
            head: HeadMeta {
                title: s(&h, "title").unwrap_or_default(),
                description: s(&h, "description"),
                image: s(&h, "image"),
                image_alt: s(&h, "image-alt"),
                published: s(&h, "published"),
                modified: s(&h, "modified"),
            },
            libraries: p
                .get("libraries")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|l| l.as_str().map(str::to_owned))
                .collect(),
            search_index: None,
        }
    });
    let aux_files = o
        .get("aux-files")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|pair| {
            match (
                pair.get(0).and_then(Value::as_str),
                pair.get(1).and_then(Value::as_str),
            ) {
                (Some(n), Some(t)) => (n.to_owned(), t.as_bytes().to_vec()),
                _ => step.fail("an aux file is a [name, text] pair"),
            }
        })
        .collect();
    Output { page, aux_files }
}

/// A step's `resources`: `[key, path]` pairs.
fn shared_files_from(step: &Step<'_>) -> Vec<SharedFile> {
    step.get("resources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|pair| {
            match (
                pair.get(0).and_then(Value::as_str),
                pair.get(1).and_then(Value::as_str),
            ) {
                (Some(k), Some(p)) => SharedFile {
                    key: k.to_owned(),
                    path: p.to_owned(),
                },
                _ => step.fail("a resource is a [key, path] pair"),
            }
        })
        .collect()
}

/// `result<T, list<diagnostic>>` as `{"ok": T}` or `{"err": [...]}`.
fn result_json<T>(r: &Result<T, Vec<Diagnostic>>, ok: impl FnOnce(&T) -> Value) -> Value {
    match r {
        Ok(v) => json!({ "ok": ok(v) }),
        Err(ds) => json!({ "err": diagnostics_json(ds) }),
    }
}

// --- Case files ---------------------------------------------------------------

/// One case: its name (the file stem) and its parsed JSON.
struct Case {
    name: String,
    json: Value,
}

fn load_cases() -> Vec<Case> {
    let dir = corpus_dir().join("cases");
    let mut cases: Vec<Case> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .map(|p| {
            let name = p.file_stem().unwrap().to_str().unwrap().to_owned();
            let text = fs::read_to_string(&p).unwrap();
            let json: Value = serde_json::from_str(&text)
                .unwrap_or_else(|e| panic!("case {name}: not valid JSON: {e}"));
            Case { name, json }
        })
        .collect();
    cases.sort_by(|a, b| a.name.cmp(&b.name));
    assert!(!cases.is_empty(), "no cases in {}", dir.display());
    cases
}

/// A text: a string, or an array of lines joined with `\n`, each ending
/// with one.
fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(lines) => {
            let mut out = String::new();
            for line in lines {
                out.push_str(line.as_str()?);
                out.push('\n');
            }
            Some(out)
        }
        _ => None,
    }
}

/// Replaces line arrays under `source`, `config` and `lock` with their text,
/// anywhere in a snapshot or a delta.
fn expand_texts(v: &mut Value) {
    match v {
        Value::Object(map) => {
            for (k, item) in map.iter_mut() {
                if matches!(k.as_str(), "source" | "config" | "lock") && item.is_array() {
                    *item = Value::String(text(item).expect("an array of lines"));
                } else {
                    expand_texts(item);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(expand_texts),
        _ => {}
    }
}

/// One step of a case, for argument lookups with good panic messages.
struct Step<'a> {
    case: &'a str,
    index: usize,
    call: &'a str,
    args: &'a Map<String, Value>,
}

impl Step<'_> {
    fn fail(&self, what: &str) -> ! {
        panic!(
            "case {} step {} ({}): {what}",
            self.case, self.index, self.call
        )
    }

    /// Refuses keys this call doesn't take, so a typo fails loudly.
    fn only(&self, allowed: &[&str]) {
        for k in self.args.keys() {
            if !matches!(k.as_str(), "call" | "note" | "repeat") && !allowed.contains(&k.as_str()) {
                self.fail(&format!("unknown argument {k:?}"));
            }
        }
    }

    fn get(&self, key: &str) -> Option<&Value> {
        self.args.get(key)
    }

    fn string(&self, key: &str) -> String {
        match self.get(key).and_then(text) {
            Some(s) => s,
            None => self.fail(&format!("needs a string {key:?}")),
        }
    }

    fn opt_string(&self, key: &str) -> Option<String> {
        match self.get(key) {
            None | Some(Value::Null) => None,
            Some(_) => Some(self.string(key)),
        }
    }
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().map(|s| s.as_str().unwrap().to_owned()).collect())
        .unwrap_or_default()
}

fn opt_str(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).map(str::to_owned)
}

fn query_from(step: &Step<'_>) -> Query {
    let empty = Map::new();
    let q = match step.get("query") {
        None => &empty,
        Some(Value::Object(q)) => q,
        Some(_) => step.fail("`query` must be an object"),
    };
    for k in q.keys() {
        if !matches!(
            k.as_str(),
            "modules" | "path-prefix" | "tags-all" | "series" | "where-eq" | "order-by" | "limit"
        ) {
            step.fail(&format!("unknown query field {k:?}"));
        }
    }
    let where_eq = q
        .get("where-eq")
        .and_then(Value::as_array)
        .map(|pairs| {
            pairs
                .iter()
                .map(|p| {
                    let p = p.as_array().unwrap();
                    (
                        p[0].as_str().unwrap().to_owned(),
                        p[1].as_str().unwrap().to_owned(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    Query {
        modules: strings(q.get("modules")),
        path_prefix: opt_str(q.get("path-prefix")),
        tags_all: strings(q.get("tags-all")),
        series: opt_str(q.get("series")),
        where_eq,
        order_by: strings(q.get("order-by")),
        limit: q
            .get("limit")
            .and_then(Value::as_u64)
            .map(|l| u32::try_from(l).unwrap()),
    }
}

fn diagnostic_from(step: &Step<'_>, repetition: u64) -> Diagnostic {
    let Some(Value::Object(d)) = step.get("diagnostic") else {
        step.fail("needs an object `diagnostic`")
    };
    let severity = match d.get("severity").and_then(Value::as_str) {
        Some("error") => Severity::Error,
        Some("warning") => Severity::Warning,
        Some("info") => Severity::Info,
        other => step.fail(&format!("bad severity {other:?}")),
    };
    let range = d.get("range").and_then(Value::as_array).map(|r| {
        (
            u32::try_from(r[0].as_u64().unwrap()).unwrap(),
            u32::try_from(r[1].as_u64().unwrap()).unwrap(),
        )
    });
    Diagnostic {
        severity,
        code: opt_str(d.get("code")).unwrap_or_default(),
        message: opt_str(d.get("message"))
            .unwrap_or_default()
            .replace("{i}", &repetition.to_string()),
        entry: opt_str(d.get("entry")),
        part: opt_str(d.get("part")),
        field: opt_str(d.get("field")),
        range,
    }
}

fn profile_from(step: &Step<'_>) -> Profile {
    match step.string("profile").as_str() {
        "inline" => Profile::Inline,
        "block" => Profile::Block,
        "note" => Profile::Note,
        "fragment" => Profile::Fragment,
        other => step.fail(&format!("unknown profile {other:?}")),
    }
}

/// The bytes a `snapshot.load` or `snapshot.apply-delta` step sends.
fn payload(step: &Step<'_>, object_key: &str) -> Vec<u8> {
    if let Some(raw) = step.get("raw") {
        return raw.as_str().unwrap().as_bytes().to_vec();
    }
    if let Some(h) = step.get("raw-hex") {
        let h = h.as_str().unwrap();
        return (0..h.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
            .collect();
    }
    if let Some(Value::Object(g)) = step.get("generate") {
        let seed = g.get("seed").and_then(Value::as_u64).unwrap();
        let entries = g.get("entries").and_then(Value::as_u64).unwrap();
        let profile = g.get("profile").and_then(Value::as_str).unwrap();
        return generated_snapshot(seed, usize::try_from(entries).unwrap(), profile);
    }
    match step.get(object_key) {
        Some(v @ Value::Object(_)) => {
            let mut v = v.clone();
            expand_texts(&mut v);
            serde_json::to_vec(&v).unwrap()
        }
        _ => step.fail(&format!(
            "needs `{object_key}`, `raw`, `raw-hex` or `generate`"
        )),
    }
}

// --- Running a case ------------------------------------------------------------

/// Runs one step once against `rc` and returns its result as JSON.
fn run_step(rc: &mut RenderCoreHost, step: &Step<'_>, repetition: u64) -> Value {
    let trapped = |t: module_host::rc::Trapped| -> ! {
        step.fail(&format!("render-core trapped: {:?}", t.diagnostic))
    };
    match step.call {
        "snapshot.load" => {
            step.only(&["snapshot", "raw", "raw-hex", "generate"]);
            let data = payload(step, "snapshot");
            let r = rc
                .call(|b, s| b.site_module_snapshot().call_load(s, &data))
                .unwrap_or_else(|t| trapped(t));
            result_json(&r, |()| Value::Null)
        }
        "snapshot.apply-delta" => {
            step.only(&["delta", "raw", "raw-hex"]);
            let data = payload(step, "delta");
            let r = rc
                .call(|b, s| b.site_module_snapshot().call_apply_delta(s, &data))
                .unwrap_or_else(|t| trapped(t));
            result_json(&r, |()| Value::Null)
        }
        "snapshot.enter-call" => {
            step.only(&["module-id", "instance"]);
            let caller = Caller {
                module_id: step.string("module-id"),
                instance: step.opt_string("instance"),
            };
            rc.call(|b, s| b.site_module_snapshot().call_enter_call(s, &caller))
                .unwrap_or_else(|t| trapped(t));
            Value::Null
        }
        "snapshot.exit-call" => {
            step.only(&[]);
            let ds = rc
                .call(|b, s| b.site_module_snapshot().call_exit_call(s))
                .unwrap_or_else(|t| trapped(t));
            diagnostics_json(&ds)
        }
        "diagnostics.report" => {
            step.only(&["diagnostic"]);
            let d = diagnostic_from(step, repetition);
            rc.call(|b, s| b.site_module_diagnostics().call_report(s, &d))
                .unwrap_or_else(|t| trapped(t));
            Value::Null
        }
        "site.get" => {
            step.only(&["id"]);
            let id = step.string("id");
            let e = rc
                .call(|b, s| b.site_module_site().call_get(s, &id))
                .unwrap_or_else(|t| trapped(t));
            e.as_ref().map_or(Value::Null, summary_json)
        }
        "site.find" => {
            step.only(&["query"]);
            let q = query_from(step);
            let found = rc
                .call(|b, s| b.site_module_site().call_find(s, &q))
                .unwrap_or_else(|t| trapped(t));
            Value::Array(found.iter().map(summary_json).collect())
        }
        "site.header" => {
            step.only(&["id"]);
            let id = step.string("id");
            let h = rc
                .call(|b, s| b.site_module_site().call_header(s, &id))
                .unwrap_or_else(|t| trapped(t));
            h.map_or(Value::Null, Value::String)
        }
        "site.config" => {
            step.only(&[]);
            let c = rc
                .call(|b, s| b.site_module_site().call_config(s))
                .unwrap_or_else(|t| trapped(t));
            Value::String(c)
        }
        "build.publish-view" => {
            step.only(&[]);
            let r = rc
                .call(|b, s| b.site_module_build().call_publish_view(s))
                .unwrap_or_else(|t| trapped(t));
            result_json(&r, publish_files_json)
        }
        "content.plain-text" => {
            step.only(&["src", "profile"]);
            let (src, p) = (step.string("src"), profile_from(step));
            let t = rc
                .call(|b, s| b.site_module_content().call_plain_text(s, &src, p))
                .unwrap_or_else(|t| trapped(t));
            Value::String(t)
        }
        "editor.parse-entry" => {
            step.only(&["source"]);
            let src = step.string("source");
            let r = rc
                .call(|b, s| b.site_module_editor().call_parse_entry(s, &src))
                .unwrap_or_else(|t| trapped(t));
            result_json(&r, |m| Value::String(m.clone()))
        }
        "editor.serialize-entry" => {
            step.only(&["model"]);
            let model = step.string("model");
            let r = rc
                .call(|b, s| b.site_module_editor().call_serialize_entry(s, &model))
                .unwrap_or_else(|t| trapped(t));
            result_json(&r, |src| Value::String(src.clone()))
        }
        "editor.render-preview" => {
            step.only(&["id"]);
            let id = step.string("id");
            let r = rc
                .call(|b, s| b.site_module_editor().call_render_preview(s, &id))
                .unwrap_or_else(|t| trapped(t));
            result_json(&r, output_json)
        }
        "build.assemble-page" => {
            step.only(&["id", "output", "resources"]);
            let (id, out, files) = (
                step.string("id"),
                output_from(step),
                shared_files_from(step),
            );
            let r = rc
                .call(|b, s| {
                    b.site_module_build()
                        .call_assemble_page(s, &id, &out, &files)
                })
                .unwrap_or_else(|t| trapped(t));
            result_json(&r, assembled_json)
        }
        "build.fragments" => {
            step.only(&["id"]);
            let id = step.string("id");
            let r = rc
                .call(|b, s| b.site_module_build().call_fragments(s, &id))
                .unwrap_or_else(|t| trapped(t));
            result_json(&r, |j| j.clone().map_or(Value::Null, Value::String))
        }
        other => step.fail(&format!("unknown call {other:?}")),
    }
}

/// Runs a case in a fresh render-core instance (a new Store) and returns
/// its output: one canonical JSON line per step.
fn run_case(engine: &HostEngine, component: &Component, case: &Case) -> Vec<u8> {
    let mut rc = RenderCoreHost::new(engine, component).unwrap();
    let steps = case
        .json
        .get("steps")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("case {}: no `steps` array", case.name));
    let mut lines = Vec::with_capacity(steps.len());
    for (index, raw) in steps.iter().enumerate() {
        let Some(args) = raw.as_object() else {
            panic!("case {} step {index}: not an object", case.name)
        };
        let call = args
            .get("call")
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("case {} step {index}: no `call`", case.name));
        let step = Step {
            case: &case.name,
            index,
            call,
            args,
        };
        let result = match args.get("repeat") {
            None => run_step(&mut rc, &step, 0),
            Some(n) => {
                let n = n.as_u64().unwrap_or_else(|| step.fail("bad `repeat`"));
                Value::Array((0..n).map(|i| run_step(&mut rc, &step, i)).collect())
            }
        };
        let mut line = String::new();
        canonical(&json!({ "call": call, "result": result }), &mut line);
        lines.push(line);
    }
    assert_eq!(
        rc.rebuilds(),
        0,
        "case {}: render-core was rebuilt after a trap",
        case.name
    );
    format!("[\n{}\n]\n", lines.join(",\n")).into_bytes()
}

/// One run over the whole corpus: a new engine, the component compiled
/// again, and a fresh instance for every case.
fn run_corpus(cases: &[Case]) -> Vec<Vec<u8>> {
    let engine = HostEngine::new().unwrap();
    let component = Component::new(engine.engine(), common::render_core_wasm()).unwrap();
    cases
        .iter()
        .map(|case| run_case(&engine, &component, case))
        .collect()
}

/// The corpus, run twice (01 §3.6 item 4a). Shared by the tests.
struct Runs {
    cases: Vec<Case>,
    first: Vec<Vec<u8>>,
    second: Vec<Vec<u8>>,
}

fn runs() -> &'static Runs {
    static RUNS: OnceLock<Runs> = OnceLock::new();
    RUNS.get_or_init(|| {
        let cases = load_cases();
        let first = run_corpus(&cases);
        let second = run_corpus(&cases);
        Runs {
            cases,
            first,
            second,
        }
    })
}

// --- Generated site --------------------------------------------------------------

/// SplitMix64: a fixed, portable sequence for a seed (no `rand`, 01 §1.2).
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(n).unwrap()).unwrap()
    }

    fn between(&mut self, lo: usize, hi: usize) -> usize {
        lo + self.below(hi - lo + 1)
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[self.below(xs.len())]
    }
}

const SECTIONS: &[&str] = &[
    "blog",
    "notes",
    "food",
    "travel",
    "日記",
    "caf\u{e9}",
    "مدونة",
];
const SUBFOLDERS: &[&str] = &["2025", "2026", "archive"];
const MODULES: &[&str] = &[
    "core.blog@1",
    "core.page@1",
    "me.recipe@1",
    "core.blog",
    "core.page@2",
];
const TAGS: &[&str] = &[
    "rust",
    "wasm",
    "web",
    "日本語",
    "عربي",
    "\u{e9}moji🎉",
    "notes",
    "z",
];
const WORDS: &[&str] = &[
    "margins",
    "Caf\u{e9}",
    "Cafe\u{301}",
    "東京",
    "数据",
    "😀",
    "👍🏽",
    "👩‍👩‍👧",
    "🇯🇵",
    "שלום",
    "مرحبا",
    "\u{200f}rtl\u{200f}",
    "na\u{ef}ve",
    "Straße",
    "\u{1c5}emal",
    "ΣΊΣΥΦΟΣ",
    "*bold*",
    "`code`",
    "x^2",
];

fn words(rng: &mut SplitMix64, lo: usize, hi: usize) -> String {
    (0..rng.between(lo, hi))
        .map(|_| rng.pick(WORDS))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A site of `n` entries from `seed`, as a snapshot (01 §3.5, DEC-21).
/// Varied modules, dates, drafts, tags, series and parts, namespaces,
/// Unicode text, media and files; a few entries without an ID and a few
/// duplicate IDs. Same seed, same bytes, on every platform.
fn generated_snapshot(seed: u64, n: usize, profile: &str) -> Vec<u8> {
    let mut rng = SplitMix64(seed);
    let mut entries = Vec::with_capacity(n);
    let mut files = vec![
        "_source/_site/config.toml".to_owned(),
        "_source/media/cover.png".to_owned(),
        "_source/media/unused.png".to_owned(),
    ];
    for i in 0..n {
        let mut folder = format!("_source/{}", rng.pick(SECTIONS));
        if rng.chance(20) {
            folder = format!("{folder}/{}", rng.pick(SUBFOLDERS));
        }
        let path = format!("{folder}/e{i:03}.md");
        let module = rng.pick(MODULES);
        let mut front = String::new();
        if i % 53 != 52 {
            let id = if i % 67 == 66 { i / 2 } else { i };
            front.push_str(&format!("id = 'g{id:03}'\n"));
        }
        front.push_str(&format!("module = '{module}'\n"));
        if rng.chance(85) {
            let (y, m, d) = (
                rng.between(2019, 2026),
                rng.between(1, 12),
                rng.between(1, 28),
            );
            front.push_str(&format!("date = {y}-{m:02}-{d:02}"));
            if rng.chance(30) {
                let (h, min) = (rng.between(0, 23), rng.between(0, 59));
                let zone = if rng.chance(50) { "Z" } else { "+05:30" };
                front.push_str(&format!("T{h:02}:{min:02}:00{zone}"));
            }
            front.push('\n');
        }
        if rng.chance(10) {
            front.push_str("draft = true\n");
        } else if rng.chance(5) {
            front.push_str("draft = false\n");
        }
        let mut tags: Vec<&str> = Vec::new();
        for _ in 0..rng.below(4) {
            let t = rng.pick(TAGS);
            if !tags.contains(&t) {
                tags.push(t);
            }
        }
        if !tags.is_empty() {
            let quoted: Vec<String> = tags.iter().map(|t| format!("'{t}'")).collect();
            front.push_str(&format!("tags = [{}]\n", quoted.join(", ")));
        }
        if rng.chance(25) {
            front.push_str(&format!("series = 's{}'\n", rng.between(1, 5)));
            let p = rng.between(1, 20);
            if rng.chance(30) {
                front.push_str(&format!("part = {p}.5\n"));
            } else {
                front.push_str(&format!("part = {p}\n"));
            }
        }
        if rng.chance(30) {
            front.push_str(&format!("rating = {}\n", rng.between(1, 5)));
        }
        if rng.chance(10) {
            front.push_str(&format!("image = 'cover-{i}.png'\n"));
            if rng.chance(50) {
                files.push(format!("{folder}/cover-{i}.png"));
            }
        }
        if module.starts_with("me.recipe") {
            front.push_str(&format!(
                "\n[recipe]\nserves = {}\ntime = '{} min'\n",
                rng.between(2, 8),
                rng.between(5, 90)
            ));
        }
        let mut source = format!(
            "+++\n{front}+++\n::: title\n{}\n:::\n",
            words(&mut rng, 1, 4)
        );
        if rng.chance(30) {
            source.push_str(&format!("::: subtitle\n{}\n:::\n", words(&mut rng, 1, 3)));
        }
        let mut body = format!("Text {i}. {}", words(&mut rng, 0, 6));
        if rng.chance(30) {
            body.push_str(&format!("\n\n![figure](img-{i}.png)"));
            if rng.chance(70) {
                files.push(format!("{folder}/img-{i}.png"));
            }
        }
        if rng.chance(10) {
            body.push_str("\n\n![remote](https://example.org/x.png)");
        }
        source.push_str(&format!("::: body\n{body}\n:::\n"));
        entries.push(json!({ "path": path, "source": source }));
    }
    serde_json::to_vec(&json!({
        "version": 1,
        "profile": profile,
        "entries": entries,
        "config": "url = \"https://example.org/\"\ntitle = \"Generated\"\nlang = \"en\"\n\
                   citation-style = \"apa\"\ndefault-image = \"media/cover.png\"\n",
        "lock": null,
        "manifests": [],
        "files": files,
    }))
    .unwrap()
}

// --- Expected hashes ---------------------------------------------------------------

fn read_expected() -> BTreeMap<String, String> {
    let path = expected_path();
    let text = fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e}. Write it with `UPDATE_GOLDEN=1 cargo test -p module-host \
             --test determinism --locked` and review the diff.",
            path.display()
        )
    });
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn write_expected(hashes: &BTreeMap<String, String>) {
    let lines: Vec<String> = hashes
        .iter()
        .map(|(case, hash)| format!("  {}: \"{hash}\"", serde_json::to_string(case).unwrap()))
        .collect();
    fs::write(expected_path(), format!("{{\n{}\n}}\n", lines.join(",\n"))).unwrap();
}

/// Writes a case's output to `target/determinism/<case>.json`.
fn write_output(case: &str, out: &[u8]) {
    let dir = failure_dir();
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(format!("{case}.json")), out).unwrap();
}

/// Short hashes of each output line, to find the step that differs.
fn step_hashes(output: &[u8]) -> String {
    let text = std::str::from_utf8(output).unwrap();
    text.lines()
        .filter(|l| l.starts_with('{'))
        .enumerate()
        .map(|(i, l)| {
            let l = l.strip_suffix(',').unwrap_or(l);
            format!("    step {i}: {}", &sha256_hex(l.as_bytes())[..12])
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// --- Tests -------------------------------------------------------------------------

/// 01 §3.6 item 4a: fresh instances (a new Engine, Store and instance, the
/// component compiled again) give byte-identical outputs for every case.
#[test]
fn s3_6_item_4a_fresh_instances_give_identical_outputs() {
    let runs = runs();
    let mut differ = Vec::new();
    for ((case, a), b) in runs.cases.iter().zip(&runs.first).zip(&runs.second) {
        if a != b {
            let dir = failure_dir();
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(format!("{}.run-1.json", case.name)), a).unwrap();
            fs::write(dir.join(format!("{}.run-2.json", case.name)), b).unwrap();
            differ.push(case.name.clone());
        }
    }
    assert!(
        differ.is_empty(),
        "two fresh runs differ for {differ:?}; both outputs are in target/determinism/"
    );
}

/// 01 §3.6 item 4b (decision H): each case's output hash equals the
/// committed one, on every OS that runs this. `UPDATE_GOLDEN=1` rewrites
/// `tests/determinism/expected.json`.
#[test]
fn s3_6_item_4b_outputs_match_committed_hashes() {
    let runs = runs();
    let actual: BTreeMap<String, String> = runs
        .cases
        .iter()
        .zip(&runs.first)
        .map(|(case, out)| (case.name.clone(), sha256_hex(out)))
        .collect();
    if std::env::var("UPDATE_GOLDEN").is_ok_and(|v| v == "1") {
        write_expected(&actual);
        // The outputs the new hashes stand for, for the review.
        for (case, out) in runs.cases.iter().zip(&runs.first) {
            write_output(&case.name, out);
        }
        eprintln!(
            "UPDATE_GOLDEN=1: wrote {} hashes to {} and the outputs to {}; review them",
            actual.len(),
            expected_path().display(),
            failure_dir().display()
        );
        return;
    }
    let expected = read_expected();
    let mut failures = Vec::new();
    for (case, out) in runs.cases.iter().zip(&runs.first) {
        let hash = &actual[&case.name];
        match expected.get(&case.name) {
            Some(want) if want == hash => {}
            want => {
                write_output(&case.name, out);
                failures.push(format!(
                    "  {}: expected {}, got {hash}\n{}",
                    case.name,
                    want.map_or("(no entry)", String::as_str),
                    step_hashes(out)
                ));
            }
        }
    }
    for name in expected.keys() {
        if !actual.contains_key(name) {
            failures.push(format!("  {name}: in expected.json, but no case file"));
        }
    }
    assert!(
        failures.is_empty(),
        "determinism outputs differ from tests/determinism/expected.json \
         (actual outputs in target/determinism/; if the change is intended, \
         run with UPDATE_GOLDEN=1 and review the diff):\n{}",
        failures.join("\n")
    );
}

/// The output format itself: sorted keys, no whitespace, and no floats.
#[test]
fn canonical_json_sorts_keys_and_keeps_integers() {
    let mut out = String::new();
    canonical(
        &json!({"b": [1, -2, u64::MAX], "a": {"é": null, "z": true}, "A": "\u{301}\n\""}),
        &mut out,
    );
    assert_eq!(
        out,
        "{\"A\":\"\u{301}\\n\\\"\",\"a\":{\"z\":true,\"é\":null},\"b\":[1,-2,18446744073709551615]}"
    );
    let mut nan = String::new();
    canonical(&f64_json(f64::NAN), &mut nan);
    assert_eq!(nan, "{\"f64-bits\":\"0x7ff8000000000000\"}");
}

#[test]
#[should_panic(expected = "a float reached the determinism output")]
fn canonical_json_refuses_floats() {
    canonical(&json!({"part": 2.5}), &mut String::new());
}

/// The generated site depends only on its seed.
#[test]
fn generated_site_is_a_function_of_its_seed() {
    let a = generated_snapshot(7, 500, "editor");
    assert_eq!(a, generated_snapshot(7, 500, "editor"));
    assert_ne!(a, generated_snapshot(8, 500, "editor"));
    let v: Value = serde_json::from_slice(&a).unwrap();
    assert_eq!(v["entries"].as_array().unwrap().len(), 500);
}

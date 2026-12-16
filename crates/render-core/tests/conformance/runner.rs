//! The Rust conformance runner (AN6; spec §5.2, §5.6, §5.8; DEC-15; 01 §3.6
//! item 1). It runs every `.case` file of the annotation spec through a
//! [`Backend`] (render-core natively, or `render-core.wasm` in wasmtime) and
//! checks what the reference checker's `check_case` checks, with every value
//! taken from render-core's real outputs:
//!
//! - from `parse-entry`: validity, error and warning codes, `numbers`,
//!   `anchors`;
//! - from `render-preview` (the article, spec §3.2): `markers`, `focus`,
//!   `segments`, `notes_html`, `notes_order`, `html_has`, `html_lacks`,
//!   `bibliography`, `excerpts` ([`excerpts`]), and `meta` from its head;
//! - from the model's derived citations, cross-checked against the article
//!   ([`cites`]): `cites`, `citation_list` and `cite_groups`;
//! - automatically on every valid case: the AN12 self-check (spec §3.1),
//!   `content.annotated` against `render-preview`, RT2 and RT3 (spec §4.7)
//!   and the canonical form.
//!
//! Every call and its full output also go into a transcript, which must be
//! byte-identical between the two backends (spec §5.8).
//!
//! This file is shared: `cargo test -p render-core --test conformance`
//! includes it natively, and `module-host`'s `conformance_wasm` test
//! includes it by path, so it uses render-core only through [`Backend`].

#[path = "backend.rs"]
pub mod backend;
#[path = "case.rs"]
pub mod case;
#[path = "cites.rs"]
pub mod cites;
#[path = "deferrals.rs"]
pub mod deferrals;
#[path = "excerpts.rs"]
pub mod excerpts;
#[path = "fragments.rs"]
pub mod fragments;
#[path = "html.rs"]
pub mod html;
#[path = "model.rs"]
pub mod model;
#[path = "native.rs"]
pub mod native;
#[path = "report.rs"]
pub mod report;
#[path = "views.rs"]
pub mod views;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use backend::{Annotated, Backend, Diag, Output, Page, Query, Severity};
use case::Case;
use model::{Flat, SPAN_PARTS};
use views::Views;

/// The cases' folder, from a crate two levels below the workspace root
/// (`crates/<name>`).
pub fn cases_dir(manifest_dir: &str) -> PathBuf {
    Path::new(manifest_dir).join("../../planning/design/annotation_ref/cases")
}

// --- Results -------------------------------------------------------------------

/// What one check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// It holds.
    Pass,
    /// It doesn't: expected versus got.
    Fail(String),
    /// A [`deferrals::DEFERRED_KEYS`] key: not checked until that phase.
    Skipped(u8),
}

/// One check of one case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// `errors`, `markers`, `rt`, … ([`deferrals`] lists them).
    pub key: String,
    /// Its outcome.
    pub outcome: Outcome,
}

/// One case's checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseReport {
    /// The case's file name without `.case`.
    pub name: String,
    /// Its `covers` IDs.
    pub covers: Vec<String>,
    /// Its checks, in a fixed order.
    pub checks: Vec<Check>,
}

/// One run over every case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// `native` or `wasm`.
    pub backend: &'static str,
    /// The cases, in file-name order.
    pub cases: Vec<CaseReport>,
    /// Every call and its full output, in case order.
    pub transcript: String,
}

// --- Transcript ----------------------------------------------------------------

/// A JSON string literal (deterministic, no dependency on a serializer).
pub fn js(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn js_opt(s: Option<&str>) -> String {
    s.map_or_else(|| "null".to_owned(), js)
}

fn js_list(items: &[String]) -> String {
    let inner: Vec<String> = items.iter().map(|s| js(s)).collect();
    format!("[{}]", inner.join(","))
}

fn diag_text(d: &Diag) -> String {
    format!(
        "{{\"severity\":{},\"code\":{},\"message\":{},\"entry\":{},\"part\":{},\"field\":{},\"range\":{}}}",
        js(d.severity.as_str()),
        js(&d.code),
        js(&d.message),
        js_opt(d.entry.as_deref()),
        js_opt(d.part.as_deref()),
        js_opt(d.field.as_deref()),
        d.range
            .map_or_else(|| "null".to_owned(), |(a, b)| format!("[{a},{b}]")),
    )
}

fn diags_text(ds: &[Diag]) -> String {
    let inner: Vec<String> = ds.iter().map(diag_text).collect();
    format!("[{}]", inner.join(","))
}

fn query_text(q: &Query) -> String {
    let where_eq: Vec<String> = q
        .where_eq
        .iter()
        .map(|(k, v)| format!("[{},{}]", js(k), js(v)))
        .collect();
    format!(
        "{{\"modules\":{},\"path-prefix\":{},\"tags-all\":{},\"series\":{},\"where-eq\":[{}],\"order-by\":{},\"limit\":{}}}",
        js_list(&q.modules),
        js_opt(q.path_prefix.as_deref()),
        js_list(&q.tags_all),
        js_opt(q.series.as_deref()),
        where_eq.join(","),
        js_list(&q.order_by),
        q.limit.map_or_else(|| "null".to_owned(), |n| n.to_string()),
    )
}

fn output_text(o: &Output) -> String {
    let page = o.page.as_ref().map_or_else(
        || "null".to_owned(),
        |p| {
            let h = &p.head;
            format!(
                "{{\"main\":{},\"head\":{{\"title\":{},\"description\":{},\"image\":{},\"image-alt\":{},\"published\":{},\"modified\":{}}},\"libraries\":{},\"search-index\":{}}}",
                js(&p.main),
                js(&h.title),
                js_opt(h.description.as_deref()),
                js_opt(h.image.as_deref()),
                js_opt(h.image_alt.as_deref()),
                js_opt(h.published.as_deref()),
                js_opt(h.modified.as_deref()),
                js_list(&p.libraries),
                p.search_index
                    .as_ref()
                    .map_or_else(|| "null".to_owned(), query_text),
            )
        },
    );
    let aux: Vec<String> = o
        .aux_files
        .iter()
        .map(|(name, bytes)| {
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            format!("[{},{}]", js(name), js(&hex))
        })
        .collect();
    format!("{{\"page\":{page},\"aux-files\":[{}]}}", aux.join(","))
}

fn annotated_text(a: &Annotated) -> String {
    format!(
        "{{\"header\":{},\"body\":{},\"notes\":{},\"citations\":{},\"bibliography\":{},\"numbers\":{},\"plain-title\":{},\"plain-summary\":{}}}",
        js(&a.header),
        js(&a.body),
        js(&a.notes),
        js_opt(a.citations.as_deref()),
        js_opt(a.bibliography.as_deref()),
        js(&a.numbers),
        js(&a.plain_title),
        js(&a.plain_summary),
    )
}

/// A backend that writes each call and its full output to the transcript.
struct Rec<'a> {
    backend: &'a mut dyn Backend,
    log: String,
}

impl Rec<'_> {
    fn line<T>(
        &mut self,
        call: &str,
        input: &str,
        r: &Result<T, Vec<Diag>>,
        ok: impl Fn(&T) -> String,
    ) {
        let shown = match r {
            Ok(v) => format!("ok {}", ok(v)),
            Err(ds) => format!("err {}", diags_text(ds)),
        };
        self.log.push_str(&format!("{call}({input}) -> {shown}\n"));
    }

    fn load(&mut self, input: &str, data: &[u8]) -> Result<(), Vec<Diag>> {
        let r = self.backend.load(data);
        self.line("snapshot.load", input, &r, |_| "()".to_owned());
        r
    }

    fn parse_entry(&mut self, input: &str, source: &str) -> Result<String, Vec<Diag>> {
        let r = self.backend.parse_entry(source);
        self.line("editor.parse-entry", input, &r, |s| js(s));
        r
    }

    fn serialize_entry(&mut self, input: &str, model: &str) -> Result<String, Vec<Diag>> {
        let r = self.backend.serialize_entry(model);
        self.line("editor.serialize-entry", input, &r, |s| js(s));
        r
    }

    fn render_preview(&mut self, id: &str) -> Result<Output, Vec<Diag>> {
        let r = self.backend.render_preview(id);
        self.line("editor.render-preview", &js(id), &r, output_text);
        r
    }

    fn annotated(
        &mut self,
        input: &str,
        parts: &[(String, String)],
    ) -> Result<Annotated, Vec<Diag>> {
        let r = self.backend.annotated(parts, None);
        self.line("content.annotated", input, &r, annotated_text);
        r
    }

    fn embed(&mut self, entry: &str, anchor: &str) -> Result<String, Vec<Diag>> {
        let r = self.backend.embed(entry, anchor);
        let input = format!("{}, {}", js(entry), js(anchor));
        self.line("transclusion.embed", &input, &r, |s| js(s));
        r
    }
}

// --- Helpers -------------------------------------------------------------------

/// Error codes of a refusal, sorted and unique (`check_case`'s `errors`).
fn error_codes(ds: &[Diag]) -> Vec<String> {
    let set: BTreeSet<&str> = ds
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.code.as_str())
        .collect();
    set.into_iter().map(str::to_owned).collect()
}

fn diag_summary(ds: &[Diag]) -> String {
    let lines: Vec<String> = ds
        .iter()
        .map(|d| format!("{} {}", d.code, d.message))
        .collect();
    lines.join("; ")
}

fn sorted_strings(v: Option<&Value>) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    if let Some(v) = v {
        for x in v.as_array().ok_or_else(|| format!("not a list: {v}"))? {
            out.push(
                x.as_str()
                    .ok_or_else(|| format!("not a string: {x}"))?
                    .to_owned(),
            );
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// The first line where two texts differ.
pub fn text_diff(got: &str, want: &str) -> String {
    let (g, w): (Vec<&str>, Vec<&str>) = (got.split('\n').collect(), want.split('\n').collect());
    for i in 0..g.len().max(w.len()) {
        let (a, b) = (g.get(i), w.get(i));
        if a != b {
            return format!(
                "line {}: got {}, expected {}",
                i + 1,
                a.map_or_else(|| "<end>".to_owned(), |s| js(s)),
                b.map_or_else(|| "<end>".to_owned(), |s| js(s)),
            );
        }
    }
    "identical".to_owned()
}

/// The first place two JSON values differ, as a JSON pointer.
pub fn value_diff(got: &Value, want: &Value, at: &str) -> Option<String> {
    match (got, want) {
        (Value::Object(a), Value::Object(b)) => {
            let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            keys.into_iter().find_map(|k| {
                let at = format!("{at}/{k}");
                match (a.get(k), b.get(k)) {
                    (Some(x), Some(y)) => value_diff(x, y, &at),
                    (x, y) => Some(format!(
                        "{at}: got {}, expected {}",
                        x.map_or_else(|| "nothing".to_owned(), Value::to_string),
                        y.map_or_else(|| "nothing".to_owned(), Value::to_string),
                    )),
                }
            })
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => a
            .iter()
            .zip(b)
            .enumerate()
            .find_map(|(i, (x, y))| value_diff(x, y, &format!("{at}/{i}"))),
        _ if got == want => None,
        _ => Some(format!(
            "{}: got {got}, expected {want}",
            if at.is_empty() { "/" } else { at }
        )),
    }
}

pub fn compare(got: &Value, want: &Value) -> Result<(), String> {
    match value_diff(got, want, "") {
        None => Ok(()),
        Some(d) => Err(format!("got {got}, expected {want} (first difference {d})")),
    }
}

/// The site config for a case's citation style (B4).
fn config(style: &str) -> String {
    format!(
        "url = \"https://example.org/\"\ntitle = \"Conformance\"\nlang = \"en\"\ncitation-style = \"{style}\"\n"
    )
}

/// A snapshot with the one entry (phase 08 decision C).
fn snapshot(case: &Case, source: &str) -> Result<Vec<u8>, String> {
    let path = format!("_source/conformance/{}.md", case.name.replace('_', "-"));
    serde_json::to_vec(&json!({
        "version": 1,
        "profile": "editor",
        "entries": [{"path": path, "source": source}],
        "config": config(case.style()),
        "lock": null,
        "manifests": [],
        "files": [],
    }))
    .map_err(|e| format!("cannot write the snapshot: {e}"))
}

/// A parse-entry result: `{"model", "diagnostics"}`.
#[derive(Debug, Clone)]
struct Parsed {
    model: Value,
    warnings: Vec<String>,
    codes: Vec<String>,
}

fn read_parsed(json: &str) -> Result<Parsed, String> {
    let v: Value =
        serde_json::from_str(json).map_err(|e| format!("parse-entry gave invalid JSON: {e}"))?;
    let model = v
        .get("model")
        .cloned()
        .ok_or("parse-entry's result has no \"model\"")?;
    let diags = v
        .get("diagnostics")
        .and_then(Value::as_array)
        .ok_or("parse-entry's result has no \"diagnostics\" list")?;
    let mut warnings = BTreeSet::new();
    let mut codes = BTreeSet::new();
    for d in diags {
        let code = d
            .get("code")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("a diagnostic without a code: {d}"))?;
        codes.insert(code.to_owned());
        if d.get("severity").and_then(Value::as_str) == Some("warning") {
            warnings.insert(code.to_owned());
        }
    }
    Ok(Parsed {
        model,
        warnings: warnings.into_iter().collect(),
        codes: codes.into_iter().collect(),
    })
}

fn head_meta(p: &Page) -> Value {
    let h = &p.head;
    let mut m = Map::new();
    m.insert("title".to_owned(), json!(h.title));
    m.insert(
        "description".to_owned(),
        json!(h.description.clone().unwrap_or_default()),
    );
    if let Some(image) = &h.image {
        m.insert("image".to_owned(), json!(image));
        m.insert(
            "image_alt".to_owned(),
            json!(h.image_alt.clone().unwrap_or_default()),
        );
    }
    if let Some(d) = &h.published {
        m.insert("published".to_owned(), json!(d));
    }
    if let Some(d) = &h.modified {
        m.insert("modified".to_owned(), json!(d));
    }
    Value::Object(m)
}

// --- Checks ----------------------------------------------------------------

/// The keys a valid case gets, in report order; expectation keys only when
/// the case has them.
const VALID_KEYS: [&str; 22] = [
    "valid",
    "warnings",
    "numbers",
    "anchors",
    "markers",
    "focus",
    "segments",
    "notes_html",
    "notes_order",
    "meta",
    "html_has",
    "html_lacks",
    "cites",
    "citation_list",
    "bibliography",
    "cite_groups",
    "excerpts",
    "fragments",
    "an12",
    "annotated",
    "rt",
    "canonical",
];

/// Keys checked on every valid case, whether or not the case names them.
const AUTO_KEYS: [&str; 5] = ["valid", "warnings", "an12", "annotated", "rt"];

/// Collects one case's outcomes and fills in the keys a failed step left
/// unchecked.
struct Checks {
    planned: Vec<String>,
    results: BTreeMap<String, Outcome>,
}

impl Checks {
    fn new() -> Self {
        Checks {
            planned: Vec::new(),
            results: BTreeMap::new(),
        }
    }

    fn plan(&mut self, key: &str) {
        if !self.planned.iter().any(|k| k == key) {
            self.planned.push(key.to_owned());
        }
    }

    fn set(&mut self, key: &str, r: Result<(), String>) {
        self.plan(key);
        let outcome = match r {
            Ok(()) => Outcome::Pass,
            Err(m) => Outcome::Fail(m),
        };
        self.results.insert(key.to_owned(), outcome);
    }

    /// Every planned key without a result fails with `why`.
    fn block(&mut self, why: &str) {
        for key in &self.planned {
            self.results
                .entry(key.clone())
                .or_insert_with(|| Outcome::Fail(format!("not checked: {why}")));
        }
    }

    fn finish(mut self, extra: Vec<Check>) -> Vec<Check> {
        self.block("no result (runner bug)");
        let mut out: Vec<Check> = self
            .planned
            .iter()
            .map(|k| Check {
                key: k.clone(),
                outcome: self.results.remove(k).unwrap_or(Outcome::Pass),
            })
            .collect();
        out.extend(extra);
        out
    }
}

/// One case's run.
struct CaseRun<'c, 'r, 'b> {
    case: &'c Case,
    rec: &'r mut Rec<'b>,
    checks: Checks,
}

/// A rendered entry: the page and its views.
struct Rendered {
    page: Page,
    views: Result<Views, String>,
}

impl CaseRun<'_, '_, '_> {
    fn fallback_id(&self) -> String {
        format!("conformance-{}", self.case.name.replace('_', "-"))
    }

    /// Loads a snapshot holding `src` (with an `id`) and renders it.
    fn render(&mut self, label: &str, src: &str, flat: Option<&Flat>) -> Result<Rendered, String> {
        let (with_id, id) = case::with_id(src, &self.fallback_id());
        let snap = snapshot(self.case, &with_id)?;
        self.rec
            .load(&format!("snapshot({label})"), &snap)
            .map_err(|ds| format!("snapshot.load refused it: {}", diag_summary(&ds)))?;
        let out = self
            .rec
            .render_preview(&id)
            .map_err(|ds| format!("render-preview failed: {}", diag_summary(&ds)))?;
        let page = out.page.ok_or("render-preview returned no page")?;
        let views = match flat {
            Some(flat) => views::derive(&page.main, &flat.info),
            None => Err("the model could not be read".to_owned()),
        };
        Ok(Rendered { page, views })
    }

    fn invalid_parse(&mut self, src: &str, exp: &Map<String, Value>) {
        self.checks.plan("errors");
        let want = match sorted_strings(exp.get("errors")) {
            Ok(w) => w,
            Err(e) => {
                return self
                    .checks
                    .set("errors", Err(format!("bad expectation: {e}")));
            }
        };
        let r = match self.rec.parse_entry("source", src) {
            Ok(_) => Err(format!("expected errors {want:?}, but the entry validated")),
            Err(ds) => {
                let got = error_codes(&ds);
                if got == want {
                    Ok(())
                } else {
                    Err(format!(
                        "errors {got:?}, expected {want:?} ({})",
                        diag_summary(&ds)
                    ))
                }
            }
        };
        self.checks.set("errors", r);
    }

    fn model_case(&mut self, exp: &Map<String, Value>) {
        let valid = exp.get("valid").and_then(Value::as_bool) == Some(true);
        self.checks.plan("model");
        self.checks.plan(if valid { "serialize" } else { "errors" });
        let built = self.build_model();
        let json = match built {
            Ok(json) => {
                self.checks.set("model", Ok(()));
                json
            }
            Err(e) => {
                self.checks.set("model", Err(e));
                if valid {
                    self.plan_valid(exp);
                }
                return self.checks.block("the model could not be built");
            }
        };
        let r = self.rec.serialize_entry("model(coverage)", &json);
        if !valid {
            let want = sorted_strings(exp.get("errors")).unwrap_or_default();
            let r = match r {
                Ok(_) => Err(format!(
                    "expected errors {want:?}, but serialize-entry accepted the model"
                )),
                Err(ds) => {
                    let got = error_codes(&ds);
                    if got == want {
                        Ok(())
                    } else {
                        Err(format!(
                            "errors {got:?}, expected {want:?} ({})",
                            diag_summary(&ds)
                        ))
                    }
                }
            };
            return self.checks.set("errors", r);
        }
        self.plan_valid(exp);
        match r {
            Ok(source) => {
                let r = match self.case.section("canonical") {
                    Some(want) if source != want => Err(format!(
                        "the serialized model differs from the case's canonical form: {}",
                        text_diff(&source, want)
                    )),
                    _ => Ok(()),
                };
                self.checks.set("serialize", r);
                self.valid(&source, exp);
            }
            Err(ds) => {
                self.checks.set(
                    "serialize",
                    Err(format!(
                        "serialize-entry refused the model: {}",
                        diag_summary(&ds)
                    )),
                );
                self.checks.block("serialize-entry refused the model");
            }
        }
    }

    /// The model of a model case: the source without its notes, parsed;
    /// then the notes as plain text and the coverage (spec §5.4).
    fn build_model(&mut self) -> Result<String, String> {
        let src = self.case.section("source").ok_or("no source section")?;
        let cov =
            model::parse_coverage(self.case.section("coverage").ok_or("no coverage section")?)?;
        let (without, notes) = case::remove_part(src, "notes")?;
        let notes = case::note_definitions(notes.as_deref().unwrap_or_default())?;
        let parsed = self
            .rec
            .parse_entry("source without notes", &without)
            .map_err(|ds| {
                format!(
                    "parse-entry refused the source without notes: {}",
                    diag_summary(&ds)
                )
            })?;
        let mut m = read_parsed(&parsed)?.model;
        model::put_notes(&mut m, &notes)?;
        model::apply_coverage(&mut m, &cov)?;
        serde_json::to_string(&m).map_err(|e| format!("cannot write the model: {e}"))
    }

    fn plan_valid(&mut self, exp: &Map<String, Value>) {
        for key in VALID_KEYS {
            let canonical = key == "canonical"
                && (self.case.canonical_yes() || self.case.section("canonical").is_some());
            if AUTO_KEYS.contains(&key) || canonical || exp.contains_key(key) {
                self.checks.plan(key);
            }
        }
    }

    fn valid(&mut self, src: &str, exp: &Map<String, Value>) {
        self.plan_valid(exp);
        let parsed = self
            .rec
            .parse_entry("source", src)
            .map_err(|ds| format!("unexpected errors: {}", diag_summary(&ds)))
            .and_then(|json| read_parsed(&json));
        let parsed = match parsed {
            Ok(p) => {
                self.checks.set("valid", Ok(()));
                p
            }
            Err(e) => {
                self.checks.set("valid", Err(e));
                return self.checks.block("parse-entry refused the source");
            }
        };
        let want = sorted_strings(exp.get("warnings"));
        self.checks.set(
            "warnings",
            want.and_then(|w| {
                if parsed.warnings == w {
                    Ok(())
                } else {
                    Err(format!("warnings {:?}, expected {w:?}", parsed.warnings))
                }
            }),
        );
        if let Some(want) = exp.get("numbers") {
            let got = parsed.model.get("numbers").cloned().unwrap_or(Value::Null);
            self.checks.set("numbers", compare(&got, want));
        }
        let flat = model::flatten(&parsed.model);
        if let Some(want) = exp.get("anchors") {
            let r = flat
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|f| compare(&f.anchors_view(), want));
            self.checks.set("anchors", r);
        }
        let rendered = self.render("source", src, flat.as_ref().ok());
        // `transclusion.embed` on the entry `render` loaded (spec §7.1).
        if let Some(want) = exp.get("fragments") {
            let r = match &rendered {
                Ok(_) => {
                    let (_, id) = case::with_id(src, &self.fallback_id());
                    let rec = &mut *self.rec;
                    fragments::check(want, |anchor| rec.embed(&id, anchor))
                }
                Err(e) => Err(format!("not checked: {e}")),
            };
            self.checks.set("fragments", r);
        }
        self.views_checks(&rendered, flat.as_ref(), exp);
        self.annotated_check(src, &rendered, flat.as_ref());
        self.rt(src, &parsed, &rendered);
    }

    fn views_checks(
        &mut self,
        rendered: &Result<Rendered, String>,
        flat: Result<&Flat, &String>,
        exp: &Map<String, Value>,
    ) {
        let r = match rendered {
            Ok(r) => r,
            Err(e) => {
                let why = format!("not checked: {e}");
                self.fail_planned(&PAGE_KEYS, &why);
                return self.fail_planned(&VIEW_KEYS, &why);
            }
        };
        for (key, res) in check_page(&r.page, exp) {
            self.checks.set(key, res);
        }
        match (&r.views, flat) {
            (Ok(views), Ok(flat)) => {
                for (key, res) in check_views(views, flat, exp) {
                    self.checks.set(key, res);
                }
                let style = self.case.style();
                let model = flat.citations.as_ref();
                for (key, res) in cites::check(&r.page.main, views, flat, model, style, exp) {
                    self.checks.set(key, res);
                }
            }
            (Err(e), _) | (_, Err(e)) => {
                let why = format!("not checked: the HTML views could not be read: {e}");
                self.fail_planned(&VIEW_KEYS, &why);
            }
        }
    }

    fn fail_planned(&mut self, keys: &[&str], why: &str) {
        for key in keys {
            if self.checks.planned.iter().any(|k| k == key) {
                self.checks.set(key, Err(why.to_owned()));
            }
        }
    }

    /// `content.annotated` gives the same markup as `render-preview`: the
    /// same numbers, segments, numbers' positions and notes, and the title
    /// as plain text (01 §4.1; spec §3.2, §3.9).
    fn annotated_check(
        &mut self,
        src: &str,
        rendered: &Result<Rendered, String>,
        flat: Result<&Flat, &String>,
    ) {
        let parts = match case::split_parts(src) {
            Ok(parts) => parts
                .into_iter()
                .map(|p| (p.name, p.text))
                .collect::<Vec<_>>(),
            Err(e) => {
                return self
                    .checks
                    .set("annotated", Err(format!("cannot split the parts: {e}")));
            }
        };
        let r = self.rec.annotated("parts(source)", &parts);
        let res = (|| {
            let a = r.map_err(|ds| format!("content.annotated failed: {}", diag_summary(&ds)))?;
            let flat = flat.map_err(|e| format!("not checked: {e}"))?;
            let numbers: Value = serde_json::from_str(&a.numbers)
                .map_err(|e| format!("its numbers aren't JSON: {e}"))?;
            compare(&numbers, &flat.numbers).map_err(|e| format!("numbers: {e}"))?;
            let rendered = rendered.as_ref().map_err(|e| format!("not checked: {e}"))?;
            if a.plain_title != rendered.page.head.title {
                return Err(format!(
                    "plain-title {}, but render-preview's title is {}",
                    js(&a.plain_title),
                    js(&rendered.page.head.title)
                ));
            }
            let preview = rendered
                .views
                .as_ref()
                .map_err(|e| format!("not checked: {e}"))?;
            let html = format!(
                "{}<div class=\"entry-body\">{}</div>{}",
                a.header, a.body, a.notes
            );
            let mine = views::derive(&html, &flat.info)
                .map_err(|e| format!("its HTML could not be read: {e}"))?;
            for part in SPAN_PARTS {
                let (x, y) = (mine.parts.get(part), preview.parts.get(part));
                let seg = |p: Option<&views::PartView>| p.map(|p| (p.markers(), p.segment_list()));
                if seg(x) != seg(y) {
                    return Err(format!(
                        "{part}: segments and numbers differ from render-preview's: {} vs {}",
                        js(&x.map(views::PartView::markers).unwrap_or_default()),
                        js(&y.map(views::PartView::markers).unwrap_or_default()),
                    ));
                }
            }
            if mine.notes != preview.notes {
                return Err(format!(
                    "notes differ from render-preview's: {:?} vs {:?}",
                    mine.notes, preview.notes
                ));
            }
            // The citation list, then the bibliography and the pop-up, as
            // render-preview writes them after the notes (spec §7.3).
            let tail: Vec<&str> = [a.citations.as_deref(), a.bibliography.as_deref()]
                .into_iter()
                .flatten()
                .collect();
            let end = format!("\n{}\n</article>", tail.join("\n"));
            let main = &rendered.page.main;
            if tail.is_empty() {
                if main.contains("<section class=\"cite-list\"")
                    || main.contains("<section class=\"bibliography\"")
                {
                    return Err("render-preview has citations, content.annotated none".into());
                }
            } else if !main.ends_with(&end) {
                return Err(format!(
                    "the citation list and bibliography {} don't end render-preview's article",
                    js(&tail.join("\n"))
                ));
            }
            Ok(())
        })();
        self.checks.set("annotated", res);
    }

    /// RT2 and RT3 (spec §4.7, §5.2): the source re-serializes to a
    /// canonical form that validates without W-NONCANON, gives the same
    /// model, renders the same and re-serializes to itself; then the
    /// canonical form against the case.
    fn rt(&mut self, src: &str, parsed: &Parsed, rendered: &Result<Rendered, String>) {
        let canonical = (|| {
            let json = serde_json::to_string(&parsed.model)
                .map_err(|e| format!("cannot write the model: {e}"))?;
            self.rec
                .serialize_entry("model(source)", &json)
                .map_err(|ds| {
                    format!(
                        "serialize-entry refused the source's model: {}",
                        diag_summary(&ds)
                    )
                })
        })();
        let c = match canonical {
            Ok(c) => c,
            Err(e) => {
                self.checks.set("rt", Err(e));
                return self
                    .checks
                    .block("serialize-entry refused the source's model");
            }
        };
        let mut errs = Vec::new();
        match self
            .rec
            .parse_entry("canonical", &c)
            .map_err(|ds| error_codes(&ds))
        {
            Err(codes) => errs.push(format!("the canonical form does not validate: {codes:?}")),
            Ok(json) => match read_parsed(&json) {
                Err(e) => errs.push(e),
                Ok(p2) => {
                    if p2.codes.iter().any(|c| c == "W-NONCANON") {
                        errs.push("the canonical form reported W-NONCANON".to_owned());
                    }
                    if let Some(d) = value_diff(&p2.model, &parsed.model, "") {
                        errs.push(format!("the round trip changed the model: {d}"));
                    }
                    let again = serde_json::to_string(&p2.model)
                        .map_err(|e| e.to_string())
                        .and_then(|json| {
                            self.rec
                                .serialize_entry("model(canonical)", &json)
                                .map_err(|ds| diag_summary(&ds))
                        });
                    match again {
                        Ok(c2) if c2 == c => {}
                        Ok(c2) => errs.push(format!(
                            "the canonical form is not idempotent: {}",
                            text_diff(&c2, &c)
                        )),
                        Err(e) => {
                            errs.push(format!("serialize-entry refused the canonical model: {e}"))
                        }
                    }
                }
            },
        }
        match (rendered, self.render("canonical", &c, None)) {
            (Ok(a), Ok(b)) => {
                if a.page.main != b.page.main {
                    errs.push(format!(
                        "the canonical form renders differently: {}",
                        text_diff(&b.page.main, &a.page.main)
                    ));
                }
                if a.page.head != b.page.head {
                    errs.push(format!(
                        "the canonical form's head differs: {:?} vs {:?}",
                        b.page.head, a.page.head
                    ));
                }
            }
            (Err(e), _) => errs.push(format!("the source did not render: {e}")),
            (_, Err(e)) => errs.push(format!("the canonical form did not render: {e}")),
        }
        self.checks.set(
            "rt",
            if errs.is_empty() {
                Ok(())
            } else {
                Err(errs.join("; "))
            },
        );
        if self.checks.planned.iter().any(|k| k == "canonical") {
            let mut errs = Vec::new();
            if self.case.canonical_yes() && c != case::normalize(src) {
                errs.push(format!(
                    "the source is marked canonical but re-serializes differently: {}",
                    text_diff(&c, &case::normalize(src))
                ));
            }
            if let Some(want) = self.case.section("canonical")
                && c != want
            {
                errs.push(format!(
                    "the canonical form differs from the case's: {}",
                    text_diff(&c, want)
                ));
            }
            self.checks.set(
                "canonical",
                if errs.is_empty() {
                    Ok(())
                } else {
                    Err(errs.join("; "))
                },
            );
        }
    }
}

/// The keys read from the page itself.
const PAGE_KEYS: [&str; 4] = ["meta", "html_has", "html_lacks", "excerpts"];

/// The keys read from the HTML views.
const VIEW_KEYS: [&str; 10] = [
    "markers",
    "focus",
    "segments",
    "notes_html",
    "notes_order",
    "cites",
    "citation_list",
    "bibliography",
    "cite_groups",
    "an12",
];

fn joined_errors(errs: Vec<String>) -> Result<(), String> {
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs.join("; "))
    }
}

/// `meta`, `html_has`, `html_lacks` and `excerpts` against the rendered
/// page (spec §3.9, §5.2, §7.5), for the keys the case has.
pub fn check_page(
    page: &Page,
    exp: &Map<String, Value>,
) -> Vec<(&'static str, Result<(), String>)> {
    let mut out = Vec::new();
    if let Some(want) = exp.get("meta") {
        out.push(("meta", compare(&head_meta(page), want)));
    }
    for (key, must) in [("html_has", true), ("html_lacks", false)] {
        let Some(want) = exp.get(key) else { continue };
        let res = sorted_strings(Some(want)).and_then(|frags| {
            let bad: Vec<String> = frags
                .iter()
                .filter(|f| page.main.contains(f.as_str()) != must)
                .map(|f| js(f))
                .collect();
            if bad.is_empty() {
                Ok(())
            } else if must {
                Err(format!("the HTML lacks {}", bad.join(", ")))
            } else {
                Err(format!("the HTML must not contain {}", bad.join(", ")))
            }
        });
        out.push((key, res));
    }
    if let Some(res) = excerpts::check(&page.main, exp) {
        out.push(("excerpts", res));
    }
    out
}

/// `markers`, `focus`, `segments`, `notes_html` and `notes_order` against
/// the HTML views, for the keys the case has, then the AN12 self-check
/// (spec §3.1, §5.2). The citation views are [`cites::check`].
pub fn check_views(
    views: &Views,
    flat: &Flat,
    exp: &Map<String, Value>,
) -> Vec<(&'static str, Result<(), String>)> {
    let mut out = Vec::new();
    if let Some(want) = exp.get("markers").and_then(Value::as_object) {
        let mut errs = Vec::new();
        for (part, want) in want {
            let want = want.as_str().unwrap_or_default();
            match views.parts.get(part) {
                Some(p) if p.markers() == want => {}
                Some(p) => errs.push(format!(
                    "markers[{part}] {}, expected {}",
                    js(&p.markers()),
                    js(want)
                )),
                None => errs.push(format!("no {part} in the HTML")),
            }
        }
        out.push(("markers", joined_errors(errs)));
    }
    if let Some(want) = exp.get("focus") {
        let got: Map<String, Value> = views
            .focus(&flat.ann_ids())
            .into_iter()
            .map(|(k, v)| (k, json!(v)))
            .collect();
        out.push(("focus", compare(&Value::Object(got), want)));
    }
    if let Some(want) = exp.get("segments").and_then(Value::as_object) {
        let mut errs = Vec::new();
        for (part, want) in want {
            let got = views.parts.get(part).map_or(Value::Null, |p| {
                Value::Array(
                    p.segment_list()
                        .into_iter()
                        .map(|(text, path, cover)| json!([text, path, cover]))
                        .collect(),
                )
            });
            if let Err(e) = compare(&got, want) {
                errs.push(format!("segments[{part}] {e}"));
            }
        }
        out.push(("segments", joined_errors(errs)));
    }
    if let Some(want) = exp.get("notes_html").and_then(Value::as_object) {
        let mut errs = Vec::new();
        for (id, want) in want {
            let want = want.as_str().unwrap_or_default();
            match views.notes.iter().find(|(n, _)| n == id) {
                Some((_, got)) if got == want => {}
                Some((_, got)) => errs.push(format!(
                    "notes_html[{id}] {}, expected {}",
                    js(got),
                    js(want)
                )),
                None => errs.push(format!("no note {id:?} in the HTML")),
            }
        }
        out.push(("notes_html", joined_errors(errs)));
    }
    if let Some(want) = exp.get("notes_order") {
        out.push(("notes_order", compare(&json!(views.notes_order()), want)));
    }
    out.push(("an12", an12(views, flat)));
    out
}

/// The AN12 self-check (spec §3.1), from the HTML and the model: the
/// segments of each part hold exactly its atoms (they partition it), in an
/// annotated entry every atom is in an `.ann-seg`, every cover ID is an
/// annotation, and for each annotation X the segments covering X hold
/// exactly the atoms that carry X.
pub fn an12(views: &Views, flat: &Flat) -> Result<(), String> {
    let ids = flat.ann_ids();
    let mut errs = Vec::new();
    for part in SPAN_PARTS {
        let view = views.parts.get(part);
        let html = view.map(|v| v.joined(|_| true)).unwrap_or_default();
        let model = model::join(flat.atoms(part).iter());
        if html != model {
            errs.push(format!(
                "{part}: the segments hold {}, the model {}",
                js(&html),
                js(&model)
            ));
        }
        for s in view.map(|v| v.segments.as_slice()).unwrap_or_default() {
            if !ids.is_empty() && !s.explicit {
                errs.push(format!("{part}: {} is outside any .ann-seg", js(&s.text)));
            }
            for id in &s.cover {
                if !ids.contains(id) {
                    errs.push(format!(
                        "{part}: a segment is covered by {id:?}, which is no annotation"
                    ));
                }
            }
        }
    }
    for id in &ids {
        let html: String = SPAN_PARTS
            .iter()
            .filter_map(|p| views.parts.get(*p))
            .map(|v| v.joined(|s| s.cover.contains(id)))
            .collect();
        let model: String = SPAN_PARTS
            .iter()
            .map(|p| model::join(flat.atoms(p).iter().filter(|a| a.ann.contains(id))))
            .collect();
        if html != model {
            errs.push(format!(
                "{id}: the lit segments hold {}, the annotated atoms {}",
                js(&html),
                js(&model)
            ));
        }
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs.join("; "))
    }
}

/// Runs one case.
fn run_case(rec: &mut Rec<'_>, case: &Case) -> CaseReport {
    rec.log.push_str(&format!("### {}\n", case.name));
    let mut run = CaseRun {
        case,
        rec,
        checks: Checks::new(),
    };
    let mut extra = Vec::new();
    let exp = case
        .section("expect")
        .ok_or_else(|| "no expect section".to_owned())
        .and_then(|e| serde_json::from_str::<Value>(e).map_err(|e| format!("expect: {e}")))
        .and_then(|v| match v {
            Value::Object(m) => Ok(m),
            _ => Err("expect is not an object".to_owned()),
        });
    match exp {
        Err(e) => run.checks.set("case", Err(e)),
        Ok(exp) => {
            let valid = exp.get("valid").and_then(Value::as_bool);
            match (case.is_model(), valid, case.section("source")) {
                (_, None, _) => run
                    .checks
                    .set("case", Err("expect has no boolean \"valid\"".to_owned())),
                (_, _, None) => run.checks.set("case", Err("no source".to_owned())),
                (true, Some(_), Some(_)) => run.model_case(&exp),
                (false, Some(false), Some(src)) => run.invalid_parse(src, &exp),
                (false, Some(true), Some(src)) => run.valid(src, &exp),
            }
            let known: BTreeSet<&str> = VALID_KEYS.iter().copied().chain(["errors"]).collect();
            for key in exp.keys() {
                if let Some((phase, _)) = deferrals::deferred_key(key) {
                    extra.push(Check {
                        key: key.clone(),
                        outcome: Outcome::Skipped(phase),
                    });
                } else if !known.contains(key.as_str()) {
                    extra.push(Check {
                        key: key.clone(),
                        outcome: Outcome::Fail(format!(
                            "the runner doesn't check {key:?}; nothing may be skipped"
                        )),
                    });
                }
            }
        }
    }
    CaseReport {
        name: case.name.clone(),
        covers: case.covers(),
        checks: run.checks.finish(extra),
    }
}

/// Runs every case in `dir` through `backend`.
pub fn run(backend: &mut dyn Backend, dir: &Path) -> Result<Report, String> {
    let cases = case::read_cases(dir)?;
    let name = backend.name();
    let mut rec = Rec {
        backend,
        log: String::new(),
    };
    let reports = cases.iter().map(|c| run_case(&mut rec, c)).collect();
    Ok(Report {
        backend: name,
        cases: reports,
        transcript: rec.log,
    })
}

//! The native backend: `render_core::RenderCore` called directly (AN6; the
//! native build exists for `cargo test` only, DEC-14 D1). A panic is caught
//! and reported as a `PANIC` error, and the state is reset, as wasmtime
//! rebuilds render-core's Store after a trap (01 §4.3).

use std::panic::{AssertUnwindSafe, catch_unwind};

use render_core::{Diagnostic, RenderCore};

use super::backend::{Annotated, Backend, Diag, HeadMeta, Output, Page, Query, Severity};

/// render-core, natively.
#[derive(Debug, Default)]
pub struct NativeBackend {
    core: RenderCore,
}

impl NativeBackend {
    /// A render-core with nothing loaded.
    pub fn new() -> Self {
        Self::default()
    }

    fn guard<T>(
        &mut self,
        f: impl FnOnce(&mut RenderCore) -> Result<T, Vec<Diagnostic>>,
    ) -> Result<T, Vec<Diag>> {
        match catch_unwind(AssertUnwindSafe(|| f(&mut self.core))) {
            Ok(r) => r.map_err(|ds| ds.iter().map(diag).collect()),
            Err(payload) => {
                self.core = RenderCore::new();
                let message = payload
                    .downcast_ref::<&str>()
                    .map(|s| (*s).to_owned())
                    .or_else(|| payload.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "a panic without a message".to_owned());
                Err(vec![Diag::backend_error(
                    "PANIC",
                    format!("render-core panicked: {message}"),
                )])
            }
        }
    }
}

/// A model diagnostic as the runner's [`Diag`] (the WIT record's fields).
pub fn diag(d: &Diagnostic) -> Diag {
    Diag {
        severity: match d.severity {
            render_core::Severity::Error => Severity::Error,
            render_core::Severity::Warning => Severity::Warning,
            render_core::Severity::Info => Severity::Info,
        },
        code: d.code.clone(),
        message: d.message.clone(),
        entry: d.entry.as_ref().map(|e| e.as_str().to_owned()),
        part: d.part.clone(),
        field: d.field.clone(),
        range: d.range.map(|r| (r.start(), r.end())),
    }
}

fn query(q: render_core::Query) -> Query {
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

fn output(o: render_core::Output) -> Output {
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

impl Backend for NativeBackend {
    fn name(&self) -> &'static str {
        "native"
    }

    fn load(&mut self, snapshot: &[u8]) -> Result<(), Vec<Diag>> {
        self.guard(|core| core.load(snapshot))
    }

    fn parse_entry(&mut self, source: &str) -> Result<String, Vec<Diag>> {
        self.guard(|core| core.parse_entry(source))
    }

    fn serialize_entry(&mut self, model: &str) -> Result<String, Vec<Diag>> {
        self.guard(|core| core.serialize_entry(model))
    }

    fn render_preview(&mut self, id: &str) -> Result<Output, Vec<Diag>> {
        self.guard(|core| core.render_preview(id)).map(output)
    }

    fn annotated(
        &mut self,
        parts: &[(String, String)],
        refs: Option<&str>,
    ) -> Result<Annotated, Vec<Diag>> {
        self.guard(|core| core.annotated(parts, refs))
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
        self.guard(|core| core.embed(entry, anchor).map_err(|d| vec![d]))
    }
}

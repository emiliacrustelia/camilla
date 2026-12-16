//! The conformance runner's view of render-core (AN6; spec §5.8): one
//! method per WIT call it makes, with plain runner-local types, so the
//! native build and `render-core.wasm` in wasmtime implement the same trait
//! and the runner never touches render-core's internals.

/// A diagnostic's severity (WIT `types.severity`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// An `E-` code.
    Error,
    /// A `W-` code.
    Warning,
    /// Neither.
    Info,
}

impl Severity {
    /// The WIT and model spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        }
    }
}

/// One diagnostic (WIT `types.diagnostic`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diag {
    /// Its severity.
    pub severity: Severity,
    /// `E-MATH`, `W-NONCANON`, …
    pub code: String,
    /// The human-readable text.
    pub message: String,
    /// The entry it is about.
    pub entry: Option<String>,
    /// The part its range counts in.
    pub part: Option<String>,
    /// The header key or field.
    pub field: Option<String>,
    /// Bytes in the part's stored source.
    pub range: Option<(u32, u32)>,
}

impl Diag {
    /// An error made by a backend itself (a trap, a panic).
    pub fn backend_error(code: &str, message: impl Into<String>) -> Self {
        Diag {
            severity: Severity::Error,
            code: code.to_owned(),
            message: message.into(),
            entry: None,
            part: None,
            field: None,
            range: None,
        }
    }
}

/// Page-head values (WIT `types.head-meta`; spec §3.9 N-META).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeadMeta {
    /// Plain text of the title.
    pub title: String,
    /// The description.
    pub description: Option<String>,
    /// The image path.
    pub image: Option<String>,
    /// The image's alt text.
    pub image_alt: Option<String>,
    /// Front matter `date`.
    pub published: Option<String>,
    /// Front matter `updated`.
    pub modified: Option<String>,
}

/// A site query (WIT `types.query`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    /// Module ids.
    pub modules: Vec<String>,
    /// Leading path segments.
    pub path_prefix: Option<String>,
    /// Tags that must all be present.
    pub tags_all: Vec<String>,
    /// A series.
    pub series: Option<String>,
    /// Header key and JSON value pairs.
    pub where_eq: Vec<(String, String)>,
    /// Sort keys.
    pub order_by: Vec<String>,
    /// At most this many results.
    pub limit: Option<u32>,
}

/// One page (WIT `types.page`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    /// The page's main HTML: for `render-preview`, the article (spec §3.2).
    pub main: String,
    /// Its head values.
    pub head: HeadMeta,
    /// Library names.
    pub libraries: Vec<String>,
    /// The query for `index.json`.
    pub search_index: Option<Query>,
}

/// A render result (WIT `types.output`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Output {
    /// At most one page.
    pub page: Option<Page>,
    /// Non-HTML files.
    pub aux_files: Vec<(String, Vec<u8>)>,
}

/// An annotated entry (WIT `content.annotated-entry`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Annotated {
    /// The `<header>`.
    pub header: String,
    /// The body's blocks.
    pub body: String,
    /// The notes list.
    pub notes: String,
    /// The citation list.
    pub citations: Option<String>,
    /// The bibliography.
    pub bibliography: Option<String>,
    /// Numbers as a JSON object.
    pub numbers: String,
    /// The title's plain text.
    pub plain_title: String,
    /// The page description.
    pub plain_summary: String,
}

/// The calls the runner makes (WIT `snapshot.load`, `editor.*`,
/// `content.annotated`, `transclusion.embed`). Every method returns what the WIT function
/// returns; a backend turns its own failures (a trap, a panic) into an
/// `Err` with one error diagnostic, so the run goes on.
pub trait Backend {
    /// `native` or `wasm`, for messages.
    fn name(&self) -> &'static str;
    /// `snapshot.load`.
    fn load(&mut self, snapshot: &[u8]) -> Result<(), Vec<Diag>>;
    /// `editor.parse-entry`.
    fn parse_entry(&mut self, source: &str) -> Result<String, Vec<Diag>>;
    /// `editor.serialize-entry`.
    fn serialize_entry(&mut self, model: &str) -> Result<String, Vec<Diag>>;
    /// `editor.render-preview`.
    fn render_preview(&mut self, id: &str) -> Result<Output, Vec<Diag>>;
    /// `content.annotated`.
    fn annotated(
        &mut self,
        parts: &[(String, String)],
        refs: Option<&str>,
    ) -> Result<Annotated, Vec<Diag>>;
    /// `transclusion.embed`; its one diagnostic as a list.
    fn embed(&mut self, entry: &str, anchor: &str) -> Result<String, Vec<Diag>>;
}

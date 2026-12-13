//! render-core (01 §3): everything that turns entries into site output.
//!
//! Layering (01 §1.2, DEC-14 D1): depends only on `model` and the Markdown
//! parser. No I/O, clock, randomness, threads or environment access; only
//! ordered maps reach output. It ships only as `render-core.wasm`
//! (`render-core-wasm`); this native build exists for `cargo test`.
//!
//! The public API mirrors the WIT world `site:module/render-core`
//! (`wit/site-module.wit`): [`RenderCore`] holds the loaded snapshot and the
//! call stack, and each method matches one exported function. Functions that
//! later phases build return [`unimplemented_in`] diagnostics.

pub use model::{ByteRange, Diagnostic, Origin, Severity};

/// The diagnostic code for a function a later phase implements.
pub const E_UNIMPLEMENTED: &str = "E-UNIMPLEMENTED";

/// An `E-UNIMPLEMENTED` error that names the WIT function and the phase that
/// builds it (phase 06 task 2).
pub fn unimplemented_in(function: &str, phase: u8) -> Diagnostic {
    Diagnostic::error(
        E_UNIMPLEMENTED,
        format!("`{function}` is not built yet; phase {phase:02} implements it"),
    )
    .with_origin(Origin::RenderCore)
}

/// A Markdown profile (01 §3.1; WIT `content.profile`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Profile {
    /// Title and subtitle: one paragraph of inline content.
    Inline,
    /// The body.
    Block,
    /// A note's content (spec §1.5).
    Note,
    /// A transclusion fragment (01 §3.3); parses like `Block`.
    Fragment,
}

/// A site query (WIT `types.query`; A2).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    /// Module ids (`core.blog`), without the `@major`.
    pub modules: Vec<String>,
    /// Whole leading path segments (`blog` matches `blog/x`, not `blogs/x`).
    pub path_prefix: Option<String>,
    /// Every one of these tags.
    pub tags_all: Vec<String>,
    /// This series.
    pub series: Option<String>,
    /// Header key (dotted for namespaces, `recipe.serves`) equals the JSON value.
    pub where_eq: Vec<(String, String)>,
    /// Header keys, ascending; a leading `-` sorts descending. Ties by path.
    pub order_by: Vec<String>,
    /// At most this many results.
    pub limit: Option<u32>,
}

/// One entry as queries return it (WIT `site.entry-summary`).
#[derive(Debug, Clone, PartialEq)]
pub struct EntrySummary {
    /// The entry's stable ID.
    pub id: String,
    /// The logical path (`blog/on-margins`, `""` for the root).
    pub path: String,
    /// Site-root-relative URL (`blog/on-margins/`); page-relative from phase 12.
    pub url: String,
    /// The header's `module` value (`core.blog@1`).
    pub module: String,
    /// The title part as plain text.
    pub title: String,
    /// The subtitle part as plain text, if present and non-empty.
    pub subtitle: Option<String>,
    /// The header's `date` as an RFC 3339 string.
    pub date: Option<String>,
    /// The header's `tags`.
    pub tags: Vec<String>,
    /// The header's `series`.
    pub series: Option<String>,
    /// The header's `part`.
    pub part: Option<f64>,
}

/// Who is calling (WIT `snapshot.caller`), for diagnostic attribution and,
/// from phase 13, asset scoping (01 §3.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    /// The calling module's id (`core.blog`).
    pub module_id: String,
    /// The instance being rendered, if any.
    pub instance: Option<String>,
}

/// The `_source/` files a commit may carry and those that stay on this
/// machine (WIT `build.publish-files`; D9, DEC-15, 04 M12).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PublishFiles {
    /// Published entries, `_source/_site/**` and media published entries use.
    pub carry: Vec<String>,
    /// Drafts, and media only drafts use or nothing uses.
    pub local_only: Vec<String>,
}

/// render-core's state: the loaded snapshot and the call stack.
#[derive(Debug, Default)]
pub struct RenderCore {}

impl RenderCore {
    /// An empty render-core: no snapshot loaded.
    pub fn new() -> Self {
        Self::default()
    }

    /// `snapshot.load`: replaces the state with a versioned JSON snapshot.
    pub fn load(&mut self, data: &[u8]) -> Result<(), Vec<Diagnostic>> {
        let _ = data;
        Err(vec![unimplemented_in("snapshot.load", 6)])
    }

    /// `snapshot.apply-delta`: applies a versioned JSON delta.
    pub fn apply_delta(&mut self, data: &[u8]) -> Result<(), Vec<Diagnostic>> {
        let _ = data;
        Err(vec![unimplemented_in("snapshot.apply-delta", 6)])
    }

    /// `snapshot.enter-call`: the host starts a call on behalf of `caller`.
    pub fn enter_call(&mut self, caller: Caller) {
        let _ = caller;
    }

    /// `snapshot.exit-call`: ends the innermost call and returns the
    /// diagnostics reported during it.
    pub fn exit_call(&mut self) -> Vec<Diagnostic> {
        Vec::new()
    }

    /// `diagnostics.report`: a module reports a diagnostic during a call.
    pub fn report(&mut self, diagnostic: Diagnostic) {
        let _ = diagnostic;
    }

    /// `site.get`.
    pub fn get(&self, id: &str) -> Option<EntrySummary> {
        let _ = id;
        None
    }

    /// `site.find`.
    pub fn find(&self, query: &Query) -> Vec<EntrySummary> {
        let _ = query;
        Vec::new()
    }

    /// `site.header`: the whole header as a JSON object.
    pub fn header(&self, id: &str) -> Option<String> {
        let _ = id;
        None
    }

    /// `site.config`: the site config as a JSON object.
    pub fn config(&self) -> String {
        "{}".to_owned()
    }

    /// `build.publish-view`.
    pub fn publish_view(&self) -> Result<PublishFiles, Vec<Diagnostic>> {
        Err(vec![unimplemented_in("build.publish-view", 6)])
    }
}

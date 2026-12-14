//! Host-call wrappers, one module per WIT import (01 §4.1, §4.2). On
//! `wasm32` they call the component's imports; on native targets they call
//! the thread's [`crate::MockHost`]. A module may call only the interfaces
//! its manifest lists in `capabilities.imports`: the host links nothing
//! else, so a component that imports more is refused at install and fails
//! to instantiate (01 §4.2).

#[cfg(target_arch = "wasm32")]
use crate::bindings::site::module as backend;
#[cfg(not(target_arch = "wasm32"))]
use crate::mock::backend;

/// `content`: Markdown, annotations, citations (DEC-7, DEC-8, B4–B6).
/// Pure; the host caps its inputs (04 M9).
pub mod content {
    use super::backend::content as imp;
    use crate::prelude::{AnnotatedEntry, Diagnostic, Html, Profile};

    /// Renders Markdown with the given profile; `refs` is CSL-JSON for
    /// citations.
    pub fn markdown(src: &str, p: Profile, refs: Option<&str>) -> Result<Html, Vec<Diagnostic>> {
        imp::markdown(src, p, refs)
    }

    /// Renders an annotated entry from its parts (part name → source).
    pub fn annotated(
        parts: &[(String, String)],
        refs: Option<&str>,
    ) -> Result<AnnotatedEntry, Vec<Diagnostic>> {
        imp::annotated(parts, refs)
    }

    /// Renders a bibliography from CSL-JSON.
    pub fn bibliography(refs: &str) -> Result<Html, Vec<Diagnostic>> {
        imp::bibliography(refs)
    }

    /// The plain text of Markdown source (no error channel).
    pub fn plain_text(src: &str, p: Profile) -> String {
        imp::plain_text(src, p)
    }
}

/// `site`: read-only site data (A2, A6, A7). Drafts are absent when
/// publishing (D9).
pub mod site {
    use super::backend::site as imp;
    use crate::prelude::{EntrySummary, Json, Query};

    /// The summary of entry `id`, if it exists and is visible.
    pub fn get(id: &str) -> Option<EntrySummary> {
        imp::get(id)
    }

    /// The entries matching `q` (at most 5,000, 04 M9).
    pub fn find(q: &Query) -> Vec<EntrySummary> {
        imp::find(q)
    }

    /// The whole header of entry `id` as JSON.
    pub fn header(id: &str) -> Option<Json> {
        imp::header(id)
    }

    /// The site config as JSON.
    pub fn config() -> Json {
        imp::config()
    }
}

/// `assets`: media and module assets (R6, R7, M5).
#[allow(
    clippy::result_large_err,
    reason = "the WIT returns one diagnostic as the error (01 §4.1)"
)]
pub mod assets {
    use super::backend::assets as imp;
    use crate::prelude::{Asset, Diagnostic};

    /// Resolves `reference`, e.g. `"fig.png"` or `"module:rss.svg"`, and
    /// records the use.
    pub fn resolve(reference: &str) -> Result<Asset, Diagnostic> {
        imp::resolve(reference)
    }
}

/// `transclusion`: same-site fragments (TR1–TR6).
#[allow(
    clippy::result_large_err,
    reason = "the WIT returns one diagnostic as the error (01 §4.1)"
)]
pub mod transclusion {
    use super::backend::transclusion as imp;
    use crate::prelude::{Diagnostic, Html};

    /// The placeholder for `anchor` in entry `source`, with the fallback
    /// copy.
    pub fn embed(source: &str, anchor: &str) -> Result<Html, Diagnostic> {
        imp::embed(source, anchor)
    }
}

/// `diagnostics`: reporting (DEC-20 D2). The host caps reports per call and
/// marks them as the module's.
pub mod diagnostics {
    use super::backend::diagnostics as imp;
    use crate::prelude::Diagnostic;

    /// Reports `d` without failing the call.
    pub fn report(d: &Diagnostic) {
        imp::report(d)
    }
}

/// `parent`: delegation to the parent module's renderer (M5, M6, DEC-9).
/// The parent runs in its own instance and never calls back. In a module
/// without a parent, `render` and `validate` return
/// [`E-MODULE-NO-PARENT`](crate::codes::E_MODULE_NO_PARENT).
pub mod parent {
    use super::backend::parent as imp;
    use crate::prelude::{Diagnostic, Instance, Json, Output};

    /// The parent's field schema.
    pub fn describe() -> Json {
        imp::describe()
    }

    /// The parent's diagnostics for `inst`.
    pub fn validate(inst: &Instance) -> Vec<Diagnostic> {
        imp::validate(inst)
    }

    /// The parent's output for `inst`.
    pub fn render(inst: &Instance) -> Result<Output, Vec<Diagnostic>> {
        imp::render(inst)
    }
}

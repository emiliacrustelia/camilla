//! `MockHost`: canned host answers for native `cargo test` (01 §2.8).
//!
//! Native only. It runs no render-core, enforces no budget and checks no
//! capability, so it gives fast feedback only; `module test` in wasmtime
//! against the real `render-core.wasm` is the authoritative test.

// `assets.resolve` and `transclusion.embed` return one diagnostic as their
// error in the WIT (01 §4.1); the mock keeps those signatures.
#![allow(clippy::result_large_err, reason = "mirrors the WIT signatures")]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

use crate::codes::{E_MOCK_HOST, E_MODULE_NO_PARENT};
use crate::prelude::{
    AnnotatedEntry, Asset, Diagnostic, EntrySummary, Html, Instance, Json, Output, Profile, Query,
};

type MarkdownFn = dyn Fn(&str, Profile, Option<&str>) -> Result<Html, Vec<Diagnostic>>;
type AnnotatedFn =
    dyn Fn(&[(String, String)], Option<&str>) -> Result<AnnotatedEntry, Vec<Diagnostic>>;
type BibliographyFn = dyn Fn(&str) -> Result<Html, Vec<Diagnostic>>;
type PlainTextFn = dyn Fn(&str, Profile) -> String;
type GetFn = dyn Fn(&str) -> Option<EntrySummary>;
type FindFn = dyn Fn(&Query) -> Vec<EntrySummary>;
type ResolveFn = dyn Fn(&str) -> Result<Asset, Diagnostic>;
type EmbedFn = dyn Fn(&str, &str) -> Result<Html, Diagnostic>;
type ValidateFn = dyn Fn(&Instance) -> Vec<Diagnostic>;
type RenderFn = dyn Fn(&Instance) -> Result<Output, Vec<Diagnostic>>;

/// Canned answers for the host imports, for native tests (01 §2.8).
///
/// Build one with [`MockHost::new`] and the `on_*` (closure) or map
/// methods, then run code under it with [`MockHost::with_mock`] or
/// [`MockHost::install`]. A closure wins over a map for the same function.
/// Once `site.get` or `site.header` has a map entry, an id that isn't in
/// the map is answered with `None`, as for a missing entry; an
/// `assets.resolve` reference that isn't in its map is unanswered. A call
/// with no canned answer is recorded in
/// [`Recorded::unanswered`] and returns an
/// [`E-MOCK-HOST`](crate::codes::E_MOCK_HOST) error, or an empty result
/// where the WIT function has no error channel. Closures may call the
/// wrappers again (a parent closure can run another renderer).
#[derive(Default)]
pub struct MockHost {
    markdown: Option<Box<MarkdownFn>>,
    annotated: Option<Box<AnnotatedFn>>,
    bibliography: Option<Box<BibliographyFn>>,
    plain_text: Option<Box<PlainTextFn>>,
    get: Option<Box<GetFn>>,
    entries: BTreeMap<String, EntrySummary>,
    find: Option<Box<FindFn>>,
    headers: BTreeMap<String, Json>,
    config: Option<Json>,
    resolve: Option<Box<ResolveFn>>,
    assets: BTreeMap<String, Asset>,
    embed: Option<Box<EmbedFn>>,
    no_parent: bool,
    parent_describe: Option<Json>,
    parent_validate: Option<Box<ValidateFn>>,
    parent_render: Option<Box<RenderFn>>,
}

impl fmt::Debug for MockHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MockHost")
            .field("markdown", &self.markdown.is_some())
            .field("annotated", &self.annotated.is_some())
            .field("bibliography", &self.bibliography.is_some())
            .field("plain_text", &self.plain_text.is_some())
            .field("get", &self.get.is_some())
            .field("entries", &self.entries.keys().collect::<Vec<_>>())
            .field("find", &self.find.is_some())
            .field("headers", &self.headers.keys().collect::<Vec<_>>())
            .field("config", &self.config.is_some())
            .field("resolve", &self.resolve.is_some())
            .field("assets", &self.assets.keys().collect::<Vec<_>>())
            .field("embed", &self.embed.is_some())
            .field("no_parent", &self.no_parent)
            .field("parent_describe", &self.parent_describe.is_some())
            .field("parent_validate", &self.parent_validate.is_some())
            .field("parent_render", &self.parent_render.is_some())
            .finish()
    }
}

/// What happened under a [`MockHost`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recorded {
    /// Every `diagnostics.report`, in order.
    pub reports: Vec<Diagnostic>,
    /// Every host call, as `"<interface>.<function>"`, in order.
    pub calls: Vec<&'static str>,
    /// The calls that had no canned answer, in order.
    pub unanswered: Vec<&'static str>,
}

impl MockHost {
    /// A mock with no answers.
    pub fn new() -> Self {
        Self::default()
    }

    /// Answers `content.markdown`.
    #[must_use]
    pub fn on_markdown(
        mut self,
        f: impl Fn(&str, Profile, Option<&str>) -> Result<Html, Vec<Diagnostic>> + 'static,
    ) -> Self {
        self.markdown = Some(Box::new(f));
        self
    }

    /// Answers `content.annotated`.
    #[must_use]
    pub fn on_annotated(
        mut self,
        f: impl Fn(&[(String, String)], Option<&str>) -> Result<AnnotatedEntry, Vec<Diagnostic>>
        + 'static,
    ) -> Self {
        self.annotated = Some(Box::new(f));
        self
    }

    /// Answers `content.bibliography`.
    #[must_use]
    pub fn on_bibliography(
        mut self,
        f: impl Fn(&str) -> Result<Html, Vec<Diagnostic>> + 'static,
    ) -> Self {
        self.bibliography = Some(Box::new(f));
        self
    }

    /// Answers `content.plain-text`.
    #[must_use]
    pub fn on_plain_text(mut self, f: impl Fn(&str, Profile) -> String + 'static) -> Self {
        self.plain_text = Some(Box::new(f));
        self
    }

    /// Answers `site.get` with a closure.
    #[must_use]
    pub fn on_get(mut self, f: impl Fn(&str) -> Option<EntrySummary> + 'static) -> Self {
        self.get = Some(Box::new(f));
        self
    }

    /// Adds an entry `site.get` returns by its id.
    #[must_use]
    pub fn entry(mut self, summary: EntrySummary) -> Self {
        self.entries.insert(summary.id.clone(), summary);
        self
    }

    /// Answers `site.find`.
    #[must_use]
    pub fn on_find(mut self, f: impl Fn(&Query) -> Vec<EntrySummary> + 'static) -> Self {
        self.find = Some(Box::new(f));
        self
    }

    /// Sets the header JSON `site.header` returns for entry `id`.
    #[must_use]
    pub fn header(mut self, id: impl Into<String>, json: impl Into<String>) -> Self {
        self.headers.insert(id.into(), json.into());
        self
    }

    /// Sets the JSON `site.config` returns.
    #[must_use]
    pub fn config(mut self, json: impl Into<String>) -> Self {
        self.config = Some(json.into());
        self
    }

    /// Answers `assets.resolve` with a closure.
    #[must_use]
    pub fn on_resolve(mut self, f: impl Fn(&str) -> Result<Asset, Diagnostic> + 'static) -> Self {
        self.resolve = Some(Box::new(f));
        self
    }

    /// Adds an asset `assets.resolve` returns for `reference`.
    #[must_use]
    pub fn asset(mut self, reference: impl Into<String>, asset: Asset) -> Self {
        self.assets.insert(reference.into(), asset);
        self
    }

    /// Answers `transclusion.embed`.
    #[must_use]
    pub fn on_embed(
        mut self,
        f: impl Fn(&str, &str) -> Result<Html, Diagnostic> + 'static,
    ) -> Self {
        self.embed = Some(Box::new(f));
        self
    }

    /// Acts as the host does for a module without a parent:
    /// `parent.render` and `parent.validate` give
    /// [`E-MODULE-NO-PARENT`](crate::codes::E_MODULE_NO_PARENT), and
    /// `parent.describe` gives `{}` (01 §4.2).
    #[must_use]
    pub fn without_parent(mut self) -> Self {
        self.no_parent = true;
        self
    }

    /// Sets the JSON `parent.describe` returns.
    #[must_use]
    pub fn parent_describe(mut self, json: impl Into<String>) -> Self {
        self.parent_describe = Some(json.into());
        self
    }

    /// Answers `parent.validate`.
    #[must_use]
    pub fn on_parent_validate(
        mut self,
        f: impl Fn(&Instance) -> Vec<Diagnostic> + 'static,
    ) -> Self {
        self.parent_validate = Some(Box::new(f));
        self
    }

    /// Answers `parent.render`.
    #[must_use]
    pub fn on_parent_render(
        mut self,
        f: impl Fn(&Instance) -> Result<Output, Vec<Diagnostic>> + 'static,
    ) -> Self {
        self.parent_render = Some(Box::new(f));
        self
    }

    /// Installs the mock on the current thread until the guard drops, which
    /// restores whatever was installed before (drop guards in reverse
    /// order).
    pub fn install(self) -> MockGuard {
        let state = Rc::new(State {
            host: self,
            recorded: RefCell::default(),
        });
        let previous = CURRENT.with(|c| c.replace(Some(Rc::clone(&state))));
        MockGuard { state, previous }
    }

    /// Runs `f` with the mock installed on the current thread and returns
    /// its result with what was recorded.
    pub fn with_mock<R>(self, f: impl FnOnce() -> R) -> (R, Recorded) {
        let guard = self.install();
        let result = f();
        (result, guard.recorded())
    }
}

/// Keeps a [`MockHost`] installed on the current thread; see
/// [`MockHost::install`].
#[derive(Debug)]
pub struct MockGuard {
    state: Rc<State>,
    previous: Option<Rc<State>>,
}

impl MockGuard {
    /// A copy of everything recorded so far.
    pub fn recorded(&self) -> Recorded {
        self.state.recorded.borrow().clone()
    }

    /// Every `diagnostics.report` so far.
    pub fn reports(&self) -> Vec<Diagnostic> {
        self.state.recorded.borrow().reports.clone()
    }

    /// Every host call so far, as `"<interface>.<function>"`.
    pub fn calls(&self) -> Vec<&'static str> {
        self.state.recorded.borrow().calls.clone()
    }
}

impl Drop for MockGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        // During thread teardown the slot may be gone; nothing to restore.
        let _ = CURRENT.try_with(|c| c.replace(previous));
    }
}

#[derive(Debug)]
struct State {
    host: MockHost,
    recorded: RefCell<Recorded>,
}

thread_local! {
    static CURRENT: RefCell<Option<Rc<State>>> = const { RefCell::new(None) };
}

/// The installed mock, if any. The slot's borrow ends before any closure
/// runs, so closures may call the wrappers again.
fn current() -> Option<Rc<State>> {
    CURRENT.try_with(|c| c.borrow().clone()).ok().flatten()
}

/// Records a call to `function` and answers it from the mock, or with
/// `missing` and an `E-MOCK-HOST` diagnostic.
fn call<R>(
    function: &'static str,
    answer: impl FnOnce(&MockHost) -> Option<R>,
    missing: impl FnOnce(Diagnostic) -> R,
) -> R {
    let Some(state) = current() else {
        return missing(Diagnostic::error(
            E_MOCK_HOST,
            format!(
                "{function} was called natively with no MockHost installed on this thread; \
                 native host calls only reach a MockHost (module test runs the real host)"
            ),
        ));
    };
    state.recorded.borrow_mut().calls.push(function);
    match answer(&state.host) {
        Some(answer) => answer,
        None => {
            state.recorded.borrow_mut().unanswered.push(function);
            missing(Diagnostic::error(
                E_MOCK_HOST,
                format!("the MockHost has no answer for {function}"),
            ))
        }
    }
}

fn no_parent(function: &str) -> Diagnostic {
    Diagnostic::error(
        E_MODULE_NO_PARENT,
        format!("{function}: this module has no parent"),
    )
}

/// The same function tree as the WIT imports in `crate::bindings`, answered
/// by the installed mock.
pub(crate) mod backend {
    pub(crate) mod content {
        use super::super::call;
        use crate::prelude::{AnnotatedEntry, Diagnostic, Html, Profile};

        pub(crate) fn markdown(
            src: &str,
            p: Profile,
            refs: Option<&str>,
        ) -> Result<Html, Vec<Diagnostic>> {
            call(
                "content.markdown",
                |h| h.markdown.as_ref().map(|f| f(src, p, refs)),
                |d| Err(vec![d]),
            )
        }

        pub(crate) fn annotated(
            parts: &[(String, String)],
            refs: Option<&str>,
        ) -> Result<AnnotatedEntry, Vec<Diagnostic>> {
            call(
                "content.annotated",
                |h| h.annotated.as_ref().map(|f| f(parts, refs)),
                |d| Err(vec![d]),
            )
        }

        pub(crate) fn bibliography(refs: &str) -> Result<Html, Vec<Diagnostic>> {
            call(
                "content.bibliography",
                |h| h.bibliography.as_ref().map(|f| f(refs)),
                |d| Err(vec![d]),
            )
        }

        pub(crate) fn plain_text(src: &str, p: Profile) -> String {
            call(
                "content.plain-text",
                |h| h.plain_text.as_ref().map(|f| f(src, p)),
                |_| String::new(),
            )
        }
    }

    pub(crate) mod site {
        use super::super::call;
        use crate::prelude::{EntrySummary, Json, Query};

        pub(crate) fn get(id: &str) -> Option<EntrySummary> {
            call(
                "site.get",
                |h| match &h.get {
                    Some(f) => Some(f(id)),
                    None if !h.entries.is_empty() => Some(h.entries.get(id).cloned()),
                    None => None,
                },
                |_| None,
            )
        }

        pub(crate) fn find(q: &Query) -> Vec<EntrySummary> {
            call(
                "site.find",
                |h| h.find.as_ref().map(|f| f(q)),
                |_| Vec::new(),
            )
        }

        pub(crate) fn header(id: &str) -> Option<Json> {
            call(
                "site.header",
                |h| (!h.headers.is_empty()).then(|| h.headers.get(id).cloned()),
                |_| None,
            )
        }

        pub(crate) fn config() -> Json {
            call("site.config", |h| h.config.clone(), |_| "{}".into())
        }
    }

    pub(crate) mod assets {
        use super::super::call;
        use crate::prelude::{Asset, Diagnostic};

        pub(crate) fn resolve(reference: &str) -> Result<Asset, Diagnostic> {
            call(
                "assets.resolve",
                |h| match &h.resolve {
                    Some(f) => Some(f(reference)),
                    None => h.assets.get(reference).cloned().map(Ok),
                },
                Err,
            )
        }
    }

    pub(crate) mod transclusion {
        use super::super::call;
        use crate::prelude::{Diagnostic, Html};

        pub(crate) fn embed(source: &str, anchor: &str) -> Result<Html, Diagnostic> {
            call(
                "transclusion.embed",
                |h| h.embed.as_ref().map(|f| f(source, anchor)),
                Err,
            )
        }
    }

    pub(crate) mod diagnostics {
        use super::super::current;
        use crate::prelude::Diagnostic;

        /// Recorded in [`crate::Recorded::reports`]; dropped when no mock is
        /// installed (there is nowhere to put it, and reporting never fails).
        pub(crate) fn report(d: &Diagnostic) {
            if let Some(state) = current() {
                let mut recorded = state.recorded.borrow_mut();
                recorded.calls.push("diagnostics.report");
                recorded.reports.push(d.clone());
            }
        }
    }

    pub(crate) mod parent {
        use super::super::{call, no_parent};
        use crate::prelude::{Diagnostic, Instance, Json, Output};

        pub(crate) fn describe() -> Json {
            call(
                "parent.describe",
                |h| match &h.parent_describe {
                    Some(json) => Some(json.clone()),
                    None if h.no_parent => Some("{}".into()),
                    None => None,
                },
                |_| "{}".into(),
            )
        }

        pub(crate) fn validate(inst: &Instance) -> Vec<Diagnostic> {
            call(
                "parent.validate",
                |h| {
                    if h.no_parent {
                        return Some(vec![no_parent("parent.validate")]);
                    }
                    h.parent_validate.as_ref().map(|f| f(inst))
                },
                |d| vec![d],
            )
        }

        pub(crate) fn render(inst: &Instance) -> Result<Output, Vec<Diagnostic>> {
            call(
                "parent.render",
                |h| {
                    if h.no_parent {
                        return Some(Err(vec![no_parent("parent.render")]));
                    }
                    h.parent_render.as_ref().map(|f| f(inst))
                },
                |d| Err(vec![d]),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prelude::{Page, Severity};
    use crate::{assets, content, diagnostics, parent, site, transclusion};

    fn summary(id: &str, title: &str) -> EntrySummary {
        EntrySummary {
            id: id.into(),
            path: format!("notes/{id}"),
            url: format!("/notes/{id}/"),
            module: "t.echo".into(),
            title: title.into(),
            subtitle: None,
            date: None,
            tags: Vec::new(),
            series: None,
            part: None,
        }
    }

    fn asset(url: &str) -> Asset {
        Asset {
            url: url.into(),
            mime: "image/png".into(),
            bytes: 3,
            width: Some(1),
            height: Some(1),
        }
    }

    #[test]
    fn m4_without_a_mock_wrappers_return_errors_and_never_panic() {
        let e = content::markdown("x", Profile::Block, None).unwrap_err();
        assert_eq!(e[0].code, "E-MOCK-HOST");
        assert_eq!(e[0].severity, Severity::Error);
        assert!(e[0].message.contains("content.markdown"));
        assert_eq!(
            content::annotated(&[], None).unwrap_err()[0].code,
            "E-MOCK-HOST"
        );
        assert_eq!(
            content::bibliography("[]").unwrap_err()[0].code,
            "E-MOCK-HOST"
        );
        assert_eq!(content::plain_text("x", Profile::Inline), "");
        assert_eq!(site::get("a"), None);
        assert_eq!(site::find(&Query::default()), []);
        assert_eq!(site::header("a"), None);
        assert_eq!(site::config(), "{}");
        assert_eq!(assets::resolve("a.png").unwrap_err().code, "E-MOCK-HOST");
        assert_eq!(
            transclusion::embed("a", "b").unwrap_err().code,
            "E-MOCK-HOST"
        );
        diagnostics::report(&Diagnostic::warning("W-X", "dropped"));
        assert_eq!(parent::describe(), "{}");
        assert_eq!(
            parent::validate(&Instance::new("a", "a"))[0].code,
            "E-MOCK-HOST"
        );
        assert_eq!(
            parent::render(&Instance::new("a", "a")).unwrap_err()[0].code,
            "E-MOCK-HOST"
        );
    }

    #[test]
    fn m4_canned_answers_from_closures_and_maps() {
        let host = MockHost::new()
            .on_markdown(|src, p, refs| {
                assert_eq!(p, Profile::Block);
                assert_eq!(refs, Some("[]"));
                Ok(format!("<p>{src}</p>"))
            })
            .on_bibliography(|refs| Ok(format!("<ol>{refs}</ol>")))
            .on_plain_text(|src, _| src.to_uppercase())
            .entry(summary("a", "Alpha"))
            .on_find(|q| vec![summary("b", &format!("{:?}", q.limit))])
            .header("a", r#"{"title":"Alpha"}"#)
            .config(r#"{"title":"Site"}"#)
            .asset("fig.png", asset("/a/fig.png"))
            .on_embed(|source, anchor| Ok(format!("<x-embed {source}#{anchor}>")));
        let ((), recorded) = host.with_mock(|| {
            assert_eq!(
                content::markdown("hi", Profile::Block, Some("[]")).unwrap(),
                "<p>hi</p>"
            );
            assert_eq!(content::bibliography("r").unwrap(), "<ol>r</ol>");
            assert_eq!(content::plain_text("hi", Profile::Inline), "HI");
            assert_eq!(site::get("a").unwrap().title, "Alpha");
            assert_eq!(site::get("zz"), None);
            let q = Query {
                limit: Some(2),
                ..Query::default()
            };
            assert_eq!(site::find(&q)[0].title, "Some(2)");
            assert_eq!(site::header("a").as_deref(), Some(r#"{"title":"Alpha"}"#));
            assert_eq!(site::config(), r#"{"title":"Site"}"#);
            assert_eq!(assets::resolve("fig.png").unwrap().url, "/a/fig.png");
            assert_eq!(transclusion::embed("a", "p1").unwrap(), "<x-embed a#p1>");
        });
        assert_eq!(
            recorded.calls,
            [
                "content.markdown",
                "content.bibliography",
                "content.plain-text",
                "site.get",
                "site.get",
                "site.find",
                "site.header",
                "site.config",
                "assets.resolve",
                "transclusion.embed"
            ]
        );
        assert_eq!(recorded.unanswered, Vec::<&str>::new());
    }

    #[test]
    fn closures_win_over_maps() {
        let host = MockHost::new()
            .entry(summary("a", "From map"))
            .on_get(|id| Some(summary(id, "From closure")))
            .asset("fig.png", asset("/map.png"))
            .on_resolve(|_| Ok(asset("/closure.png")));
        let ((), _) = host.with_mock(|| {
            assert_eq!(site::get("a").unwrap().title, "From closure");
            assert_eq!(assets::resolve("fig.png").unwrap().url, "/closure.png");
        });
    }

    #[test]
    fn m4_unanswered_calls_are_recorded_and_return_e_mock_host() {
        let ((), recorded) = MockHost::new().with_mock(|| {
            let e = content::markdown("x", Profile::Block, None).unwrap_err();
            assert_eq!(e[0].code, "E-MOCK-HOST");
            assert!(e[0].message.contains("no answer for content.markdown"));
            assert_eq!(site::config(), "{}");
            assert_eq!(site::get("a"), None);
        });
        assert_eq!(
            recorded.unanswered,
            ["content.markdown", "site.config", "site.get"]
        );
    }

    #[test]
    fn a_map_answers_unknown_ids_with_none_but_not_unknown_assets() {
        let host = MockHost::new()
            .entry(summary("a", "A"))
            .header("a", "{}")
            .asset("fig.png", asset("/fig.png"));
        let ((), recorded) = host.with_mock(|| {
            assert_eq!(site::get("zz"), None);
            assert_eq!(site::header("zz"), None);
            assert_eq!(
                assets::resolve("other.png").unwrap_err().code,
                "E-MOCK-HOST"
            );
        });
        assert_eq!(recorded.unanswered, ["assets.resolve"]);
    }

    #[test]
    fn m4_every_report_is_recorded_in_order() {
        let guard = MockHost::new().install();
        diagnostics::report(&Diagnostic::warning("W-A", "one"));
        diagnostics::report(&Diagnostic::info("I-B", "two").with_entry("e1"));
        let reports = guard.reports();
        assert_eq!(reports.len(), 2);
        assert_eq!(reports[0].code, "W-A");
        assert_eq!(reports[1].entry.as_deref(), Some("e1"));
        assert_eq!(guard.calls(), ["diagnostics.report", "diagnostics.report"]);
    }

    #[test]
    fn m6_without_parent_gives_e_module_no_parent() {
        let inst = Instance::new("e1", "a");
        let ((), _) = MockHost::new().without_parent().with_mock(|| {
            let e = parent::render(&inst).unwrap_err();
            assert_eq!(e[0].code, "E-MODULE-NO-PARENT");
            assert_eq!(parent::validate(&inst)[0].code, "E-MODULE-NO-PARENT");
            assert_eq!(parent::describe(), "{}");
        });
    }

    #[test]
    fn m6_parent_closures_may_call_the_wrappers_again() {
        let host = MockHost::new()
            .entry(summary("e1", "Title"))
            .parent_describe(r#"{"fields":[]}"#)
            .on_parent_validate(|_| vec![Diagnostic::warning("W-P", "parent")])
            .on_parent_render(|inst| {
                diagnostics::report(&Diagnostic::warning("W-P", "from the parent"));
                let title = site::get(&inst.id).map(|s| s.title).unwrap_or_default();
                Ok(Output {
                    page: Some(Page {
                        main: title,
                        ..Page::default()
                    }),
                    aux_files: Vec::new(),
                })
            });
        let inst = Instance::new("e1", "a");
        let (main, recorded) = host.with_mock(|| {
            assert_eq!(parent::describe(), r#"{"fields":[]}"#);
            assert_eq!(parent::validate(&inst)[0].code, "W-P");
            parent::render(&inst).unwrap().page.unwrap().main
        });
        assert_eq!(main, "Title");
        assert_eq!(recorded.reports[0].message, "from the parent");
        assert_eq!(
            recorded.calls,
            [
                "parent.describe",
                "parent.validate",
                "parent.render",
                "diagnostics.report",
                "site.get"
            ]
        );
    }

    #[test]
    fn install_is_scoped_and_restores_the_previous_mock() {
        let outer = MockHost::new().config("outer").install();
        {
            let _inner = MockHost::new().config("inner").install();
            assert_eq!(site::config(), "inner");
        }
        assert_eq!(site::config(), "outer");
        drop(outer);
        assert_eq!(site::config(), "{}");
        assert!(current().is_none());
    }

    #[test]
    fn mocks_are_per_thread() {
        let _guard = MockHost::new().config("here").install();
        let there = std::thread::spawn(site::config).join().unwrap();
        assert_eq!(there, "{}");
        assert_eq!(site::config(), "here");
    }

    #[test]
    fn debug_lists_what_is_canned() {
        let text = format!(
            "{:?}",
            MockHost::new().entry(summary("a", "A")).without_parent()
        );
        assert!(text.contains("entries: [\"a\"]"), "{text}");
        assert!(text.contains("no_parent: true"), "{text}");
    }
}

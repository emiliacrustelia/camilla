//! render-core.wasm (01 §1.2, §3.5, §4.1): [`render_core::RenderCore`]
//! behind the WIT world `site:module/render-core@0.1.0`, which exports the
//! host interfaces plus `editor`, `snapshot` and `build`, and imports nothing.
//!
//! `cargo xtask build-wasm` builds this crate for `wasm32-unknown-unknown`
//! and turns the core module into a component; `cargo xtask check-imports`
//! proves the component has no import (01 §1.2).
//!
//! Layout: the generated bindings compile on every target, so the
//! conversions between WIT and render-core types are plain functions that
//! `cargo test -p render-core-wasm` checks natively. Only `export!`, which
//! emits the core-module export symbols, is limited to `wasm32`.

wit_bindgen::generate!({
    path: "../../wit",
    world: "render-core",
    // Lets the native tests compare WIT values; unused code in the wasm build.
    additional_derives: [PartialEq],
});

use std::cell::RefCell;

use exports::site::module::assets::Asset as WitAsset;
use exports::site::module::build::{
    Assembled as WitAssembled, BuildEntry as WitBuildEntry, MediaCopy as WitMediaCopy,
    PublishFiles as WitPublishFiles, SharedFile as WitSharedFile,
};
use exports::site::module::content::{AnnotatedEntry as WitAnnotatedEntry, Profile as WitProfile};
use exports::site::module::editor::{
    AddressCheck as WitAddressCheck, AddressHolder as WitAddressHolder,
    AddressState as WitAddressState, InboundKind as WitInboundKind, InboundRef as WitInboundRef,
};
use exports::site::module::site::EntrySummary as WitEntrySummary;
use exports::site::module::snapshot::Caller as WitCaller;
use exports::site::module::types::{
    Diagnostic as WitDiagnostic, HeadMeta as WitHeadMeta, Instance as WitInstance,
    Output as WitOutput, Page as WitPage, Query as WitQuery, Severity as WitSeverity,
};
use render_core::assemble::{Assembled, Resource};
use render_core::assets::{Asset, MediaCopy};
use render_core::build::{BuildEntry, Instance};
use render_core::{
    AddressCheck, AddressState, AnnotatedEntry, ByteRange, Caller, Diagnostic, EntrySummary,
    HeadMeta, Inbound, InboundKind, Output, Page, Profile, PublishFiles, Query, RenderCore,
    Severity,
};

thread_local! {
    /// The one render-core instance of this component. wasm32 is
    /// single-threaded, so this is a plain cell; a component instance can't
    /// be re-entered (render-core imports nothing, so no export runs while
    /// another is on the stack), so no borrow is live when an export starts.
    static CORE: RefCell<RenderCore> = RefCell::new(RenderCore::new());
}

/// Runs `f` with exclusive access to the component's [`RenderCore`].
fn with_core<R>(f: impl FnOnce(&mut RenderCore) -> R) -> R {
    CORE.with(|core| f(&mut core.borrow_mut()))
}

// --- Conversions (pure; unit-tested natively) ---------------------------------

/// A WIT diagnostic from a module (`diagnostics.report`) as the model type
/// (DEC-20 D2). An entry ID that isn't valid (spec §7.6) and a range whose
/// start is after its end are dropped, not trusted: the diagnostic itself
/// survives. The origin is left at its default; render-core sets it from the
/// current caller.
pub fn diagnostic_from_wit(d: WitDiagnostic) -> Diagnostic {
    let mut out = match d.severity {
        WitSeverity::Error => Diagnostic::error(d.code, d.message),
        WitSeverity::Warning => Diagnostic::warning(d.code, d.message),
        WitSeverity::Info => Diagnostic::info(d.code, d.message),
    };
    out.entry = d.entry.and_then(|id| id.parse().ok());
    out.part = d.part;
    out.field = d.field;
    out.range = d
        .range
        .and_then(|(start, end)| ByteRange::new(start, end).ok());
    out
}

/// A model diagnostic as the WIT record. The origin is dropped: WIT has no
/// field for it, and the host knows which call it made (DEC-20 D2).
pub fn diagnostic_to_wit(d: Diagnostic) -> WitDiagnostic {
    WitDiagnostic {
        severity: match d.severity {
            Severity::Error => WitSeverity::Error,
            Severity::Warning => WitSeverity::Warning,
            Severity::Info => WitSeverity::Info,
        },
        code: d.code,
        message: d.message,
        entry: d.entry.map(String::from),
        part: d.part,
        field: d.field,
        range: d.range.map(|r| (r.start(), r.end())),
    }
}

/// [`diagnostic_to_wit`] over a list.
pub fn diagnostics_to_wit(ds: Vec<Diagnostic>) -> Vec<WitDiagnostic> {
    ds.into_iter().map(diagnostic_to_wit).collect()
}

/// A WIT `snapshot.caller` as render-core's [`Caller`] (01 §3.5).
pub fn caller_from_wit(c: WitCaller) -> Caller {
    Caller {
        module_id: c.module_id,
        instance: c.instance,
    }
}

/// A WIT `types.query` as render-core's [`Query`] (A2).
pub fn query_from_wit(q: WitQuery) -> Query {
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

/// render-core's [`Query`] as a WIT `types.query` (A2).
pub fn query_to_wit(q: Query) -> WitQuery {
    WitQuery {
        modules: q.modules,
        path_prefix: q.path_prefix,
        tags_all: q.tags_all,
        series: q.series,
        where_eq: q.where_eq,
        order_by: q.order_by,
        limit: q.limit,
    }
}

/// A WIT `content.profile` as render-core's [`Profile`] (01 §3.1).
pub fn profile_from_wit(p: WitProfile) -> Profile {
    match p {
        WitProfile::Inline => Profile::Inline,
        WitProfile::Block => Profile::Block,
        WitProfile::Note => Profile::Note,
        WitProfile::Fragment => Profile::Fragment,
    }
}

/// render-core's [`HeadMeta`] as the WIT `types.head-meta` (spec §3.9).
pub fn head_meta_to_wit(h: HeadMeta) -> WitHeadMeta {
    WitHeadMeta {
        title: h.title,
        description: h.description,
        image: h.image,
        image_alt: h.image_alt,
        published: h.published,
        modified: h.modified,
    }
}

/// render-core's [`Page`] as the WIT `types.page`.
pub fn page_to_wit(p: Page) -> WitPage {
    WitPage {
        main: p.main,
        head: head_meta_to_wit(p.head),
        libraries: p.libraries,
        search_index: p.search_index.map(query_to_wit),
    }
}

/// The WIT `types.head-meta` as render-core's [`HeadMeta`].
pub fn head_meta_from_wit(h: WitHeadMeta) -> HeadMeta {
    HeadMeta {
        title: h.title,
        description: h.description,
        image: h.image,
        image_alt: h.image_alt,
        published: h.published,
        modified: h.modified,
    }
}

/// The WIT `types.page` as render-core's [`Page`].
pub fn page_from_wit(p: WitPage) -> Page {
    Page {
        main: p.main,
        head: head_meta_from_wit(p.head),
        libraries: p.libraries,
        search_index: p.search_index.map(query_from_wit),
    }
}

/// The WIT `types.output` as render-core's [`Output`]: what a module's
/// `render` returned, passed to `build.assemble-page` (phase 12 decision A).
pub fn output_from_wit(o: WitOutput) -> Output {
    Output {
        page: o.page.map(page_from_wit),
        aux_files: o.aux_files,
    }
}

/// The WIT `build.shared-file` as render-core's [`Resource`] (decision B).
pub fn resource_from_wit(r: WitSharedFile) -> Resource {
    Resource {
        key: r.key,
        path: r.path,
    }
}

/// render-core's [`Assembled`] as the WIT `build.assembled` (decision A).
pub fn assembled_to_wit(a: Assembled) -> WitAssembled {
    WitAssembled {
        path: a.path,
        html: a.html,
        plan: a.plan,
        resources: a.resources,
        warnings: diagnostics_to_wit(a.warnings),
        index: a.index,
    }
}

/// render-core's [`Output`] as the WIT `types.output`.
pub fn output_to_wit(o: Output) -> WitOutput {
    WitOutput {
        page: o.page.map(page_to_wit),
        aux_files: o.aux_files,
    }
}

/// render-core's [`AnnotatedEntry`] as the WIT `content.annotated-entry`.
pub fn annotated_to_wit(a: AnnotatedEntry) -> WitAnnotatedEntry {
    WitAnnotatedEntry {
        header: a.header,
        body: a.body,
        notes: a.notes,
        citations: a.citations,
        bibliography: a.bibliography,
        numbers: a.numbers,
        plain_title: a.plain_title,
        plain_summary: a.plain_summary,
    }
}

/// render-core's [`EntrySummary`] as the WIT `site.entry-summary` (A2, A7).
pub fn entry_summary_to_wit(e: EntrySummary) -> WitEntrySummary {
    WitEntrySummary {
        id: e.id,
        path: e.path,
        url: e.url,
        module: e.module,
        title: e.title,
        subtitle: e.subtitle,
        date: e.date,
        tags: e.tags,
        series: e.series,
        part: e.part,
    }
}

/// render-core's [`PublishFiles`] as the WIT `build.publish-files` (D9, DEC-15).
pub fn publish_files_to_wit(p: PublishFiles) -> WitPublishFiles {
    WitPublishFiles {
        carry: p.carry,
        local_only: p.local_only,
    }
}

/// render-core's [`BuildEntry`] as the WIT `build.build-entry` (01 §2.6).
pub fn build_entry_to_wit(e: BuildEntry) -> WitBuildEntry {
    WitBuildEntry {
        id: e.id,
        file: e.file,
        module: e.module,
        version: e.version,
    }
}

/// render-core's [`Instance`] as the WIT `types.instance` (01 §2.6, A7).
pub fn instance_to_wit(i: Instance) -> WitInstance {
    WitInstance {
        id: i.id,
        path: i.path,
        header: i.header,
        sections: i.sections,
    }
}

/// render-core's [`Asset`] as the WIT `assets.asset` (R6, R7).
pub fn asset_to_wit(a: Asset) -> WitAsset {
    WitAsset {
        url: a.url,
        mime: a.mime,
        bytes: a.bytes,
        width: a.width,
        height: a.height,
    }
}

/// render-core's [`MediaCopy`] as the WIT `build.media-copy` (R6).
pub fn media_copy_to_wit(c: MediaCopy) -> WitMediaCopy {
    WitMediaCopy {
        source: c.source,
        dest: c.dest,
    }
}

/// render-core's [`Inbound`] as the WIT `editor.inbound-ref` (01 §3.3,
/// §5.1; TR6, DEC-35).
pub fn inbound_to_wit(i: Inbound) -> WitInboundRef {
    WitInboundRef {
        path: i.path,
        id: i.id,
        kind: match i.kind {
            InboundKind::Link => WitInboundKind::Link,
            InboundKind::Embed => WitInboundKind::Embed,
        },
        anchor: i.anchor,
    }
}

/// render-core's [`AddressCheck`] as the WIT `editor.address-check` (01
/// §3.5, DEC-35).
pub fn address_check_to_wit(c: AddressCheck) -> WitAddressCheck {
    WitAddressCheck {
        state: match c.state {
            AddressState::Free => WitAddressState::Free,
            AddressState::InUse => WitAddressState::InUse,
            AddressState::Forwards => WitAddressState::Forwards,
            AddressState::Remembered => WitAddressState::Remembered,
            AddressState::Refused => WitAddressState::Refused,
        },
        holder: c.holder.map(|h| WitAddressHolder {
            path: h.path,
            id: h.id,
            title: h.title,
        }),
        reason: c.reason,
    }
}

// --- The component -------------------------------------------------------------

/// The component: one implementation of every exported interface.
#[derive(Debug)]
pub struct Component;

/// The core-module exports, generated by wit-bindgen's `export!`. The glue
/// needs `unsafe` (`export_name` symbols and the canonical-ABI lifting), so
/// this module is the crate's one exception to `unsafe_code = "deny"`; it
/// holds no hand-written code.
#[cfg(target_arch = "wasm32")]
#[allow(unsafe_code)]
mod component_exports {
    use super::Component;

    crate::export!(Component with_types_in crate);
}

mod content_impl {
    use super::exports::site::module::content::{AnnotatedEntry, Guest, Profile};
    use super::exports::site::module::types::{Diagnostic, Html, Json};
    use super::{Component, annotated_to_wit, diagnostics_to_wit, profile_from_wit, with_core};

    impl Guest for Component {
        fn markdown(src: String, p: Profile, refs: Option<Json>) -> Result<Html, Vec<Diagnostic>> {
            let p = profile_from_wit(p);
            with_core(|core| core.markdown(&src, p, refs.as_deref())).map_err(diagnostics_to_wit)
        }

        fn annotated(
            parts: Vec<(String, String)>,
            refs: Option<Json>,
        ) -> Result<AnnotatedEntry, Vec<Diagnostic>> {
            with_core(|core| core.annotated(&parts, refs.as_deref()))
                .map(annotated_to_wit)
                .map_err(diagnostics_to_wit)
        }

        fn bibliography(refs: Json) -> Result<Html, Vec<Diagnostic>> {
            with_core(|core| core.bibliography(&refs)).map_err(diagnostics_to_wit)
        }

        fn plain_text(src: String, p: Profile) -> String {
            let p = profile_from_wit(p);
            with_core(|core| core.plain_text(&src, p))
        }
    }
}

mod site_impl {
    use super::exports::site::module::site::{EntrySummary, Guest};
    use super::exports::site::module::types::{EntryId, Json, Query};
    use super::{Component, entry_summary_to_wit, query_from_wit, with_core};

    impl Guest for Component {
        fn get(id: EntryId) -> Option<EntrySummary> {
            with_core(|core| core.get(&id)).map(entry_summary_to_wit)
        }

        fn find(q: Query) -> Vec<EntrySummary> {
            let q = query_from_wit(q);
            with_core(|core| core.find(&q))
                .into_iter()
                .map(entry_summary_to_wit)
                .collect()
        }

        fn header(id: EntryId) -> Option<Json> {
            with_core(|core| core.header(&id))
        }

        fn config() -> Json {
            with_core(|core| core.config())
        }
    }
}

mod assets_impl {
    use super::exports::site::module::assets::{Asset, Guest};
    use super::exports::site::module::types::Diagnostic;
    use super::{Component, asset_to_wit, diagnostic_to_wit, with_core};

    impl Guest for Component {
        /// R6, R7, requirement M5 (phase 13): resolved for the open call's
        /// instance, and recorded for its copy plan.
        #[allow(
            clippy::result_large_err,
            reason = "the WIT signature returns one diagnostic by value"
        )]
        fn resolve(reference: String) -> Result<Asset, Diagnostic> {
            with_core(|core| core.resolve_asset(&reference))
                .map(asset_to_wit)
                .map_err(diagnostic_to_wit)
        }
    }
}

mod transclusion_impl {
    use super::exports::site::module::transclusion::Guest;
    use super::exports::site::module::types::{Diagnostic, EntryId, Html};
    use super::{Component, diagnostic_to_wit, with_core};

    impl Guest for Component {
        /// TR1, TR2, TR4, TR5 (phase 11 task 3): the copy, or the TR2
        /// message with `W-TX-MISSING` in the open call.
        #[allow(
            clippy::result_large_err,
            reason = "the WIT signature returns one diagnostic by value"
        )]
        fn embed(source: EntryId, anchor: String) -> Result<Html, Diagnostic> {
            with_core(|core| core.embed(&source, &anchor)).map_err(diagnostic_to_wit)
        }
    }
}

mod diagnostics_impl {
    use super::exports::site::module::diagnostics::Guest;
    use super::exports::site::module::types::Diagnostic;
    use super::{Component, diagnostic_from_wit, with_core};

    impl Guest for Component {
        fn report(d: Diagnostic) {
            let d = diagnostic_from_wit(d);
            with_core(|core| core.report(d));
        }
    }
}

mod editor_impl {
    use super::exports::site::module::editor::{AddressCheck, Guest, InboundRef};
    use super::exports::site::module::types::{Diagnostic, EntryId, Json, Output};
    use super::{
        Component, address_check_to_wit, diagnostics_to_wit, inbound_to_wit, output_to_wit,
        with_core,
    };

    impl Guest for Component {
        fn parse_entry(source: String) -> Result<Json, Vec<Diagnostic>> {
            with_core(|core| core.parse_entry(&source)).map_err(diagnostics_to_wit)
        }

        fn serialize_entry(model: Json) -> Result<String, Vec<Diagnostic>> {
            with_core(|core| core.serialize_entry(&model)).map_err(diagnostics_to_wit)
        }

        fn render_preview(id: EntryId) -> Result<Output, Vec<Diagnostic>> {
            with_core(|core| core.render_preview(&id))
                .map(output_to_wit)
                .map_err(diagnostics_to_wit)
        }

        /// 01 §3.4, 04 M6, T8.3 (phase 13): the `svg` profile.
        fn sanitize_svg(svg: String) -> Result<String, Vec<Diagnostic>> {
            with_core(|core| core.sanitize_svg(&svg)).map_err(diagnostics_to_wit)
        }

        /// 01 §3.3, TR6, DEC-35: the entries that link to `id` or embed it,
        /// for the 409 on `unpublish` and `delete`.
        fn inbound(id: EntryId, anchor: Option<String>) -> Vec<InboundRef> {
            with_core(|core| core.inbound(&id, anchor.as_deref()))
                .into_iter()
                .map(inbound_to_wit)
                .collect()
        }

        /// 01 §3.5, DEC-35: the address to offer in the publish window.
        fn suggest_address(title: String, id: EntryId) -> Option<String> {
            with_core(|core| core.suggest_address(&title, &id))
        }

        /// 01 §3.5, §5.1, DEC-35: what an address is to an entry.
        fn check_address(path: String, id: EntryId) -> AddressCheck {
            address_check_to_wit(with_core(|core| core.check_address(&path, &id)))
        }
    }
}

mod snapshot_impl {
    use super::exports::site::module::snapshot::{Caller, Guest};
    use super::exports::site::module::types::Diagnostic;
    use super::{Component, caller_from_wit, diagnostics_to_wit, with_core};

    impl Guest for Component {
        fn load(data: Vec<u8>) -> Result<(), Vec<Diagnostic>> {
            with_core(|core| core.load(&data)).map_err(diagnostics_to_wit)
        }

        fn apply_delta(data: Vec<u8>) -> Result<(), Vec<Diagnostic>> {
            with_core(|core| core.apply_delta(&data)).map_err(diagnostics_to_wit)
        }

        fn enter_call(c: Caller) {
            let c = caller_from_wit(c);
            with_core(|core| core.enter_call(c));
        }

        fn exit_call() -> Vec<Diagnostic> {
            diagnostics_to_wit(with_core(|core| core.exit_call()))
        }
    }
}

mod build_impl {
    use super::exports::site::module::build::{
        Assembled, BuildEntry, EntryInstance, Guest, MediaCopy, PublishFiles, SharedFile,
    };
    use super::exports::site::module::types::{Diagnostic, EntryId, Json, Output};
    use super::{
        Component, assembled_to_wit, build_entry_to_wit, diagnostics_to_wit, instance_to_wit,
        media_copy_to_wit, output_from_wit, publish_files_to_wit, resource_from_wit, with_core,
    };

    impl Guest for Component {
        fn publish_view() -> Result<PublishFiles, Vec<Diagnostic>> {
            with_core(|core| core.publish_view())
                .map(publish_files_to_wit)
                .map_err(diagnostics_to_wit)
        }

        fn entries() -> Result<Vec<BuildEntry>, Vec<Diagnostic>> {
            with_core(|core| core.entries())
                .map(|es| es.into_iter().map(build_entry_to_wit).collect())
                .map_err(diagnostics_to_wit)
        }

        fn instance(id: EntryId) -> Result<EntryInstance, Vec<Diagnostic>> {
            with_core(|core| core.instance(&id))
                .map(instance_to_wit)
                .map_err(diagnostics_to_wit)
        }

        fn assemble_page(
            id: EntryId,
            out: Output,
            resources: Vec<SharedFile>,
        ) -> Result<Assembled, Vec<Diagnostic>> {
            let out = output_from_wit(out);
            let resources: Vec<_> = resources.into_iter().map(resource_from_wit).collect();
            with_core(|core| core.assemble_page(&id, &out, &resources))
                .map(assembled_to_wit)
                .map_err(diagnostics_to_wit)
        }

        fn fragments(id: EntryId) -> Result<Option<Json>, Vec<Diagnostic>> {
            with_core(|core| core.fragments(&id)).map_err(diagnostics_to_wit)
        }

        fn copy_plan(id: EntryId) -> Result<Vec<MediaCopy>, Vec<Diagnostic>> {
            with_core(|core| core.copy_plan(&id))
                .map(|cs| cs.into_iter().map(media_copy_to_wit).collect())
                .map_err(diagnostics_to_wit)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::exports::site::module::{
        assets, build, content, diagnostics, editor, site, snapshot, transclusion,
    };
    use super::*;
    use render_core::Origin;

    /// A fresh render-core for a stateful test (tests may share a thread).
    fn reset_core() {
        CORE.with(|core| *core.borrow_mut() = RenderCore::new());
    }

    fn wit_diagnostic() -> WitDiagnostic {
        WitDiagnostic {
            severity: WitSeverity::Warning,
            code: "W-X".to_owned(),
            message: "m".to_owned(),
            entry: Some("01jfz3k8q2v9w4x5y6z7a8b9c0".to_owned()),
            part: Some("body".to_owned()),
            field: Some("tags".to_owned()),
            range: Some((2, 7)),
        }
    }

    #[test]
    fn d2_diagnostic_from_wit_keeps_every_field() {
        let d = diagnostic_from_wit(wit_diagnostic());
        assert_eq!(d.severity, Severity::Warning);
        assert_eq!(d.code, "W-X");
        assert_eq!(d.message, "m");
        assert_eq!(
            d.entry.as_ref().map(ToString::to_string).as_deref(),
            Some("01jfz3k8q2v9w4x5y6z7a8b9c0")
        );
        assert_eq!(d.part.as_deref(), Some("body"));
        assert_eq!(d.field.as_deref(), Some("tags"));
        assert_eq!(d.range.map(|r| (r.start(), r.end())), Some((2, 7)));
    }

    #[test]
    fn d2_diagnostic_from_wit_drops_invalid_entry_id() {
        for bad in ["", "Upper", "-lead", "has space", &"a".repeat(65)] {
            let mut w = wit_diagnostic();
            w.entry = Some(bad.to_owned());
            let d = diagnostic_from_wit(w);
            assert_eq!(d.entry, None, "{bad:?}");
            assert_eq!(d.code, "W-X", "the diagnostic itself survives");
        }
    }

    #[test]
    fn d2_diagnostic_from_wit_drops_reversed_range() {
        let mut w = wit_diagnostic();
        w.range = Some((7, 2));
        assert_eq!(diagnostic_from_wit(w).range, None);
        let mut w = wit_diagnostic();
        w.range = Some((4, 4));
        assert_eq!(
            diagnostic_from_wit(w).range.map(|r| (r.start(), r.end())),
            Some((4, 4)),
            "an empty range is a position, and valid"
        );
    }

    #[test]
    fn d2_severity_maps_both_ways() {
        for (wit, model) in [
            (WitSeverity::Error, Severity::Error),
            (WitSeverity::Warning, Severity::Warning),
            (WitSeverity::Info, Severity::Info),
        ] {
            let mut w = wit_diagnostic();
            w.severity = wit;
            let d = diagnostic_from_wit(w);
            assert_eq!(d.severity, model);
            assert_eq!(diagnostic_to_wit(d).severity, wit);
        }
    }

    #[test]
    fn d2_diagnostic_to_wit_drops_origin_and_round_trips() {
        let w = wit_diagnostic();
        let mut d = diagnostic_from_wit(w.clone());
        d.origin = Origin::RenderCore;
        assert_eq!(diagnostic_to_wit(d.clone()), w);
        d.origin = Origin::Host;
        assert_eq!(diagnostic_to_wit(d), w, "origin never reaches WIT");
    }

    #[test]
    fn caller_from_wit_maps_every_field() {
        let c = caller_from_wit(WitCaller {
            module_id: "core.blog".to_owned(),
            instance: Some("e1".to_owned()),
        });
        assert_eq!(
            c,
            Caller {
                module_id: "core.blog".to_owned(),
                instance: Some("e1".to_owned()),
            }
        );
    }

    #[test]
    fn a2_query_from_wit_maps_every_field() {
        let q = query_from_wit(WitQuery {
            modules: vec!["core.blog".to_owned()],
            path_prefix: Some("blog".to_owned()),
            tags_all: vec!["a".to_owned(), "b".to_owned()],
            series: Some("s".to_owned()),
            where_eq: vec![("recipe.serves".to_owned(), "4".to_owned())],
            order_by: vec!["-date".to_owned()],
            limit: Some(3),
        });
        assert_eq!(
            q,
            Query {
                modules: vec!["core.blog".to_owned()],
                path_prefix: Some("blog".to_owned()),
                tags_all: vec!["a".to_owned(), "b".to_owned()],
                series: Some("s".to_owned()),
                where_eq: vec![("recipe.serves".to_owned(), "4".to_owned())],
                order_by: vec!["-date".to_owned()],
                limit: Some(3),
            }
        );
    }

    #[test]
    fn a2_entry_summary_to_wit_maps_every_field() {
        let e = entry_summary_to_wit(EntrySummary {
            id: "e1".to_owned(),
            path: "blog/x".to_owned(),
            url: "blog/x/".to_owned(),
            module: "core.blog@1".to_owned(),
            title: "T".to_owned(),
            subtitle: Some("S".to_owned()),
            date: Some("2026-12-13T00:00:00Z".to_owned()),
            tags: vec!["a".to_owned()],
            series: Some("s".to_owned()),
            part: Some(2.0),
        });
        assert_eq!(
            e,
            WitEntrySummary {
                id: "e1".to_owned(),
                path: "blog/x".to_owned(),
                url: "blog/x/".to_owned(),
                module: "core.blog@1".to_owned(),
                title: "T".to_owned(),
                subtitle: Some("S".to_owned()),
                date: Some("2026-12-13T00:00:00Z".to_owned()),
                tags: vec!["a".to_owned()],
                series: Some("s".to_owned()),
                part: Some(2.0),
            }
        );
    }

    #[test]
    fn d9_publish_files_to_wit_maps_both_lists() {
        let p = publish_files_to_wit(PublishFiles {
            carry: vec!["_source/blog/x.md".to_owned()],
            local_only: vec!["_source/drafts/y.md".to_owned()],
        });
        assert_eq!(p.carry, ["_source/blog/x.md"]);
        assert_eq!(p.local_only, ["_source/drafts/y.md"]);
    }

    /// 04 M6, T8.3 (phase 13): `editor.sanitize-svg` answers as
    /// render-core's `svg` profile does: a script is gone, a file that
    /// isn't SVG is E-SVG. Phase 13 implements the last function phase 06
    /// left `E-UNIMPLEMENTED`.
    #[test]
    fn m6_sanitize_svg_delegates_to_render_core() {
        let core = RenderCore::new();
        for svg in [
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script>\
             <rect width=\"1\" height=\"1\" onclick=\"x()\"/></svg>",
            "<html><body>not svg</body></html>",
            "",
        ] {
            let got = <Component as editor::Guest>::sanitize_svg(svg.to_owned());
            assert_eq!(
                got,
                core.sanitize_svg(svg).map_err(diagnostics_to_wit),
                "{svg}"
            );
            if let Ok(out) = &got {
                assert!(!out.contains("script") && !out.contains("onclick"), "{out}");
            }
        }
        let e =
            <Component as editor::Guest>::sanitize_svg("<p>x</p>".to_owned()).expect_err("not SVG");
        assert_eq!(e[0].code, render_core::sanitize::E_SVG);
        assert_eq!(e[0].severity, WitSeverity::Error);
    }

    /// 01 §3.3, TR6, DEC-35: `editor.inbound` answers as render-core does,
    /// by anchor and for every anchor and link, and maps each field.
    #[test]
    fn tr6_inbound_delegates_to_render_core() {
        reset_core();
        assert!(<Component as editor::Guest>::inbound("src".to_owned(), None).is_empty());
        let snap = br#"{"version":1,"profile":"editor","entries":[
            {"path":"_source/blog/src.md",
             "source":"+++\nid = \"src\"\n+++\n::: title\nT\n:::\n::: body\n[]{anchor-block=x}A.\n\n[]{anchor-block=y}B.\n:::\n"},
            {"path":"_source/blog/a.md",
             "source":"+++\nid = \"a\"\n+++\n::: title\nT\n:::\n::: body\n![](tx:src#y)\n\n![](tx:src#x)\n:::\n"},
            {"path":"_source/b.md",
             "source":"+++\n+++\n::: title\nT\n:::\n::: body\n![](tx:src#x) [l](entry:src)\n:::\n"}]}"#;
        assert_eq!(<Component as snapshot::Guest>::load(snap.to_vec()), Ok(()));
        let mut expected = RenderCore::new();
        expected.load(snap).expect("loads");
        for (id, anchor) in [
            ("src", None),
            ("src", Some("x")),
            ("src", Some("q")),
            ("a", None),
        ] {
            assert_eq!(
                <Component as editor::Guest>::inbound(id.to_owned(), anchor.map(str::to_owned)),
                expected
                    .inbound(id, anchor)
                    .into_iter()
                    .map(inbound_to_wit)
                    .collect::<Vec<_>>(),
                "{id} {anchor:?}"
            );
        }
        let all = <Component as editor::Guest>::inbound("src".to_owned(), None);
        let got: Vec<_> = all
            .iter()
            .map(|r| {
                (
                    r.path.as_str(),
                    r.id.as_deref(),
                    r.kind,
                    r.anchor.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("b", None, WitInboundKind::Embed, Some("x")),
                ("blog/a", Some("a"), WitInboundKind::Embed, Some("x")),
                ("blog/a", Some("a"), WitInboundKind::Embed, Some("y")),
                ("b", None, WitInboundKind::Link, None),
            ]
        );
    }

    const ENTRY: &str = "+++\nformat = \"blog-entry/1\"\nid = \"e1\"\n+++\n::: title\nT\n:::\n\
                         ::: body\nSome *[]{ann-start=a}text[]{ann-end=a}*.\n:::\n\
                         ::: notes\n[^a]: A note.\n:::\n";

    #[test]
    fn dec10_content_functions_delegate_to_render_core() {
        reset_core();
        let mut core = RenderCore::new();
        for (src, p, rp) in [
            ("# Title $x$", content::Profile::Inline, Profile::Inline),
            ("- a\n- b", content::Profile::Block, Profile::Block),
            ("*n*", content::Profile::Note, Profile::Note),
            (
                "![x](cite:k)",
                content::Profile::Fragment,
                Profile::Fragment,
            ),
        ] {
            assert_eq!(
                <Component as content::Guest>::markdown(src.to_owned(), p, None),
                core.markdown(src, rp, None).map_err(diagnostics_to_wit),
            );
            assert_eq!(
                <Component as content::Guest>::plain_text(src.to_owned(), p),
                core.plain_text(src, rp),
            );
        }
        let parts = vec![
            ("title".to_owned(), "T".to_owned()),
            (
                "body".to_owned(),
                "[]{ann-start=a}x[]{ann-end=a}".to_owned(),
            ),
            ("notes".to_owned(), "[^a]: A.".to_owned()),
        ];
        assert_eq!(
            <Component as content::Guest>::annotated(parts.clone(), None),
            core.annotated(&parts, None)
                .map(annotated_to_wit)
                .map_err(diagnostics_to_wit),
        );
    }

    #[test]
    fn dec10_editor_functions_delegate_to_render_core() {
        reset_core();
        let mut core = RenderCore::new();
        let parsed = <Component as editor::Guest>::parse_entry(ENTRY.to_owned());
        assert_eq!(parsed, core.parse_entry(ENTRY).map_err(diagnostics_to_wit));
        // `{"diagnostics":[…],"model":{…}}`: keys in order, model last.
        let json = parsed.as_deref().expect("valid");
        let model = json
            .split_once(",\"model\":")
            .and_then(|(_, m)| m.strip_suffix('}'))
            .expect("a model")
            .to_owned();
        assert_eq!(
            <Component as editor::Guest>::serialize_entry(model.clone()),
            core.serialize_entry(&model).map_err(diagnostics_to_wit),
        );
        assert_eq!(
            <Component as editor::Guest>::serialize_entry(model),
            Ok(ENTRY.to_owned())
        );
        let source: String = ENTRY
            .chars()
            .flat_map(|c| match c {
                '\n' => vec!['\\', 'n'],
                '"' => vec!['\\', '"'],
                c => vec![c],
            })
            .collect();
        let snap = format!(
            "{{\"version\":1,\"profile\":\"editor\",\"entries\":[{{\"path\":\
             \"_source/blog/x.md\",\"source\":\"{source}\"}}],\"config\":null,\
             \"lock\":null,\"manifests\":[],\"files\":[]}}"
        );
        assert_eq!(
            <Component as snapshot::Guest>::load(snap.clone().into_bytes()),
            Ok(())
        );
        core.load(snap.as_bytes()).expect("loads");
        for id in ["e1", "missing"] {
            assert_eq!(
                <Component as editor::Guest>::render_preview(id.to_owned()),
                core.render_preview(id)
                    .map(output_to_wit)
                    .map_err(diagnostics_to_wit),
            );
        }
        // `transclusion.embed` (phase 11 task 3): the TR2 message for a
        // missing anchor, E-EMBED-SYNTAX for a malformed reference.
        for (entry, anchor) in [("e1", "nope"), ("gone", "x"), ("E1", "x"), ("e1", "")] {
            assert_eq!(
                <Component as transclusion::Guest>::embed(entry.to_owned(), anchor.to_owned()),
                core.embed(entry, anchor).map_err(diagnostic_to_wit),
            );
        }
    }

    // The wiring tests run the same calls on a separate `RenderCore` and
    // expect the component to answer exactly as render-core does, so they
    // hold whatever render-core returns (DEC-10, 05 S1).

    #[test]
    fn dec10_snapshot_load_and_delta_delegate_to_render_core() {
        reset_core();
        let mut expected = RenderCore::new();
        for data in [&b"not json"[..], br#"{"version":1}"#] {
            assert_eq!(
                <Component as snapshot::Guest>::load(data.to_vec()),
                expected.load(data).map_err(diagnostics_to_wit),
            );
            assert_eq!(
                <Component as snapshot::Guest>::apply_delta(data.to_vec()),
                expected.apply_delta(data).map_err(diagnostics_to_wit),
            );
        }
    }

    #[test]
    fn d2_report_inside_a_call_delegates_to_render_core() {
        reset_core();
        let caller = || snapshot::Caller {
            module_id: "core.blog".to_owned(),
            instance: Some("e1".to_owned()),
        };
        <Component as snapshot::Guest>::enter_call(caller());
        <Component as diagnostics::Guest>::report(wit_diagnostic());
        let got = <Component as snapshot::Guest>::exit_call();

        let mut expected = RenderCore::new();
        expected.enter_call(caller_from_wit(caller()));
        expected.report(diagnostic_from_wit(wit_diagnostic()));
        assert_eq!(got, diagnostics_to_wit(expected.exit_call()));
    }

    #[test]
    fn a2_site_queries_delegate_to_render_core() {
        reset_core();
        let expected = RenderCore::new();
        assert_eq!(
            <Component as site::Guest>::get("e1".to_owned()),
            expected.get("e1").map(entry_summary_to_wit)
        );
        let q = WitQuery {
            modules: Vec::new(),
            path_prefix: None,
            tags_all: Vec::new(),
            series: None,
            where_eq: Vec::new(),
            order_by: Vec::new(),
            limit: None,
        };
        assert_eq!(
            <Component as site::Guest>::find(q.clone()),
            expected
                .find(&query_from_wit(q))
                .into_iter()
                .map(entry_summary_to_wit)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            <Component as site::Guest>::header("e1".to_owned()),
            expected.header("e1")
        );
        assert_eq!(<Component as site::Guest>::config(), expected.config());
    }

    #[test]
    fn d9_publish_view_delegates_to_render_core() {
        reset_core();
        assert_eq!(
            <Component as build::Guest>::publish_view(),
            RenderCore::new()
                .publish_view()
                .map(publish_files_to_wit)
                .map_err(diagnostics_to_wit)
        );
    }

    /// 01 §2.6, A7 (phase 13): `build.entries` and `build.instance` answer
    /// as render-core does, refusals included.
    #[test]
    fn a7_build_entries_and_instance_delegate_to_render_core() {
        reset_core();
        let mut expected = RenderCore::new();
        let check = |expected: &RenderCore| {
            assert_eq!(
                <Component as build::Guest>::entries(),
                expected
                    .entries()
                    .map(|es| es.into_iter().map(build_entry_to_wit).collect())
                    .map_err(diagnostics_to_wit)
            );
            for id in ["e1", "gone"] {
                assert_eq!(
                    <Component as build::Guest>::instance(id.to_owned()),
                    expected
                        .instance(id)
                        .map(instance_to_wit)
                        .map_err(diagnostics_to_wit)
                );
            }
        };
        check(&expected);
        let snap = br#"{"version":1,"profile":"publish","entries":[{"path":"_source/e.md",
            "source":"+++\nid = \"e1\"\n+++\n::: title\nT\n:::\n::: body\nB\n:::\n"}]}"#;
        assert_eq!(<Component as snapshot::Guest>::load(snap.to_vec()), Ok(()));
        expected.load(snap).expect("loads");
        check(&expected);
        let inst = <Component as build::Guest>::instance("e1".to_owned()).expect("instance");
        assert_eq!((inst.id.as_str(), inst.path.as_str()), ("e1", "e"));
        assert_eq!(inst.header, r#"{"id":"e1"}"#);
        assert_eq!(
            inst.sections,
            [
                ("title".to_owned(), "T\n".to_owned()),
                ("body".to_owned(), "B\n".to_owned())
            ]
        );
    }

    /// R6, R7, requirement M5 (phase 13): `assets.resolve` resolves for the
    /// open call's instance, as render-core does, refusals included.
    #[test]
    #[allow(
        clippy::result_large_err,
        reason = "the WIT signature returns one diagnostic by value"
    )]
    fn r6_assets_resolve_delegates_to_render_core() {
        reset_core();
        let snap = br#"{"version":1,"profile":"publish",
            "files":[{"path":"_source/blog/f.png","bytes":9,"mime":"image/png",
                      "width":4,"height":3}],
            "entries":[{"path":"_source/blog/e.md",
            "source":"+++\nid = \"e1\"\n+++\n::: title\nT\n:::\n::: body\nB\n:::\n"}]}"#;
        assert_eq!(<Component as snapshot::Guest>::load(snap.to_vec()), Ok(()));
        let mut expected = RenderCore::new();
        expected.load(snap).expect("loads");
        let caller = || snapshot::Caller {
            module_id: "t.m".to_owned(),
            instance: Some("e1".to_owned()),
        };
        let resolve = |r: &str| <Component as assets::Guest>::resolve(r.to_owned());
        // Outside a call there is no instance to resolve for.
        assert_eq!(
            resolve("f.png"),
            expected
                .resolve_asset("f.png")
                .map(asset_to_wit)
                .map_err(diagnostic_to_wit)
        );
        <Component as snapshot::Guest>::enter_call(caller());
        expected.enter_call(caller_from_wit(caller()));
        for r in ["f.png", "x.html", "../f.png", "module:a.png"] {
            assert_eq!(
                resolve(r),
                expected
                    .resolve_asset(r)
                    .map(asset_to_wit)
                    .map_err(diagnostic_to_wit),
                "{r}"
            );
        }
        let a = resolve("f.png").expect("resolves");
        assert_eq!(
            (a.url.as_str(), a.mime.as_str(), a.bytes, a.width, a.height),
            ("f.png", "image/png", 9, Some(4), Some(3))
        );
        let _ = <Component as snapshot::Guest>::exit_call();
    }

    /// R6, requirement M5 (phase 13): `build.copy-plan` answers as
    /// render-core does, refusals included.
    #[test]
    fn r6_copy_plan_delegates_to_render_core() {
        reset_core();
        let snap = br#"{"version":1,"profile":"publish",
            "files":["_source/blog/f.png","_source/blog/x.html"],
            "entries":[{"path":"_source/blog/e.md",
            "source":"+++\nid = \"e1\"\n+++\n::: title\nT\n:::\n::: body\n![](f.png)\n:::\n"},
            {"path":"_source/blog/bad.md",
            "source":"+++\nid = \"bad\"\n+++\n::: title\nT\n:::\n::: body\n![](x.html)\n:::\n"}]}"#;
        assert_eq!(<Component as snapshot::Guest>::load(snap.to_vec()), Ok(()));
        let mut expected = RenderCore::new();
        expected.load(snap).expect("loads");
        for id in ["e1", "bad", "gone"] {
            assert_eq!(
                <Component as build::Guest>::copy_plan(id.to_owned()),
                expected
                    .copy_plan(id)
                    .map(|cs| cs.into_iter().map(media_copy_to_wit).collect())
                    .map_err(diagnostics_to_wit),
                "{id}"
            );
        }
        let plan = <Component as build::Guest>::copy_plan("e1".to_owned()).expect("a plan");
        assert_eq!(
            plan.iter()
                .map(|c| (c.source.as_str(), c.dest.as_str()))
                .collect::<Vec<_>>(),
            [("_source/blog/f.png", "blog/e/f.png")]
        );
    }

    #[test]
    fn a7_build_entry_to_wit_maps_every_field() {
        let e = build_entry_to_wit(BuildEntry {
            id: "e1".to_owned(),
            file: "_source/e.md".to_owned(),
            module: "core.blog".to_owned(),
            version: "1.0.0".to_owned(),
        });
        assert_eq!(
            (e.id, e.file, e.module, e.version),
            (
                "e1".to_owned(),
                "_source/e.md".to_owned(),
                "core.blog".to_owned(),
                "1.0.0".to_owned()
            )
        );
    }

    #[test]
    fn phase08_profile_from_wit_maps_every_profile() {
        assert_eq!(profile_from_wit(WitProfile::Inline), Profile::Inline);
        assert_eq!(profile_from_wit(WitProfile::Block), Profile::Block);
        assert_eq!(profile_from_wit(WitProfile::Note), Profile::Note);
        assert_eq!(profile_from_wit(WitProfile::Fragment), Profile::Fragment);
    }

    #[test]
    fn phase08_output_to_wit_maps_every_field() {
        let head = HeadMeta {
            title: "T".to_owned(),
            description: Some("D".to_owned()),
            image: Some("i.png".to_owned()),
            image_alt: Some("A".to_owned()),
            published: Some("2026-12-09T00:00:00Z".to_owned()),
            modified: Some("2026-12-10T00:00:00Z".to_owned()),
        };
        let query = Query {
            modules: vec!["core.blog".to_owned()],
            limit: Some(3),
            ..Query::default()
        };
        let out = output_to_wit(Output {
            page: Some(Page {
                main: "<p>x</p>".to_owned(),
                head,
                libraries: vec!["katex".to_owned()],
                search_index: Some(query),
            }),
            aux_files: vec![("feed.xml".to_owned(), b"<x/>".to_vec())],
        });
        let page = out.page.expect("page");
        assert_eq!(page.main, "<p>x</p>");
        assert_eq!(page.head.title, "T");
        assert_eq!(page.head.description.as_deref(), Some("D"));
        assert_eq!(page.head.image.as_deref(), Some("i.png"));
        assert_eq!(page.head.image_alt.as_deref(), Some("A"));
        assert_eq!(page.head.published.as_deref(), Some("2026-12-09T00:00:00Z"));
        assert_eq!(page.head.modified.as_deref(), Some("2026-12-10T00:00:00Z"));
        assert_eq!(page.libraries, ["katex"]);
        let q = page.search_index.expect("query");
        assert_eq!(q.modules, ["core.blog"]);
        assert_eq!(q.limit, Some(3));
        assert_eq!(out.aux_files, [("feed.xml".to_owned(), b"<x/>".to_vec())]);
    }

    #[test]
    fn phase08_annotated_to_wit_maps_every_field() {
        let a = annotated_to_wit(AnnotatedEntry {
            header: "h".to_owned(),
            body: "b".to_owned(),
            notes: "n".to_owned(),
            citations: Some("c".to_owned()),
            bibliography: Some("y".to_owned()),
            numbers: r#"{"a":1}"#.to_owned(),
            plain_title: "t".to_owned(),
            plain_summary: "s".to_owned(),
        });
        assert_eq!(
            (a.header, a.body, a.notes, a.citations, a.bibliography),
            (
                "h".to_owned(),
                "b".to_owned(),
                "n".to_owned(),
                Some("c".to_owned()),
                Some("y".to_owned())
            )
        );
        assert_eq!(
            (a.numbers, a.plain_title, a.plain_summary),
            (r#"{"a":1}"#.to_owned(), "t".to_owned(), "s".to_owned())
        );
    }
}

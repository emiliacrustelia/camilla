//! The site build itself (02 §2.2, §2.3, §3.4; 01 §3.2, §3.4, §8; D5, D9;
//! 04 M8, M9, M12; phase 13 decisions C–H).
//!
//! [`build`] loads the publish snapshot into render-core, then for every
//! published entry, in file order, on one host:
//!
//! 1. render-core gives its instance (`build.instance`), and the module
//!    chain the lock resolves renders it (the output caps hold, G);
//! 2. `build.copy-plan` lists the files its page uses;
//! 3. the host builds the shared-file table: the chain's library files
//!    (`lib:<owner>/<file>` → `shared/lib/<owner>/<name>.<hash12>.<ext>`),
//!    the page's media (`media:<_source path>` → its copy), and the site's
//!    default image (`shared/media/<name>.<hash12>.<ext>`, decision D);
//! 4. `build.assemble-page` returns the document;
//! 5. the host writes the page, then (only after assembly succeeded,
//!    DEC-25) its aux files, its `index.json` and its `fragments.json`,
//!    then executes the copies, checking each one again (04 M8).
//!
//! Every `build.*` call has its own 10 s deadline inside the build's 300 s
//! (decision F). `site/` is exactly what the build wrote (D5). Any error
//! diagnostic fails the whole build; nothing is partial (02 §2.2).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use model::effective::{EffectiveManifest, fold};
use model::{Diagnostic, EntryPath, Manifest, ModuleId, Origin, SafePath, Severity, SiteConfig};
use module_host::HostError;
use module_host::codes::{E_MODULE_CHAIN, E_MODULE_LOCK};
use module_host::linker::{
    BuildBudget, LoadedModule, ModuleHost, ModuleSpec, WIT_VERSION, instance_from_rc, output_to_rc,
};
use module_host::rc::bindings::exports::site::module as rcx;
use module_host::rc::bindings::exports::site::module::types::Diagnostic as WitDiagnostic;
use module_host::rc::from_wit_list;
use module_host::registry::Registry;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::codes::{E_BUILD_HOST, E_MEDIA_COPY, E_SITE_SIZE, W_MEDIA_METADATA};
use crate::media::{self, SITE_LIMIT_BYTES};
use crate::snapshot::publish_snapshot;
use crate::tree::{Tree, hex};
use crate::workspace::{CONFIG_PATH, Inputs, LOCK_PATH, LockedModule, SOURCE_DIR};

/// The published site's root in the repository (DEC-11).
pub const SITE_DIR: &str = "site/";
/// `.site/build.json` (02 §3.4).
pub const BUILD_JSON: &str = ".site/build.json";
/// `.site/check-plan.json` (01 §8).
pub const CHECK_PLAN_JSON: &str = ".site/check-plan.json";
/// The pinned KaTeX version (DEC-7, DEC-17), recorded in `build.json`.
pub const KATEX_VERSION: &str = "0.18.10";
/// The editor's version; render-core ships in the same release, so it is
/// render-core's too (`build.json`, 02 §3.4).
pub const EDITOR_VERSION: &str = env!("CARGO_PKG_VERSION");

/// A successful build.
#[derive(Debug)]
pub struct Built {
    /// `site/**`, `.site/build.json` and `.site/check-plan.json`, by
    /// repository path.
    pub tree: Tree,
    /// The `_source/` files the commit carries, sorted: the publish view's
    /// `carry` and every copied source (phase 13 plan).
    pub carry: Vec<String>,
    /// The `_source/` files that stay on this machine (D9).
    pub local_only: Vec<String>,
    /// Location, owner and camera metadata found in carried images, by
    /// repository path (D10, DEC-19; the report's assets, 01 §5.1).
    pub metadata: BTreeMap<String, Vec<media_meta::Finding>>,
    /// Every warning, in the order found.
    pub warnings: Vec<Diagnostic>,
}

/// Builds the site from what [`crate::gather`] read. `host` must be fresh
/// or idle: the build loads its own snapshot into render-core. On failure,
/// returns every diagnostic, errors and warnings.
pub fn build(
    inputs: &Inputs,
    registry: &Registry,
    host: &ModuleHost,
    budget: &BuildBudget,
) -> Result<Built, Vec<Diagnostic>> {
    let mut b = Builder {
        inputs,
        registry,
        host,
        budget,
        diags: inputs.warnings.clone(),
        loaded: BTreeMap::new(),
        tree: Tree::new(),
        shared: BTreeMap::new(),
        used_shared: BTreeSet::new(),
        pages: BTreeMap::new(),
        plans: BTreeMap::new(),
        copied: BTreeSet::new(),
        default_sources: BTreeMap::new(),
        default_image: None,
    };
    let snapshot = publish_snapshot(inputs)?;
    match host
        .render_core()
        .map_err(|e| vec![host_error(&e)])?
        .load_snapshot(&snapshot)
    {
        Err(t) => return Err(vec![*t.diagnostic]),
        Ok(Err(ds)) => return Err(ds),
        Ok(Ok(())) => {}
    }
    let view = b.call("publish-view", None, |rc, s| {
        rc.site_module_build().call_publish_view(s)
    })?;
    let entries = b.call("entries", None, |rc, s| {
        rc.site_module_build().call_entries(s)
    })?;
    let config = match inputs.text(CONFIG_PATH) {
        Ok(Some(src)) => SiteConfig::parse(src).ok(),
        _ => None,
    };
    for e in &entries {
        if let Err(ds) = b.entry(e, config.as_ref()) {
            b.diags.extend(ds);
        }
    }
    b.write_shared();
    let carry: BTreeSet<String> = view
        .carry
        .into_iter()
        .chain(b.copied.iter().cloned())
        .collect();
    no_drafts(&carry)?;
    let local_only = view
        .local_only
        .into_iter()
        .filter(|p| !carry.contains(p))
        .collect();
    let carry: Vec<String> = carry.into_iter().collect();
    let metadata = b.scan_metadata(&carry);
    b.check_sizes(&carry);
    b.write_reports(&carry);
    if b.diags.iter().any(|d| d.severity == Severity::Error) {
        return Err(b.diags);
    }
    Ok(Built {
        tree: b.tree,
        carry,
        local_only,
        metadata,
        warnings: b.diags,
    })
}

/// render-core checks its own list (`E-DRAFT-CARRY`); this one has the files
/// the pages copy as well (04 M12(a), T6.9). The message names no file, as a
/// build's report can be public (T4.7).
fn no_drafts(carry: &BTreeSet<String>) -> Result<(), Vec<Diagnostic>> {
    if carry.iter().any(|f| model::in_drafts_folder(f)) {
        return Err(vec![Diagnostic::error(
            "E-DRAFT-CARRY",
            "a draft's file was about to be published, so nothing is",
        )]);
    }
    Ok(())
}

/// A page's `build.json` record (02 §3.4).
struct PageRecord {
    entry: String,
    module: String,
    resources: Vec<String>,
}

struct Builder<'a> {
    inputs: &'a Inputs,
    registry: &'a Registry,
    host: &'a ModuleHost,
    budget: &'a BuildBudget,
    diags: Vec<Diagnostic>,
    /// Loaded module chains, by the id they render for.
    loaded: BTreeMap<ModuleId, Arc<LoadedModule>>,
    tree: Tree,
    /// Shared files the host can publish, by their path from the site root.
    shared: BTreeMap<String, Arc<[u8]>>,
    /// The shared files some page uses.
    used_shared: BTreeSet<String>,
    pages: BTreeMap<String, PageRecord>,
    /// Each page's check-plan entry, by page folder.
    plans: BTreeMap<String, Value>,
    /// The `_source/` files some copy published.
    copied: BTreeSet<String>,
    /// The default image's published path → its `_source/` file.
    default_sources: BTreeMap<String, String>,
    /// The default image's published path, once worked out (`Some(None)`:
    /// it isn't there or can't be published).
    default_image: Option<Option<String>>,
}

impl<'a> Builder<'a> {
    /// Runs one `build.*` or `editor.*` export of render-core with the
    /// build's deadlines (decision F, 04 M9).
    fn call<T>(
        &self,
        call: &str,
        entry: Option<&str>,
        f: impl FnOnce(
            &module_host::rc::bindings::RenderCore,
            &mut wasmtime::Store<module_host::rc::RcState>,
        ) -> wasmtime::Result<Result<T, Vec<WitDiagnostic>>>,
    ) -> Result<T, Vec<Diagnostic>> {
        match self.host.build_call(self.budget, call, entry, f) {
            Err(e) => Err(vec![host_error(&e)]),
            Ok(Err(d)) => Err(vec![*d]),
            // Never an empty list: callers take the first (rust.md: no
            // panic on module output).
            Ok(Ok(Err(ds))) if ds.is_empty() => Err(vec![Diagnostic::error(
                E_BUILD_HOST,
                format!("render-core's {call} failed without saying why"),
            )]),
            Ok(Ok(Err(ds))) => Err(from_wit_list(ds, &Origin::RenderCore)),
            Ok(Ok(Ok(v))) => Ok(v),
        }
    }

    /// One published entry, steps 1–5.
    fn entry(
        &mut self,
        e: &rcx::build::BuildEntry,
        config: Option<&SiteConfig>,
    ) -> Result<(), Vec<Diagnostic>> {
        let id = &e.id;
        let file = SafePath::parse(&e.file).map_err(|err| refuse(format!("{}: {err}", e.file)))?;
        // An address: a file in `_source/_drafts/` is refused here too, so
        // a draft without one never gets a page (DEC-35, 04 M12(a)).
        let entry_path = EntryPath::from_source_file(&file)
            .map_err(|err| refuse(format!("{}: {err}", e.file)))?;
        let page = match entry_path.as_str() {
            "" => String::new(),
            p => format!("{p}/"),
        };
        let module_id = ModuleId::parse(&e.module)
            .map_err(|err| refuse(format!("{}'s module {:?}: {err}", e.file, e.module)))?;
        let chain = self.chain(&module_id)?;
        let effective = effective(&chain)?;
        let loaded = self.load(&chain).map_err(|d| vec![*d])?;

        // 1. Render.
        let inst = self.call("instance", Some(id), |rc, s| {
            rc.site_module_build().call_instance(s, id)
        })?;
        let inst = instance_from_rc(inst);
        let outcome = self
            .host
            .render(&loaded, &inst, self.budget)
            .map_err(|err| vec![host_error(&err)])?;
        let failed = outcome.failed();
        self.diags.extend(outcome.diagnostics);
        let Some(out) = outcome.value.filter(|_| !failed) else {
            return Ok(()); // its errors are in the diagnostics now
        };

        // 2. The copy plan, checked again by the host (04 M8).
        let plan = self.call("copy-plan", Some(id), |rc, s| {
            rc.site_module_build().call_copy_plan(s, id)
        })?;
        let mut copies = Vec::new();
        let mut errors = Vec::new();
        for c in &plan {
            match self.copy_source(c, &file, &page, &chain) {
                Ok(bytes) => copies.push((c, bytes)),
                Err(d) => errors.push(*d),
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }

        // 3. The shared-file table.
        let mut table = Vec::new();
        for (owner, lib) in &effective.libraries {
            for f in lib.css.iter().chain(std::iter::once(&lib.script)) {
                let Some(bytes) = chain
                    .iter()
                    .find(|m| &m.id == owner)
                    .and_then(|m| m.package.file(f.as_str()))
                else {
                    return Err(refuse(format!(
                        "{owner}'s library {:?} names {f}, which its package doesn't have",
                        lib.name
                    )));
                };
                // `lib/badge.js` → `shared/lib/<owner>/badge.<hash>.js`: a
                // package keeps its libraries in `lib/` (01 §2.1).
                let name = f.as_str().strip_prefix("lib/").unwrap_or(f.as_str());
                let path = hashed(&format!("shared/lib/{owner}"), name, bytes);
                self.shared
                    .entry(path.clone())
                    .or_insert_with(|| Arc::from(bytes));
                table.push(shared_file(format!("lib:{owner}/{f}"), path));
            }
        }
        let mut media_keys = BTreeSet::new();
        for (c, _) in &copies {
            if c.source.starts_with("_source/") && media_keys.insert(c.source.clone()) {
                table.push(shared_file(format!("media:{}", c.source), c.dest.clone()));
            }
        }
        if let Some(default) = config.and_then(|c| c.default_image.as_ref()) {
            let source = format!("{SOURCE_DIR}/{default}");
            if !media_keys.contains(&source)
                && let Some(path) = self.default_image(&source, default.file_name())
            {
                table.push(shared_file(format!("media:{source}"), path.clone()));
                // Carried only if a page uses it (DEC-20 D10: it counts
                // as a use); see `write_shared`.
                self.default_sources.insert(path, source);
            }
        }

        // 4. Assembly.
        let rc_out = output_to_rc(out.clone());
        let assembled = self.call("assemble-page", Some(id), |rc, s| {
            rc.site_module_build()
                .call_assemble_page(s, id, &rc_out, &table)
        })?;
        self.diags
            .extend(from_wit_list(assembled.warnings, &Origin::RenderCore));

        // 5. Outputs: the page, then aux files and index.json (DEC-25),
        // then fragments.json and the copies.
        let mut errors = Vec::new();
        let mut put = |tree: &mut Tree, path: String, data: Vec<u8>| {
            if let Err(d) = tree.insert(&path, data) {
                errors.push(*d);
            }
        };
        let base = format!("{SITE_DIR}{}", assembled.path);
        if !assembled.html.is_empty() {
            put(
                &mut self.tree,
                format!("{base}index.html"),
                assembled.html.into_bytes(),
            );
        }
        for (name, data) in out.aux_files {
            put(&mut self.tree, format!("{base}{name}"), data);
        }
        if let Some(index) = assembled.index {
            put(
                &mut self.tree,
                format!("{base}index.json"),
                index.into_bytes(),
            );
        }
        let fragments = self.call("fragments", Some(id), |rc, s| {
            rc.site_module_build().call_fragments(s, id)
        })?;
        if let Some(f) = fragments {
            put(
                &mut self.tree,
                format!("{base}fragments.json"),
                f.into_bytes(),
            );
        }
        for (c, bytes) in copies {
            put(&mut self.tree, format!("{SITE_DIR}{}", c.dest), bytes);
            if c.source.starts_with("_source/") {
                self.copied.insert(c.source.clone());
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        for r in &assembled.resources {
            self.used_shared.insert(r.clone());
        }
        if assembled.plan != "null" {
            let plan: Value = serde_json::from_str(&assembled.plan).map_err(|err| {
                refuse(format!(
                    "render-core's check plan for {id} isn't JSON: {err}"
                ))
            })?;
            self.plans.insert(assembled.path.clone(), plan);
        }
        self.pages.insert(
            assembled.path,
            PageRecord {
                entry: id.to_owned(),
                module: format!("{}@{}", e.module, e.version),
                resources: assembled.resources,
            },
        );
        Ok(())
    }

    /// The module chain for `id` as the lock resolves it, child first
    /// (01 §2.4; DEC-14 D8).
    fn chain(&self, id: &ModuleId) -> Result<Vec<&'a LockedModule>, Vec<Diagnostic>> {
        let inputs: &'a Inputs = self.inputs;
        let Some(head) = inputs.modules.get(id) else {
            return Err(vec![Diagnostic::error(
                E_MODULE_LOCK,
                format!("{id} isn't in the site lock"),
            )]);
        };
        let entries =
            self.registry
                .resolve_chain(&head.id, &head.version, Some(&self.inputs.lock))?;
        let mut chain = Vec::with_capacity(entries.len());
        for r in entries {
            match inputs.modules.get(&r.id).filter(|m| m.version == r.version) {
                Some(m) => chain.push(m),
                None => {
                    return Err(vec![Diagnostic::error(
                        E_MODULE_LOCK,
                        format!("{} {} isn't in the site lock", r.id, r.version),
                    )]);
                }
            }
        }
        Ok(chain)
    }

    /// Loads `chain[0]` with its renderer's owner and that owner's loaded
    /// parent (01 §2.4, §4.4), once per build.
    fn load(&mut self, chain: &[&LockedModule]) -> Result<Arc<LoadedModule>, Box<Diagnostic>> {
        let [head, ..] = chain else {
            return Err(Box::new(Diagnostic::error(
                E_MODULE_CHAIN,
                "the module chain is empty",
            )));
        };
        if let Some(m) = self.loaded.get(&head.id) {
            return Ok(Arc::clone(m));
        }
        let deadline_ms = effective(chain).map_err(first)?.deadline_ms;
        let Some(k) = chain.iter().position(|m| m.component.is_some()) else {
            return Err(Box::new(Diagnostic::error(
                E_MODULE_CHAIN,
                format!("no module in {}'s chain has a renderer", head.id),
            )));
        };
        let parent = match chain.get(k + 1..) {
            Some(rest) if !rest.is_empty() => Some(self.load(rest)?),
            _ => None,
        };
        let owner = chain[k];
        let Some(component) = owner.component.as_ref() else {
            return Err(Box::new(Diagnostic::error(
                E_MODULE_CHAIN,
                "unreachable: no renderer",
            )));
        };
        let m = self.host.load(ModuleSpec {
            id: head.id.clone(),
            deadline_ms,
            capabilities: &owner.package.manifest().capabilities.imports,
            component,
            parent,
        })?;
        self.loaded.insert(head.id.clone(), Arc::clone(&m));
        Ok(m)
    }

    /// The bytes a copy publishes: [`check_copy`], then an SVG through the
    /// `svg` sanitizer profile (04 M8).
    fn copy_source(
        &self,
        c: &rcx::build::MediaCopy,
        entry_file: &SafePath,
        page: &str,
        chain: &[&LockedModule],
    ) -> Result<Vec<u8>, Box<Diagnostic>> {
        let (bytes, _) = check_copy(self.inputs, c, entry_file, page, chain)?;
        self.publishable(&c.source, bytes)
    }

    /// The bytes `site/` gets for the medium at `path`: an SVG passes the
    /// `svg` sanitizer profile (04 M6, T8.3), anything else as it is.
    fn publishable(&self, path: &str, bytes: &[u8]) -> Result<Vec<u8>, Box<Diagnostic>> {
        if media::mime(path) != Some("image/svg+xml") {
            return Ok(bytes.to_vec());
        }
        let text = std::str::from_utf8(bytes).map_err(|_| {
            Box::new(Diagnostic::error(
                E_MEDIA_COPY,
                format!("{path} isn't published: the SVG isn't UTF-8"),
            ))
        })?;
        let clean = self
            .call("sanitize-svg", None, |rc, s| {
                rc.site_module_editor().call_sanitize_svg(s, text)
            })
            .map_err(first)?;
        Ok(clean.into_bytes())
    }

    /// The default image's published path (decision D), worked out once:
    /// its publishable bytes under `shared/media/`, named with their hash.
    /// `None` when it isn't there, or is too large to read (then the
    /// carried file fails the build with `E-MEDIA-SIZE`).
    fn default_image(&mut self, source: &str, name: &str) -> Option<String> {
        if let Some(done) = &self.default_image {
            return done.clone();
        }
        let inputs = self.inputs;
        let published = match inputs.file(source).map(|b| self.publishable(source, b)) {
            None => None,
            Some(Err(d)) => {
                self.diags.push(*d);
                None
            }
            Some(Ok(bytes)) => {
                let path = hashed("shared/media", name, &bytes);
                self.shared
                    .entry(path.clone())
                    .or_insert_with(|| Arc::from(bytes));
                Some(path)
            }
        };
        self.default_image = Some(published.clone());
        published
    }

    /// Publishes the shared files some page uses: library files and the
    /// default image (whose source the commit then carries).
    fn write_shared(&mut self) {
        for path in &self.used_shared {
            let Some(bytes) = self.shared.get(path) else {
                continue; // a page's own media: its copy wrote it
            };
            if let Err(d) = self
                .tree
                .insert(&format!("{SITE_DIR}{path}"), Arc::clone(bytes))
            {
                self.diags.push(*d);
            }
            if let Some(source) = self.default_sources.get(path) {
                self.copied.insert(source.clone());
            }
        }
    }

    /// Scans every carried JPEG, PNG, WebP and HEIC for location, owner and
    /// camera metadata (D10, DEC-19), and warns once per file.
    fn scan_metadata(&mut self, carry: &[String]) -> BTreeMap<String, Vec<media_meta::Finding>> {
        let mut found = BTreeMap::new();
        for path in carry {
            let Some(bytes) = self.inputs.file(path) else {
                continue;
            };
            if media_meta::Format::sniff(bytes).is_none() {
                continue;
            }
            match media_meta::scan(bytes) {
                Ok(f) if f.is_empty() => {}
                Ok(f) => {
                    let kinds: BTreeSet<&str> = f.iter().map(|x| x.kind.as_str()).collect();
                    let kinds: Vec<&str> = kinds.into_iter().collect();
                    self.diags.push(Diagnostic::warning(
                        W_MEDIA_METADATA,
                        format!(
                            "{path} carries photo metadata ({}) that will be published",
                            kinds.join(", ")
                        ),
                    ));
                    found.insert(path.clone(), f);
                }
                Err(e) => self.diags.push(Diagnostic::warning(
                    W_MEDIA_METADATA,
                    format!("{path} can't be checked for photo metadata: {e}"),
                )),
            }
        }
        found
    }

    /// The size limits of 02 §2.6 and R7: every file in `site/`, every
    /// carried file not already published as a copy, and `site/` as a
    /// whole.
    fn check_sizes(&mut self, carry: &[String]) {
        let mut out = Vec::new();
        for (path, data) in self.tree.files() {
            if path.starts_with(SITE_DIR) {
                let image = media::mime(path).is_some_and(|m| m.starts_with("image/"));
                out.extend(media::size_diagnostics(path, len(data), image));
            }
        }
        for path in carry {
            if !self.copied.contains(path)
                && let Some(size) = self.inputs.size(path)
            {
                out.extend(media::size_diagnostics(path, size, false));
            }
        }
        let total = self.tree.bytes_under(SITE_DIR);
        if total >= SITE_LIMIT_BYTES {
            out.push(Diagnostic::error(
                E_SITE_SIZE,
                format!(
                    "site/ is {total} bytes; GitHub Pages publishes sites under 1 GB \
                     ({SITE_LIMIT_BYTES} bytes)"
                ),
            ));
        }
        self.diags.extend(out);
    }

    /// `.site/check-plan.json` (01 §8) and `.site/build.json` (02 §3.4),
    /// both without timestamps.
    fn write_reports(&mut self, carry: &[String]) {
        let plan = json!({
            "schema": 1,
            "pages": self.plans.values().collect::<Vec<_>>(),
        });
        let plan = pretty(&plan);
        let source_tree = crate::tree::tree_id(carry.iter().filter_map(|p| {
            let rel = p.strip_prefix("_source/")?;
            Some((rel, crate::tree::blob_id(self.inputs.file(p)?)))
        }));
        let pages: serde_json::Map<String, Value> = self
            .pages
            .iter()
            .map(|(path, r)| {
                (
                    path.clone(),
                    json!({ "entry": r.entry, "module": r.module, "resources": r.resources }),
                )
            })
            .collect();
        let build = json!({
            "schema": 1,
            "editor": EDITOR_VERSION,
            "render_core": EDITOR_VERSION,
            "host_api": format!("site:module@{WIT_VERSION}"),
            "katex": KATEX_VERSION,
            "source_tree": hex(&source_tree),
            "site_tree": hex(&self.tree.tree_id_under(SITE_DIR)),
            "modules_lock_sha256": self.inputs.file(LOCK_PATH).map(sha256_hex),
            "check_plan_sha256": sha256_hex(&plan),
            "pages": pages,
        });
        for (path, data) in [(CHECK_PLAN_JSON, plan), (BUILD_JSON, pretty(&build))] {
            if let Err(d) = self.tree.insert(path, data) {
                self.diags.push(*d);
            }
        }
    }
}

/// The host's own check of one copy (04 M8): a safe `dest` of a media
/// type, the same type as the source, and either a `_source/` file of the
/// entry's folder (L5: one plain file for a top-level entry) published in
/// the page's folder at the same relative path, or a `module:` asset of the
/// entry's chain published under `shared/m/<id>/<version>/`. Returns the
/// source's bytes and its MIME type.
fn check_copy<'i>(
    inputs: &'i Inputs,
    c: &rcx::build::MediaCopy,
    entry_file: &SafePath,
    page: &str,
    chain: &[&'i LockedModule],
) -> Result<(&'i [u8], &'static str), Box<Diagnostic>> {
    let no = |why: &str| copy_refused(c, why);
    let dest = SafePath::parse(&c.dest).map_err(|e| no(&e.to_string()))?;
    let Some(mime) = media::mime(dest.as_str()) else {
        return Err(no("only media files are copied"));
    };
    if media::mime(&c.source) != Some(mime) {
        return Err(no("the source and the destination are of different types"));
    }
    let bytes: &[u8] = if let Some(rest) = c.source.strip_prefix("module:") {
        let (who, path) = rest
            .split_once('/')
            .ok_or_else(|| no("not a module asset"))?;
        let (id, version) = who
            .split_once('@')
            .ok_or_else(|| no("not a module asset"))?;
        let m = chain
            .iter()
            .find(|m| m.id.as_str() == id && m.version.to_string() == version)
            .ok_or_else(|| no("the module isn't in the entry's chain"))?;
        SafePath::parse(path).map_err(|e| no(&e.to_string()))?;
        if c.dest != format!("shared/m/{id}/{version}/{path}") {
            return Err(no("a module asset goes under shared/m/<id>/<version>/"));
        }
        m.package
            .file(path)
            .ok_or_else(|| no("the package has no such file"))?
    } else {
        let source = SafePath::parse(&c.source).map_err(|e| no(&e.to_string()))?;
        let Some((dir, _)) = entry_file.as_str().rsplit_once('/') else {
            return Err(no("the entry isn't under _source/"));
        };
        let rel = source
            .as_str()
            .strip_prefix(dir)
            .and_then(|r| r.strip_prefix('/'))
            .ok_or_else(|| no("it isn't in the entry's folder"))?;
        if dir == SOURCE_DIR && (rel.contains('/') || rel.starts_with('_')) {
            return Err(no(
                "a top-level entry's media are plain files in _source/ (L5)",
            ));
        }
        if c.dest != format!("{page}{rel}") {
            return Err(no(
                "media go into the page's folder at the same relative path",
            ));
        }
        match inputs.file(source.as_str()) {
            Some(b) => b,
            // Too large to read (04 M9): GitHub refuses it.
            None => {
                return Err(inputs
                    .oversized
                    .get(source.as_str())
                    .and_then(|&n| media::size_diagnostics(source.as_str(), n, false))
                    .map_or_else(|| no("there is no such file"), Box::new));
            }
        }
    };
    Ok((bytes, mime))
}

/// The first of a failure's diagnostics; a host error if there is none.
fn first(ds: Vec<Diagnostic>) -> Box<Diagnostic> {
    Box::new(
        ds.into_iter().next().unwrap_or_else(|| {
            Diagnostic::error(E_BUILD_HOST, "a step failed without a diagnostic")
        }),
    )
}

fn copy_refused(c: &rcx::build::MediaCopy, why: &str) -> Box<Diagnostic> {
    Box::new(Diagnostic::error(
        E_MEDIA_COPY,
        format!("{} isn't copied to {}: {why}", c.source, c.dest),
    ))
}

/// The effective manifest of a chain, child first (01 §2.4).
fn effective(chain: &[&LockedModule]) -> Result<EffectiveManifest, Vec<Diagnostic>> {
    let manifests: Vec<&Manifest> = chain.iter().map(|m| m.package.manifest()).collect();
    fold(&manifests).map_err(|e| vec![Diagnostic::error(E_MODULE_CHAIN, e.to_string())])
}

/// `<folder>/<dirs>/<stem>.<first 12 hex of sha256>.<ext>`: a published
/// name that changes with the bytes, so pages can be cached forever
/// (phase 12 decision B, phase 13 decision D).
fn hashed(folder: &str, file: &str, bytes: &[u8]) -> String {
    let hash = &sha256_hex(bytes)[..12];
    let (dir, name) = match file.rsplit_once('/') {
        Some((d, n)) => (format!("{d}/"), n),
        None => (String::new(), file),
    };
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{folder}/{dir}{stem}.{hash}.{ext}"),
        _ => format!("{folder}/{dir}{name}.{hash}"),
    }
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn shared_file(key: String, path: String) -> rcx::build::SharedFile {
    rcx::build::SharedFile { key, path }
}

fn pretty(v: &Value) -> Vec<u8> {
    let mut s = serde_json::to_string_pretty(v).unwrap_or_default();
    s.push('\n');
    s.into_bytes()
}

fn len(data: &[u8]) -> u64 {
    u64::try_from(data.len()).unwrap_or(u64::MAX)
}

/// An inconsistency between render-core's answers and the host's inputs.
fn refuse(message: String) -> Vec<Diagnostic> {
    vec![Diagnostic::error(E_BUILD_HOST, message)]
}

fn host_error(e: &HostError) -> Diagnostic {
    Diagnostic::error(E_BUILD_HOST, e.to_string())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use model::ModulesLock;

    use super::*;

    fn inputs(files: &[&str]) -> Inputs {
        Inputs {
            files: files
                .iter()
                .map(|p| ((*p).to_owned(), Arc::from(&b"x"[..])))
                .collect(),
            oversized: BTreeMap::new(),
            lock: ModulesLock::empty(),
            modules: BTreeMap::new(),
            warnings: Vec::new(),
        }
    }

    fn copy(source: &str, dest: &str) -> rcx::build::MediaCopy {
        rcx::build::MediaCopy {
            source: source.into(),
            dest: dest.into(),
        }
    }

    /// 04 M8: the host re-checks render-core's copy plan.
    #[test]
    fn m8_host_rechecks_every_copy() {
        let i = inputs(&[
            "_source/blog/a.md",
            "_source/blog/img/fig.png",
            "_source/blog/page.html",
            "_source/top.png",
            "_source/_site/x.png",
            "_source/other/b.png",
        ]);
        let entry = SafePath::parse("_source/blog/a.md").unwrap();
        let ok =
            |s: &str, d: &str| check_copy(&i, &copy(s, d), &entry, "blog/a/", &[]).map(|r| r.1);
        assert_eq!(
            ok("_source/blog/img/fig.png", "blog/a/img/fig.png").unwrap(),
            "image/png"
        );
        let refused = [
            ("_source/blog/page.html", "blog/a/page.html"),
            ("_source/blog/img/fig.png", "blog/a/fig.png"),
            ("_source/blog/img/fig.png", "blog/a/img/fig.jpg"),
            ("_source/blog/img/fig.png", "blog/b/img/fig.png"),
            ("_source/blog/img/fig.png", "blog/a/../a/img/fig.png"),
            ("_source/other/b.png", "blog/a/b.png"),
            ("_source/blog/../other/b.png", "blog/a/b.png"),
            ("_source/blog/none.png", "blog/a/none.png"),
            (
                "module:t.page@0.1.0/assets/icon.svg",
                "shared/m/t.page/0.1.0/assets/icon.svg",
            ),
        ];
        for (s, d) in refused {
            let e = ok(s, d).unwrap_err();
            assert_eq!(e.code, E_MEDIA_COPY, "{s} -> {d}");
        }
        let top = SafePath::parse("_source/about.md").unwrap();
        let ok_top =
            |s: &str, d: &str| check_copy(&i, &copy(s, d), &top, "about/", &[]).map(|r| r.1);
        assert!(ok_top("_source/top.png", "about/top.png").is_ok());
        assert!(ok_top("_source/_site/x.png", "about/_site/x.png").is_err());
        assert!(ok_top("_source/other/b.png", "about/other/b.png").is_err());
    }

    /// 04 M12(a), T6.9: a file of the drafts' folder in the finished list
    /// stops the build, and the message doesn't name it.
    #[test]
    fn m12_carry_with_a_draft_file_is_refused() {
        let list = |f: &str| BTreeSet::from(["_source/a.md".to_owned(), f.to_owned()]);
        assert!(no_drafts(&list("_source/a.png")).is_ok());
        for f in ["_source/_drafts/x/fig.png", "_source/_Drafts/x/entry.md"] {
            let ds = no_drafts(&list(f)).unwrap_err();
            assert_eq!(ds[0].code, "E-DRAFT-CARRY");
            assert!(!ds[0].message.contains('/'), "{}", ds[0].message);
        }
    }

    /// Phase 12 B, phase 13 D: published names carry 12 hex digits of the
    /// bytes' sha256, folders kept.
    #[test]
    fn plan13d_hashed_names() {
        let h = &sha256_hex(b"x")[..12];
        assert_eq!(
            hashed("shared/lib/t.page", "lib/badge.js", b"x"),
            format!("shared/lib/t.page/lib/badge.{h}.js")
        );
        assert_eq!(
            hashed("shared/media", "cover.png", b"x"),
            format!("shared/media/cover.{h}.png")
        );
        assert_eq!(
            hashed("shared/media", "LICENSE", b"x"),
            format!("shared/media/LICENSE.{h}")
        );
        assert_eq!(
            hashed("shared/media", ".hidden", b"x"),
            format!("shared/media/.hidden.{h}")
        );
    }
}

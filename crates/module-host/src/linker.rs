//! Content modules in wasmtime (01 §4.2–§4.4; 04 M9, M14; DEC-9, DEC-16,
//! S04).
//!
//! - **Imports are capabilities.** A module's linker holds only the
//!   interfaces in its `capabilities.imports`, plus the type-only `types`;
//!   [`check_imports`] names anything else (`E-MODULE-IMPORTS`), and
//!   instantiation fails without it. render-core's own interfaces
//!   (`snapshot`, `editor`, `build`) are never linkable (04 T4.7).
//! - **Forwarding.** Every import calls the matching export of render-core,
//!   which lives in its own Store ([`RenderCoreHost`]). Each module call is
//!   one render-core frame, bracketed by `enter-call`/`exit-call`, so
//!   diagnostics and asset lookups are attributed to that module and
//!   instance (01 §3.5, DEC-20 D2).
//! - **`parent`** runs the parent's renderer in a fresh instance in its own
//!   Store; a root module gets an error stub (`E-MODULE-NO-PARENT`).
//! - **Call stack.** The only guard against re-entry: a chain deeper than
//!   [`MAX_CHAIN_DEPTH`] is an error returned to the caller, never a trap
//!   (01 §4.4 rule 4).
//! - **Limits.** One deadline per top-level call on every Store involved
//!   (module, parents, render-core), 256 MiB per linear memory, a cap on
//!   bytes returned to the guest, and a time limit per build. A trap fails
//!   the call with a diagnostic naming the module and the instance; the
//!   Store is dropped. Every top-level call gets fresh instances.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use model::aux_name::check_aux_name;
use model::manifest::Capability;
use model::{Diagnostic, EntryId, ModuleId, Origin};
use wasmtime::component::{Component, HasSelf, Linker};
use wasmtime::{Engine, Store};

use crate::codes::{
    E_AUX_NAME, E_BUDGET_BUILD, E_BUDGET_DEADLINE, E_BUDGET_RETURN, E_MODULE_CHAIN, E_MODULE_DEPTH,
    E_MODULE_IMPORTS, E_MODULE_NO_PARENT,
};
use crate::limiter::Limiter;
use crate::limits::{BUILD_TIME_LIMIT_MS, MAX_CHAIN_DEPTH, MAX_DEADLINE_MS, MAX_RETURN_BYTES};
use crate::rc::bindings::exports::site::module as rcx;
use crate::rc::{self, RenderCoreHost, TrapKind, Trapped, trap_summary};
use crate::{HostEngine, HostError};

/// Bindings for the `content-module` world (01 §4.1). Every import may
/// fail, so a render-core trap or a budget stops the calling module.
pub mod bindings {
    wasmtime::component::bindgen!({
        path: "../../wit",
        world: "content-module",
        imports: { default: trappable },
    });
}

use bindings::exports::site::module::renderer::Guest as Renderer;
use bindings::site::module as imp;
use bindings::{ContentModule, ContentModulePre};

/// The WIT package and version every import must name (01 §4.1).
pub const WIT_PACKAGE: &str = "site:module";
/// The host API version this host links.
pub const WIT_VERSION: &str = "0.1.0";

/// The interfaces no module may import: render-core's own (04 T4.7).
pub const RENDER_CORE_ONLY: [&str; 3] = ["snapshot", "editor", "build"];

fn capability_name(c: Capability) -> &'static str {
    match c {
        Capability::Content => "content",
        Capability::Site => "site",
        Capability::Assets => "assets",
        Capability::Transclusion => "transclusion",
        Capability::Diagnostics => "diagnostics",
        Capability::Parent => "parent",
    }
}

/// Checks that `component`'s imports are a subset of `capabilities` plus
/// the type-only `types` (01 §4.2; 04 T4.7). Every refused import is named
/// in one `E-MODULE-IMPORTS` diagnostic, sorted.
pub fn check_imports(
    engine: &Engine,
    component: &Component,
    capabilities: &[Capability],
) -> Result<(), Box<Diagnostic>> {
    let mut refused: Vec<String> = Vec::new();
    for (name, _) in component.component_type().imports(engine) {
        if let Some(why) = import_refusal(name, capabilities) {
            refused.push(format!("{name} ({why})"));
        }
    }
    if refused.is_empty() {
        return Ok(());
    }
    refused.sort();
    Err(Box::new(
        Diagnostic::error(
            E_MODULE_IMPORTS,
            format!(
                "the component imports what its manifest doesn't allow: {}",
                refused.join(", ")
            ),
        )
        .with_origin(Origin::Host),
    ))
}

/// Why one import name is refused, or `None` if it may be linked
/// (01 §4.2; 04 T4.7).
pub fn import_refusal(name: &str, capabilities: &[Capability]) -> Option<&'static str> {
    let iface = name
        .strip_prefix(WIT_PACKAGE)
        .and_then(|r| r.strip_prefix('/'))
        .and_then(|r| r.strip_suffix(WIT_VERSION))
        .and_then(|r| r.strip_suffix('@'));
    match iface {
        Some("types") => None,
        Some(i) if RENDER_CORE_ONLY.contains(&i) => Some("render-core's own interface"),
        Some(i) if capabilities.iter().any(|c| capability_name(*c) == i) => None,
        Some(_) => Some("not in capabilities.imports"),
        None => Some("not a site:module@0.1.0 interface"),
    }
}

/// A module ready to run: its linked, pre-instantiated renderer and its
/// parent (01 §2.4, §4.4).
pub struct LoadedModule {
    id: ModuleId,
    deadline_ms: u64,
    pre: ContentModulePre<ModState>,
    parent: Option<Arc<LoadedModule>>,
    depth: usize,
}

impl std::fmt::Debug for LoadedModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedModule")
            .field("id", &self.id)
            .field("deadline_ms", &self.deadline_ms)
            .field("parent", &self.parent.as_ref().map(|p| &p.id))
            .finish_non_exhaustive()
    }
}

impl LoadedModule {
    /// The module's id.
    pub fn id(&self) -> &ModuleId {
        &self.id
    }

    /// The modules from this one up to the root.
    pub fn chain_len(&self) -> usize {
        self.depth
    }
}

/// What a module needs to load: its component and the values its
/// effective manifest settles (01 §2.4).
#[derive(Debug, Clone)]
pub struct ModuleSpec<'a> {
    /// The module whose entries this renders.
    pub id: ModuleId,
    /// `limits.deadline-ms` from the effective manifest.
    pub deadline_ms: u32,
    /// `capabilities.imports` of the manifest that owns the renderer.
    pub capabilities: &'a [Capability],
    /// The renderer component (the nearest one in the chain).
    pub component: &'a Component,
    /// The loaded parent, if the module has one.
    pub parent: Option<Arc<LoadedModule>>,
}

/// The result of a top-level call: the value, unless the call failed, and
/// every diagnostic it produced, origins set (DEC-20 D2).
#[derive(Debug, Clone, PartialEq)]
pub struct CallOutcome<T> {
    /// The value; `None` when the module returned an error or trapped.
    pub value: Option<T>,
    /// Diagnostics from the module (`module:<id>`), render-core and the
    /// host, in the order they arose.
    pub diagnostics: Vec<Diagnostic>,
}

/// The time limit of one site build (04 M9, decision C).
#[derive(Debug, Clone, Copy)]
pub struct BuildBudget {
    start: Instant,
    limit_ms: u64,
}

impl BuildBudget {
    /// A build starting now, with the 300 s limit.
    pub fn start() -> Self {
        Self::with_limit_ms(BUILD_TIME_LIMIT_MS)
    }

    /// The same with another limit. Only tests use this.
    #[doc(hidden)]
    pub fn with_limit_ms(limit_ms: u64) -> Self {
        Self {
            start: Instant::now(),
            limit_ms,
        }
    }

    /// Milliseconds left, 0 once the limit has passed.
    pub fn remaining_ms(&self) -> u64 {
        self.limit_ms.saturating_sub(elapsed_ms(self.start))
    }
}

fn elapsed_ms(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Loads modules and runs their calls against one render-core.
pub struct ModuleHost {
    engine: Engine,
    rc: Arc<Mutex<RenderCoreHost>>,
}

impl std::fmt::Debug for ModuleHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModuleHost").finish_non_exhaustive()
    }
}

/// render-core's lock was poisoned by a panic in an earlier call.
fn poisoned() -> HostError {
    HostError::Internal("render-core's lock was poisoned by an earlier panic".into())
}

impl ModuleHost {
    /// A host whose modules forward to `rc`.
    pub fn new(engine: &HostEngine, rc: RenderCoreHost) -> Self {
        Self {
            engine: engine.engine().clone(),
            rc: Arc::new(Mutex::new(rc)),
        }
    }

    /// render-core, for the host's own calls (snapshot, deltas, build).
    pub fn render_core(&self) -> Result<MutexGuard<'_, RenderCoreHost>, HostError> {
        self.rc.lock().map_err(|_| poisoned())
    }

    /// Links and pre-instantiates a module (01 §4.2). Refused with
    /// `E-MODULE-IMPORTS` when its imports exceed its capabilities, and
    /// with `E-MODULE-DEPTH` when its chain is longer than 8.
    pub fn load(&self, spec: ModuleSpec<'_>) -> Result<Arc<LoadedModule>, Box<Diagnostic>> {
        let depth = spec.parent.as_ref().map_or(1, |p| p.depth + 1);
        if depth > MAX_CHAIN_DEPTH {
            return Err(Box::new(
                Diagnostic::error(
                    E_MODULE_DEPTH,
                    format!(
                        "{}'s chain has {depth} modules; at most {MAX_CHAIN_DEPTH} are allowed",
                        spec.id
                    ),
                )
                .with_origin(Origin::Host),
            ));
        }
        self.link(spec, depth, true)
    }

    /// [`ModuleHost::load`] without the chain-length check, so a test can
    /// reach the call-stack guard behind it. Only tests use this.
    #[doc(hidden)]
    pub fn load_without_chain_check(
        &self,
        spec: ModuleSpec<'_>,
    ) -> Result<Arc<LoadedModule>, Box<Diagnostic>> {
        let depth = spec.parent.as_ref().map_or(1, |p| p.depth + 1);
        self.link(spec, depth, true)
    }

    /// Links without [`check_imports`], to show that a component importing
    /// more than its capabilities still can't be instantiated: the linker
    /// itself holds nothing else (01 §4.2). Only tests use this.
    #[doc(hidden)]
    pub fn load_forced(&self, spec: ModuleSpec<'_>) -> Result<Arc<LoadedModule>, Box<Diagnostic>> {
        let depth = spec.parent.as_ref().map_or(1, |p| p.depth + 1);
        self.link(spec, depth, false)
    }

    fn link(
        &self,
        spec: ModuleSpec<'_>,
        depth: usize,
        check: bool,
    ) -> Result<Arc<LoadedModule>, Box<Diagnostic>> {
        if check {
            check_imports(&self.engine, spec.component, spec.capabilities)?;
        }
        let refuse = |e: wasmtime::Error| {
            Box::new(
                Diagnostic::error(
                    E_MODULE_IMPORTS,
                    format!("{} can't be linked: {}", spec.id, trap_summary(&e)),
                )
                .with_origin(Origin::Host),
            )
        };
        let linker = module_linker(&self.engine, spec.capabilities).map_err(refuse)?;
        let pre = linker
            .instantiate_pre(spec.component)
            .and_then(ContentModulePre::new)
            .map_err(refuse)?;
        Ok(Arc::new(LoadedModule {
            id: spec.id,
            deadline_ms: u64::from(spec.deadline_ms).min(MAX_DEADLINE_MS),
            pre,
            parent: spec.parent,
            depth,
        }))
    }

    /// `renderer.render` for one entry, as a top-level call (01 §4.3, §2.6).
    /// Aux file names are checked at this boundary (`E-AUX-NAME`).
    pub fn render(
        &self,
        module: &Arc<LoadedModule>,
        inst: &imp::types::Instance,
        build: &BuildBudget,
    ) -> Result<CallOutcome<imp::types::Output>, HostError> {
        let mut out =
            self.top_level(module, Some(&inst.id), build, |g, s| g.call_render(s, inst))?;
        let value = out.value.take().and_then(|r| match r {
            Ok(o) => Some(o),
            Err(ds) => {
                out.diagnostics
                    .extend(ds.into_iter().map(|d| module_diag(d, &module.id)));
                None
            }
        });
        let value = value.and_then(|o| {
            let bad: Vec<Diagnostic> = o
                .aux_files
                .iter()
                .filter_map(|(name, _)| {
                    check_aux_name(name).err().map(|e| {
                        Diagnostic::error(
                            E_AUX_NAME,
                            format!("{} returned an aux file {e}", module.id),
                        )
                        .with_origin(Origin::Host)
                    })
                })
                .collect();
            if bad.is_empty() {
                Some(o)
            } else {
                out.diagnostics.extend(bad);
                None
            }
        });
        Ok(CallOutcome {
            value,
            diagnostics: out.diagnostics,
        })
    }

    /// `renderer.validate` for one entry, as a top-level call.
    pub fn validate(
        &self,
        module: &Arc<LoadedModule>,
        inst: &imp::types::Instance,
        build: &BuildBudget,
    ) -> Result<CallOutcome<()>, HostError> {
        let mut out = self.top_level(module, Some(&inst.id), build, |g, s| {
            g.call_validate(s, inst)
        })?;
        let value = out.value.take().map(|ds| {
            out.diagnostics
                .extend(ds.into_iter().map(|d| module_diag(d, &module.id)));
        });
        Ok(CallOutcome {
            value,
            diagnostics: out.diagnostics,
        })
    }

    /// `renderer.describe`, as a top-level call.
    pub fn describe(
        &self,
        module: &Arc<LoadedModule>,
        build: &BuildBudget,
    ) -> Result<CallOutcome<String>, HostError> {
        self.top_level(module, None, build, |g, s| g.call_describe(s))
    }

    /// One top-level call: a fresh deadline on render-core and on every
    /// module Store the call creates (DEC-16), a fresh call stack and
    /// return budget, and the module's frame.
    fn top_level<T>(
        &self,
        module: &Arc<LoadedModule>,
        instance: Option<&str>,
        build: &BuildBudget,
        f: impl FnOnce(&Renderer, &mut Store<ModState>) -> wasmtime::Result<T>,
    ) -> Result<CallOutcome<T>, HostError> {
        let remaining = build.remaining_ms();
        if remaining == 0 {
            return Ok(CallOutcome {
                value: None,
                diagnostics: vec![build_over(&module.id, instance)],
            });
        }
        let by_build = remaining < module.deadline_ms;
        let deadline_ms = module.deadline_ms.min(remaining);
        let call = Arc::new(CallCtx {
            rc: Arc::clone(&self.rc),
            instance: instance.map(str::to_owned),
            stack: Mutex::new(Vec::new()),
            returned: AtomicU64::new(0),
            diagnostics: Mutex::new(Vec::new()),
            start: Instant::now(),
            deadline_ms,
        });
        self.render_core()?.start_top_level(deadline_ms);
        let r = run_frame(&call, module, f);
        let mut diagnostics =
            std::mem::take(&mut *call.diagnostics.lock().map_err(|_| poisoned())?);
        let value = match r {
            Ok(Ok(v)) => Some(v),
            Ok(Err(refused)) => {
                diagnostics.push(*refused);
                None
            }
            Err(failure) => {
                let mut d = failure.diagnostic;
                if by_build && failure.kind == Some(TrapKind::Deadline) {
                    *d = build_over(&module.id, instance);
                }
                diagnostics.push(*d);
                None
            }
        };
        Ok(CallOutcome { value, diagnostics })
    }
}

fn build_over(module: &ModuleId, instance: Option<&str>) -> Diagnostic {
    Diagnostic::error(
        E_BUDGET_BUILD,
        format!(
            "{} ({}) didn't run: the build passed its {} s time limit",
            module,
            instance.unwrap_or("no instance"),
            BUILD_TIME_LIMIT_MS / 1000
        ),
    )
    .with_origin(Origin::Host)
}

fn get(s: &mut ModState) -> &mut ModState {
    s
}

/// The linker for one module: `types` plus its capabilities only.
fn module_linker(engine: &Engine, caps: &[Capability]) -> wasmtime::Result<Linker<ModState>> {
    let mut linker = Linker::<ModState>::new(engine);
    // Type-only: nothing to call, but the component imports it to name
    // the shared types.
    linker.instance(&format!("{WIT_PACKAGE}/types@{WIT_VERSION}"))?;
    let mut caps = caps.to_vec();
    caps.sort();
    caps.dedup();
    for c in caps {
        match c {
            Capability::Content => imp::content::add_to_linker::<_, HasSelf<_>>(&mut linker, get)?,
            Capability::Site => imp::site::add_to_linker::<_, HasSelf<_>>(&mut linker, get)?,
            Capability::Assets => imp::assets::add_to_linker::<_, HasSelf<_>>(&mut linker, get)?,
            Capability::Transclusion => {
                imp::transclusion::add_to_linker::<_, HasSelf<_>>(&mut linker, get)?;
            }
            Capability::Diagnostics => {
                imp::diagnostics::add_to_linker::<_, HasSelf<_>>(&mut linker, get)?;
            }
            Capability::Parent => imp::parent::add_to_linker::<_, HasSelf<_>>(&mut linker, get)?,
        }
    }
    Ok(linker)
}

/// One top-level call's shared state.
struct CallCtx {
    rc: Arc<Mutex<RenderCoreHost>>,
    instance: Option<String>,
    /// The modules whose calls are running, outermost first (01 §4.4).
    stack: Mutex<Vec<ModuleId>>,
    /// Bytes returned to guests so far (decision C).
    returned: AtomicU64,
    /// Diagnostics collected from frames and the host.
    diagnostics: Mutex<Vec<Diagnostic>>,
    start: Instant,
    deadline_ms: u64,
}

impl CallCtx {
    fn remaining_ms(&self) -> u64 {
        self.deadline_ms.saturating_sub(elapsed_ms(self.start))
    }

    fn rc(&self) -> wasmtime::Result<MutexGuard<'_, RenderCoreHost>> {
        self.rc
            .lock()
            .map_err(|_| wasmtime::Error::new(HostStop::Poisoned))
    }

    fn push_diagnostics(&self, ds: impl IntoIterator<Item = Diagnostic>) {
        if let Ok(mut all) = self.diagnostics.lock() {
            all.extend(ds);
        }
    }
}

/// Why a host import stopped its caller. The top-level call turns this into
/// the diagnostic.
#[derive(Debug, thiserror::Error)]
enum HostStop {
    #[error("render-core stopped")]
    RenderCore(Trapped),
    #[error("more than {MAX_RETURN_BYTES} bytes were returned to the module in one call")]
    Return,
    #[error("a parent module stopped")]
    Parent(Failure),
    #[error("render-core's lock was poisoned")]
    Poisoned,
}

/// A frame that stopped: the diagnostic to report and, for a trap, its kind.
#[derive(Debug, Clone)]
struct Failure {
    kind: Option<TrapKind>,
    diagnostic: Box<Diagnostic>,
}

/// A module Store's data.
pub struct ModState {
    call: Arc<CallCtx>,
    module: Arc<LoadedModule>,
    limiter: Limiter,
}

impl std::fmt::Debug for ModState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModState")
            .field("module", &self.module.id)
            .finish_non_exhaustive()
    }
}

/// Runs one module frame: call-stack push (depth-checked), a fresh Store
/// and instance, `enter-call`, `f`, `exit-call`. `Ok(Err(_))` is a refusal
/// returned as data (over-depth); `Err(_)` means the frame stopped.
#[allow(
    clippy::type_complexity,
    reason = "the three outcomes of a frame; named in the doc comment"
)]
fn run_frame<T>(
    call: &Arc<CallCtx>,
    module: &Arc<LoadedModule>,
    f: impl FnOnce(&Renderer, &mut Store<ModState>) -> wasmtime::Result<T>,
) -> Result<Result<T, Box<Diagnostic>>, Failure> {
    let host_failure = |d: Diagnostic| Failure {
        kind: None,
        diagnostic: Box::new(d.with_origin(Origin::Host)),
    };
    {
        let mut stack = call
            .stack
            .lock()
            .map_err(|_| host_failure(Diagnostic::error(E_BUDGET_DEADLINE, "call stack lost")))?;
        if stack.contains(&module.id) {
            return Ok(Err(Box::new(
                Diagnostic::error(
                    E_MODULE_CHAIN,
                    format!(
                        "{} is already running in this call; a module never re-enters itself",
                        module.id
                    ),
                )
                .with_origin(Origin::Host),
            )));
        }
        if stack.len() >= MAX_CHAIN_DEPTH {
            return Ok(Err(Box::new(
                Diagnostic::error(
                    E_MODULE_DEPTH,
                    format!(
                        "calling {} would make the chain {} deep; at most {MAX_CHAIN_DEPTH} \
                         are allowed",
                        module.id,
                        stack.len() + 1
                    ),
                )
                .with_origin(Origin::Host),
            )));
        }
        stack.push(module.id.clone());
    }
    let r = frame_body(call, module, f);
    if let Ok(mut stack) = call.stack.lock() {
        stack.pop();
    }
    r.map(Ok)
}

fn frame_body<T>(
    call: &Arc<CallCtx>,
    module: &Arc<LoadedModule>,
    f: impl FnOnce(&Renderer, &mut Store<ModState>) -> wasmtime::Result<T>,
) -> Result<T, Failure> {
    let instance = call.instance.clone();
    let caller = rcx::snapshot::Caller {
        module_id: module.id.as_str().to_owned(),
        instance: instance.clone(),
    };
    let stopped = |kind: TrapKind, what: String| Failure {
        kind: Some(kind),
        diagnostic: Box::new(
            Diagnostic::error(
                kind.code(),
                format!(
                    "module {} stopped while rendering {}: {what}",
                    module.id,
                    instance.as_deref().unwrap_or("(no instance)")
                ),
            )
            .with_origin(Origin::Host),
        ),
    };
    let rc_stopped = |t: Trapped| stopped(t.kind, t.diagnostic.message);
    let rebuilds = {
        let mut rc = call
            .rc()
            .map_err(|e| stopped(TrapKind::Other, e.to_string()))?;
        rc.invoke(|b, s| b.site_module_snapshot().call_enter_call(s, &caller))
            .map_err(rc_stopped)?;
        rc.rebuilds()
    };

    let mut store = Store::new(
        module.pre.engine(),
        ModState {
            call: Arc::clone(call),
            module: Arc::clone(module),
            limiter: Limiter::new(),
        },
    );
    store.limiter(|s| &mut s.limiter);
    store.set_epoch_deadline(call.remaining_ms());

    let result = module
        .pre
        .instantiate(&mut store)
        .and_then(|m: ContentModule| f(m.site_module_renderer(), &mut store));
    // Read before the Store goes: the flag lives in its data (DEC-16).
    let memory_hit = store.data().limiter.hit();
    drop(store);

    // Close the frame unless render-core was rebuilt meanwhile (a rebuilt
    // render-core has no frames).
    if let Ok(mut rc) = call.rc()
        && rc.rebuilds() == rebuilds
    {
        match rc.invoke(|b, s| b.site_module_snapshot().call_exit_call(s)) {
            Ok(ds) => call.push_diagnostics(ds.into_iter().map(|d| {
                let origin = if d.code == "E-MODULE-DIAGNOSTIC" {
                    Origin::RenderCore
                } else {
                    Origin::Module(module.id.clone())
                };
                rc::from_wit(d, origin)
            })),
            Err(t) => return Err(rc_stopped(t)),
        }
    }

    result.map_err(|e| match e.downcast::<HostStop>() {
        Ok(HostStop::RenderCore(t)) => rc_stopped(t),
        Ok(HostStop::Parent(failure)) => failure,
        Ok(HostStop::Return) => Failure {
            kind: None,
            diagnostic: Box::new(
                Diagnostic::error(
                    E_BUDGET_RETURN,
                    format!(
                        "module {} received more than {} MiB from the host in one call",
                        module.id,
                        MAX_RETURN_BYTES >> 20
                    ),
                )
                .with_origin(Origin::Host),
            ),
        },
        Ok(HostStop::Poisoned) => stopped(TrapKind::Other, "render-core is unavailable".into()),
        Err(e) => {
            let kind = TrapKind::classify(&e, memory_hit);
            stopped(kind, trap_summary(&e))
        }
    })
}

/// A module's WIT diagnostic as a host diagnostic, origin `module:<id>`.
fn module_diag(d: imp::types::Diagnostic, id: &ModuleId) -> Diagnostic {
    rc::from_wit(diag_to_rc(d), Origin::Module(id.clone()))
}

// --- Forwarding (S04) ---------------------------------------------------

impl ModState {
    /// Calls render-core on behalf of this module and charges the bytes
    /// returned against the call's budget.
    fn forward<R, T: Returned>(
        &mut self,
        f: impl FnOnce(&rc::bindings::RenderCore, &mut Store<rc::RcState>) -> wasmtime::Result<R>,
        convert: impl FnOnce(R) -> T,
    ) -> wasmtime::Result<T> {
        let r = self
            .call
            .rc()?
            .invoke(f)
            .map_err(|t| wasmtime::Error::new(HostStop::RenderCore(t)))?;
        let v = convert(r);
        self.charge(v.returned())?;
        Ok(v)
    }

    fn charge(&self, bytes: u64) -> wasmtime::Result<()> {
        let before = self.call.returned.fetch_add(bytes, Ordering::Relaxed);
        if before.saturating_add(bytes) > MAX_RETURN_BYTES {
            return Err(wasmtime::Error::new(HostStop::Return));
        }
        Ok(())
    }

    /// A refusal returned to the guest as data and recorded by the host,
    /// so a guest that drops it still fails the call (01 §4.4 rule 4).
    fn refusal(&self, code: &str, message: String) -> imp::types::Diagnostic {
        let host = Diagnostic::error(code, message).with_origin(Origin::Host);
        let d = imp::types::Diagnostic {
            severity: imp::types::Severity::Error,
            code: host.code.clone(),
            message: host.message.clone(),
            entry: self.call.instance.clone(),
            part: None,
            field: None,
            range: None,
        };
        let host = match self.call.instance.as_deref().map(EntryId::parse) {
            Some(Ok(e)) => host.with_entry(e),
            _ => host,
        };
        self.call.push_diagnostics([host]);
        d
    }

    /// Runs the parent's renderer in its own fresh Store (DEC-9), or
    /// refuses: no parent, or a chain too deep.
    fn parent_call<T: Returned>(
        &mut self,
        f: impl FnOnce(&Renderer, &mut Store<ModState>) -> wasmtime::Result<T>,
        refused: impl FnOnce(imp::types::Diagnostic) -> T,
    ) -> wasmtime::Result<T> {
        let Some(parent) = self.module.parent.clone() else {
            let d = self.refusal(
                E_MODULE_NO_PARENT,
                format!("{} called parent.* but has no parent", self.module.id),
            );
            return Ok(refused(d));
        };
        match run_frame(&self.call, &parent, f) {
            Ok(Ok(v)) => {
                self.charge(v.returned())?;
                Ok(v)
            }
            Ok(Err(d)) => {
                let d = self.refusal(&d.code, d.message);
                Ok(refused(d))
            }
            Err(failure) => Err(wasmtime::Error::new(HostStop::Parent(failure))),
        }
    }
}

impl imp::types::Host for ModState {}

impl imp::content::Host for ModState {
    fn markdown(
        &mut self,
        src: String,
        p: imp::content::Profile,
        refs: Option<String>,
    ) -> wasmtime::Result<Result<String, Vec<imp::types::Diagnostic>>> {
        self.forward(
            |b, s| {
                b.site_module_content()
                    .call_markdown(s, &src, profile_to_rc(p), refs.as_ref())
            },
            |r| r.map_err(diags_from_rc),
        )
    }

    fn annotated(
        &mut self,
        parts: Vec<(String, String)>,
        refs: Option<String>,
    ) -> wasmtime::Result<Result<imp::content::AnnotatedEntry, Vec<imp::types::Diagnostic>>> {
        self.forward(
            |b, s| {
                b.site_module_content()
                    .call_annotated(s, &parts, refs.as_ref())
            },
            |r| r.map(annotated_from_rc).map_err(diags_from_rc),
        )
    }

    fn bibliography(
        &mut self,
        refs: String,
    ) -> wasmtime::Result<Result<String, Vec<imp::types::Diagnostic>>> {
        self.forward(
            |b, s| b.site_module_content().call_bibliography(s, &refs),
            |r| r.map_err(diags_from_rc),
        )
    }

    fn plain_text(&mut self, src: String, p: imp::content::Profile) -> wasmtime::Result<String> {
        self.forward(
            |b, s| {
                b.site_module_content()
                    .call_plain_text(s, &src, profile_to_rc(p))
            },
            |r| r,
        )
    }
}

impl imp::site::Host for ModState {
    fn get(&mut self, id: String) -> wasmtime::Result<Option<imp::site::EntrySummary>> {
        self.forward(
            |b, s| b.site_module_site().call_get(s, &id),
            |r| r.map(summary_from_rc),
        )
    }

    fn find(&mut self, q: imp::types::Query) -> wasmtime::Result<Vec<imp::site::EntrySummary>> {
        let q = query_to_rc(q);
        self.forward(
            |b, s| b.site_module_site().call_find(s, &q),
            |r| r.into_iter().map(summary_from_rc).collect(),
        )
    }

    fn header(&mut self, id: String) -> wasmtime::Result<Option<String>> {
        self.forward(|b, s| b.site_module_site().call_header(s, &id), |r| r)
    }

    fn config(&mut self) -> wasmtime::Result<String> {
        self.forward(|b, s| b.site_module_site().call_config(s), |r| r)
    }
}

#[allow(
    clippy::result_large_err,
    reason = "the WIT signature returns one diagnostic by value"
)]
impl imp::assets::Host for ModState {
    fn resolve(
        &mut self,
        reference: String,
    ) -> wasmtime::Result<Result<imp::assets::Asset, imp::types::Diagnostic>> {
        self.forward(
            |b, s| b.site_module_assets().call_resolve(s, &reference),
            |r| r.map(asset_from_rc).map_err(diag_from_rc),
        )
    }
}

#[allow(
    clippy::result_large_err,
    reason = "the WIT signature returns one diagnostic by value"
)]
impl imp::transclusion::Host for ModState {
    fn embed(
        &mut self,
        source: String,
        anchor: String,
    ) -> wasmtime::Result<Result<String, imp::types::Diagnostic>> {
        self.forward(
            |b, s| b.site_module_transclusion().call_embed(s, &source, &anchor),
            |r| r.map_err(diag_from_rc),
        )
    }
}

impl imp::diagnostics::Host for ModState {
    fn report(&mut self, d: imp::types::Diagnostic) -> wasmtime::Result<()> {
        let d = diag_to_rc(d);
        self.forward(|b, s| b.site_module_diagnostics().call_report(s, &d), |r| r)
    }
}

impl imp::parent::Host for ModState {
    fn describe(&mut self) -> wasmtime::Result<String> {
        self.parent_call(|g, s| g.call_describe(s), |_| "null".to_owned())
    }

    fn validate(
        &mut self,
        inst: imp::types::Instance,
    ) -> wasmtime::Result<Vec<imp::types::Diagnostic>> {
        self.parent_call(|g, s| g.call_validate(s, &inst), |d| vec![d])
    }

    fn render(
        &mut self,
        inst: imp::types::Instance,
    ) -> wasmtime::Result<Result<imp::types::Output, Vec<imp::types::Diagnostic>>> {
        self.parent_call(|g, s| g.call_render(s, &inst), |d| Err(vec![d]))
    }
}

// --- Conversions between the module's and render-core's bindings ---------

fn severity_to_rc(s: imp::types::Severity) -> rcx::types::Severity {
    match s {
        imp::types::Severity::Error => rcx::types::Severity::Error,
        imp::types::Severity::Warning => rcx::types::Severity::Warning,
        imp::types::Severity::Info => rcx::types::Severity::Info,
    }
}

fn severity_from_rc(s: rcx::types::Severity) -> imp::types::Severity {
    match s {
        rcx::types::Severity::Error => imp::types::Severity::Error,
        rcx::types::Severity::Warning => imp::types::Severity::Warning,
        rcx::types::Severity::Info => imp::types::Severity::Info,
    }
}

fn diag_to_rc(d: imp::types::Diagnostic) -> rcx::types::Diagnostic {
    rcx::types::Diagnostic {
        severity: severity_to_rc(d.severity),
        code: d.code,
        message: d.message,
        entry: d.entry,
        part: d.part,
        field: d.field,
        range: d.range,
    }
}

fn diag_from_rc(d: rcx::types::Diagnostic) -> imp::types::Diagnostic {
    imp::types::Diagnostic {
        severity: severity_from_rc(d.severity),
        code: d.code,
        message: d.message,
        entry: d.entry,
        part: d.part,
        field: d.field,
        range: d.range,
    }
}

fn diags_from_rc(ds: Vec<rcx::types::Diagnostic>) -> Vec<imp::types::Diagnostic> {
    ds.into_iter().map(diag_from_rc).collect()
}

fn profile_to_rc(p: imp::content::Profile) -> rcx::content::Profile {
    match p {
        imp::content::Profile::Inline => rcx::content::Profile::Inline,
        imp::content::Profile::Block => rcx::content::Profile::Block,
        imp::content::Profile::Note => rcx::content::Profile::Note,
        imp::content::Profile::Fragment => rcx::content::Profile::Fragment,
    }
}

fn query_to_rc(q: imp::types::Query) -> rcx::types::Query {
    rcx::types::Query {
        modules: q.modules,
        path_prefix: q.path_prefix,
        tags_all: q.tags_all,
        series: q.series,
        where_eq: q.where_eq,
        order_by: q.order_by,
        limit: q.limit,
    }
}

fn summary_from_rc(e: rcx::site::EntrySummary) -> imp::site::EntrySummary {
    imp::site::EntrySummary {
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

fn asset_from_rc(a: rcx::assets::Asset) -> imp::assets::Asset {
    imp::assets::Asset {
        url: a.url,
        mime: a.mime,
        bytes: a.bytes,
        width: a.width,
        height: a.height,
    }
}

fn annotated_from_rc(a: rcx::content::AnnotatedEntry) -> imp::content::AnnotatedEntry {
    imp::content::AnnotatedEntry {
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

// --- Bytes returned to the guest (decision C) -----------------------------

/// The bytes a value carries into the guest: string and byte payloads,
/// which is what can grow without bound.
trait Returned {
    fn returned(&self) -> u64;
}

fn len(s: &str) -> u64 {
    s.len() as u64
}

impl Returned for () {
    fn returned(&self) -> u64 {
        0
    }
}

impl Returned for String {
    fn returned(&self) -> u64 {
        len(self)
    }
}

impl<T: Returned> Returned for Option<T> {
    fn returned(&self) -> u64 {
        self.as_ref().map_or(0, Returned::returned)
    }
}

impl<T: Returned> Returned for Vec<T> {
    fn returned(&self) -> u64 {
        self.iter().map(Returned::returned).sum()
    }
}

impl<T: Returned, E: Returned> Returned for Result<T, E> {
    fn returned(&self) -> u64 {
        match self {
            Ok(v) => v.returned(),
            Err(e) => e.returned(),
        }
    }
}

impl Returned for imp::types::Diagnostic {
    fn returned(&self) -> u64 {
        len(&self.code)
            + len(&self.message)
            + self.entry.returned()
            + self.part.returned()
            + self.field.returned()
    }
}

impl Returned for imp::site::EntrySummary {
    fn returned(&self) -> u64 {
        len(&self.id)
            + len(&self.path)
            + len(&self.url)
            + len(&self.module)
            + len(&self.title)
            + self.subtitle.returned()
            + self.date.returned()
            + self.tags.returned()
            + self.series.returned()
    }
}

impl Returned for imp::assets::Asset {
    fn returned(&self) -> u64 {
        len(&self.url) + len(&self.mime)
    }
}

impl Returned for imp::content::AnnotatedEntry {
    fn returned(&self) -> u64 {
        len(&self.header)
            + len(&self.body)
            + len(&self.notes)
            + self.citations.returned()
            + self.bibliography.returned()
            + len(&self.numbers)
            + len(&self.plain_title)
            + len(&self.plain_summary)
    }
}

impl Returned for imp::types::Output {
    fn returned(&self) -> u64 {
        let page = self.page.as_ref().map_or(0, |p| {
            len(&p.main)
                + len(&p.head.title)
                + p.head.description.returned()
                + p.head.image.returned()
                + p.head.image_alt.returned()
                + p.libraries.returned()
        });
        page + self
            .aux_files
            .iter()
            .map(|(n, b)| len(n) + b.len() as u64)
            .sum::<u64>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 01 §4.2, 04 T4.7: `types` always; capabilities only as declared;
    /// render-core's own interfaces, WASI and other versions never.
    #[test]
    fn t4_7_import_refusals() {
        let caps = [Capability::Site, Capability::Diagnostics];
        for ok in [
            "site:module/types@0.1.0",
            "site:module/site@0.1.0",
            "site:module/diagnostics@0.1.0",
        ] {
            assert_eq!(import_refusal(ok, &caps), None, "{ok}");
        }
        for (bad, why) in [
            ("site:module/content@0.1.0", "not in capabilities.imports"),
            ("site:module/parent@0.1.0", "not in capabilities.imports"),
            ("site:module/snapshot@0.1.0", "render-core's own interface"),
            ("site:module/editor@0.1.0", "render-core's own interface"),
            ("site:module/build@0.1.0", "render-core's own interface"),
            (
                "site:module/site@0.2.0",
                "not a site:module@0.1.0 interface",
            ),
            ("site:module/site", "not a site:module@0.1.0 interface"),
            ("wasi:io/streams@0.2.0", "not a site:module@0.1.0 interface"),
            ("site:other/site@0.1.0", "not a site:module@0.1.0 interface"),
        ] {
            assert_eq!(import_refusal(bad, &caps), Some(why), "{bad}");
        }
        // render-core's interfaces stay refused whatever is declared.
        let all = [
            Capability::Content,
            Capability::Site,
            Capability::Assets,
            Capability::Transclusion,
            Capability::Diagnostics,
            Capability::Parent,
        ];
        for rc_only in RENDER_CORE_ONLY {
            let name = format!("site:module/{rc_only}@0.1.0");
            assert!(import_refusal(&name, &all).is_some(), "{name}");
        }
    }

    /// Decision C: the build budget counts down and stops at zero.
    #[test]
    fn m9_build_budget_counts_down() {
        assert_eq!(BuildBudget::with_limit_ms(0).remaining_ms(), 0);
        let b = BuildBudget::start();
        assert!(b.remaining_ms() <= BUILD_TIME_LIMIT_MS && b.remaining_ms() > 0);
    }
}

//! Content modules in wasmtime (01 §4.2–§4.4; 04 M9, M14; DEC-9, DEC-16,
//! S04).
//!
//! - **Imports are capabilities.** A module's linker holds only the
//!   interfaces in its `capabilities.imports`, plus the type-only `types`;
//!   [`check_imports`] (shared with install) names anything else
//!   (`E-MODULE-IMPORTS`), and instantiation fails without it. render-core's own interfaces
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
//! - **Call pool.** Every top-level call runs on the host's [`CallPool`],
//!   whose workers alone have a native stack sized for a full chain plus
//!   render-core; the public entry points submit and wait (04 M9, DEC-22
//!   "Process model").

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::Instant;

use model::aux_name::check_aux_name;
use model::manifest::{Capability, Manifest};
use model::{Diagnostic, EntryId, ModuleId, Origin};
use wasmtime::component::{Component, HasSelf, Linker};
use wasmtime::{Engine, Store};

use crate::codes::{
    E_AUX_NAME, E_BUDGET, E_BUDGET_BUILD, E_BUDGET_DEADLINE, E_BUDGET_RETURN, E_HOST_BUSY,
    E_MODULE_CHAIN, E_MODULE_DEPTH, E_MODULE_DIAGNOSTIC, E_MODULE_IMPORTS, E_MODULE_NO_PARENT,
    E_MODULE_TRAP,
};
use crate::install::{WIT_PACKAGE, check_imports};
use crate::limiter::Limiter;
use crate::limits::{
    BUILD_TIME_LIMIT_MS, MAX_AUX_FILE_BYTES, MAX_AUX_FILES, MAX_CHAIN_DEPTH, MAX_DEADLINE_MS,
    MAX_MODULE_DIAGNOSTICS, MAX_OUTPUT_BYTES, MAX_OUTPUT_MAIN_BYTES, MAX_RETURN_BYTES,
};
use crate::pool::{self, CallPool};
use crate::rc::bindings::RenderCore;
use crate::rc::bindings::exports::site::module as rcx;
use crate::rc::{self, RcState, RenderCoreHost, TrapKind, Trapped, trap_summary};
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

/// The host API version this host links (imports of any 0.1.x link).
pub const WIT_VERSION: &str = "0.1.0";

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
    /// The loaded parent of the module that owns the renderer. For a
    /// module without a renderer of its own, that is the owner's parent,
    /// not the module's own: otherwise the owner's code would run twice.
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

impl<T> CallOutcome<T> {
    /// Whether the call failed: no value, or any error diagnostic, even
    /// beside a value (a guest that dropped a refusal). Callers decide
    /// with this, never with `value` alone (01 §4.3 "Crash").
    pub fn failed(&self) -> bool {
        self.value.is_none()
            || self
                .diagnostics
                .iter()
                .any(|d| d.severity == model::Severity::Error)
    }
}

/// The time limit of one site build (04 M9, decision C).
#[derive(Debug, Clone, Copy)]
pub struct BuildBudget {
    start: Instant,
    limit_ms: u64,
    /// The deadline of one `build.*` call ([`ModuleHost::build_call`]).
    call_limit_ms: u64,
}

impl BuildBudget {
    /// A build starting now, with the 300 s limit.
    pub fn start() -> Self {
        Self {
            start: Instant::now(),
            limit_ms: BUILD_TIME_LIMIT_MS,
            call_limit_ms: MAX_DEADLINE_MS,
        }
    }

    /// The same with another limit. Only tests use this.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn with_limit_ms(limit_ms: u64) -> Self {
        Self {
            start: Instant::now(),
            limit_ms,
            call_limit_ms: MAX_DEADLINE_MS,
        }
    }

    /// The same with another deadline per `build.*` call, so a test can
    /// reach `E-BUDGET-DEADLINE` without waiting 10 s. Only tests use this.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    #[must_use]
    pub fn with_call_limit_ms(mut self, call_limit_ms: u64) -> Self {
        self.call_limit_ms = call_limit_ms;
        self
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
///
/// Every top-level call (`render`, `validate`, `describe` and
/// `describe_package`) runs on the [`CallPool`] the host was given: a
/// call nests one wasm stack per chain module plus render-core's on one
/// thread, and only pool workers are sized for a full chain
/// (`WORKER_STACK_BYTES`). Elsewhere, a deep chain of stack-heavy modules
/// could overflow the native stack and abort the editor instead of
/// trapping (04 M9, DEC-22 "Process model"). The caller's thread waits;
/// a call made on a pool worker runs there. A full queue refuses the call
/// with [`HostError::PoolBusy`], and so does a busy host when the call is
/// made on a pool worker, which never waits for another call.
pub struct ModuleHost {
    /// Keeps the epoch ticker running for as long as this host lives.
    host: HostEngine,
    rc: Arc<Mutex<RenderCoreHost>>,
    /// One top-level call or direct render-core use at a time: they share
    /// render-core's Store, deadline and frame stack (01 §3.5, DEC-20 D2).
    /// A top-level call holds it on the caller's thread while a worker
    /// runs the call, so a call waiting for it holds no worker.
    gate: Mutex<()>,
    /// A top-level call panicked on a worker while its caller held the
    /// gate: the host fails closed, as a panic under the gate would poison
    /// it (01 §4.3 "Crash").
    panicked: AtomicBool,
    /// Runs every top-level call (DEC-22); usually shared by every host
    /// of the editor, so its bounds hold for all of them.
    pool: Arc<CallPool>,
    return_limit: u64,
}

/// render-core, held for the host's own calls: no module call runs until
/// it is dropped. Derefs to [`RenderCoreHost`].
#[derive(Debug)]
pub struct RcAccess<'a> {
    _gate: MutexGuard<'a, ()>,
    rc: MutexGuard<'a, RenderCoreHost>,
}

impl std::ops::Deref for RcAccess<'_> {
    type Target = RenderCoreHost;
    fn deref(&self) -> &RenderCoreHost {
        &self.rc
    }
}

impl std::ops::DerefMut for RcAccess<'_> {
    fn deref_mut(&mut self) -> &mut RenderCoreHost {
        &mut self.rc
    }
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
    /// A host whose modules forward to `rc` and whose top-level calls run
    /// on `pool` (04 M9, DEC-22). Give every host of the editor the same
    /// pool, so at most [`crate::pool::MAX_WORKERS`] calls run at once.
    pub fn new(engine: &HostEngine, rc: RenderCoreHost, pool: Arc<CallPool>) -> Self {
        Self {
            host: engine.clone(),
            rc: Arc::new(Mutex::new(rc)),
            gate: Mutex::new(()),
            panicked: AtomicBool::new(false),
            pool,
            return_limit: MAX_RETURN_BYTES,
        }
    }

    /// The gate, unless an earlier call panicked under it (fail closed).
    /// A pool worker never waits for it: the gate's holder may be waiting
    /// for that worker, so a worker that waited could deadlock the pool.
    /// A busy gate refuses a worker's call at once with
    /// [`HostError::PoolBusy`] (04 M9, DEC-22; phase 08 security review).
    fn gate(&self) -> Result<MutexGuard<'_, ()>, HostError> {
        let gate = if pool::on_worker() {
            match self.gate.try_lock() {
                Ok(gate) => gate,
                Err(TryLockError::WouldBlock) => return Err(HostError::PoolBusy),
                Err(TryLockError::Poisoned(_)) => return Err(poisoned()),
            }
        } else {
            self.gate.lock().map_err(|_| poisoned())?
        };
        if self.panicked.load(Ordering::Acquire) {
            return Err(poisoned());
        }
        Ok(gate)
    }

    /// Runs `job` on a pool worker and waits for it; on a worker already,
    /// runs it here (04 M9, DEC-22). A full queue is
    /// [`HostError::PoolBusy`], at once.
    fn on_pool<T: Send + 'static>(
        &self,
        job: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, HostError> {
        if pool::on_worker() {
            return Ok(job());
        }
        let r = self.pool.submit(job)?.join();
        if matches!(r, Err(HostError::CallPanicked)) {
            self.panicked.store(true, Ordering::Release);
        }
        r
    }

    /// The same with another cap on bytes returned per call. Only tests
    /// use this.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    #[must_use]
    pub fn with_return_limit(mut self, bytes: u64) -> Self {
        self.return_limit = bytes;
        self
    }

    /// render-core, for the host's own calls (snapshot, deltas, build).
    /// Waits for a running module call to finish, and holds off the next.
    /// On a pool worker it doesn't wait: a busy host is
    /// [`HostError::PoolBusy`].
    /// Drop it before calling `render`, `validate`, `describe` or
    /// `describe_package` on the same thread: they wait for it, so holding
    /// it deadlocks.
    pub fn render_core(&self) -> Result<RcAccess<'_>, HostError> {
        let gate = self.gate()?;
        let rc = self.rc.lock().map_err(|_| poisoned())?;
        Ok(RcAccess { _gate: gate, rc })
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
    #[cfg(any(test, feature = "test-support"))]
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
    #[cfg(any(test, feature = "test-support"))]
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
        // Every Store of a call runs on this host's engine, whose epoch
        // ticker the host keeps alive; a component or parent from another
        // engine would run without deadlines (04 M9).
        let engine = self.host.engine();
        let foreign = !Engine::same(spec.component.engine(), engine)
            || spec
                .parent
                .as_ref()
                .is_some_and(|p| !Engine::same(p.pre.engine(), engine));
        if foreign {
            return Err(Box::new(
                Diagnostic::error(
                    E_MODULE_IMPORTS,
                    format!(
                        "{} can't be linked: it was compiled for another engine",
                        spec.id
                    ),
                )
                .with_origin(Origin::Host),
            ));
        }
        if check {
            let refused = check_imports(self.host.engine(), spec.component, spec.capabilities);
            if let Some(first) = refused.into_iter().reduce(|mut a, b| {
                a.message = format!("{}; {}", a.message, b.message);
                a
            }) {
                return Err(Box::new(first.with_origin(Origin::Host)));
            }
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
        let linker = module_linker(self.host.engine(), spec.capabilities).map_err(refuse)?;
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
    /// Aux file names are checked at this boundary (`E-AUX-NAME`), and so
    /// are the output caps (`E-BUDGET`, [`output_over_caps`]): render-core
    /// never sees an output a check refuses.
    pub fn render(
        &self,
        module: &Arc<LoadedModule>,
        inst: &imp::types::Instance,
        build: &BuildBudget,
    ) -> Result<CallOutcome<imp::types::Output>, HostError> {
        let owned = inst.clone();
        let mut out = self.top_level(module, Some(&inst.id), build, move |g, s| {
            g.call_render(s, &owned)
        })?;
        let value = out.value.take().and_then(|r| match r {
            Ok(o) => Some(o),
            Err(ds) => {
                merge_module_diags(&mut out.diagnostics, ds, &module.id);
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
        let value = value.and_then(|o| {
            let over = output_over_caps(&o, &module.id, &inst.id);
            if over.is_empty() {
                Some(o)
            } else {
                out.diagnostics.extend(over);
                None
            }
        });
        Ok(CallOutcome {
            value,
            diagnostics: out.diagnostics,
        })
    }

    /// A `build.*` call into render-core during a site build (01 §4.3,
    /// 04 M9; plan-13 F): the largest per-call deadline, 10 s, or what is
    /// left of the build's budget when that is less. `call` names the WIT
    /// function and `entry` the entry, for the diagnostic when time runs
    /// out: `E-BUDGET-DEADLINE` past the 10 s, `E-BUDGET-BUILD` past the
    /// build's limit. `Ok(Err(..))` is a call that didn't finish; a trap
    /// rebuilds render-core, as every trap does.
    pub fn build_call<T>(
        &self,
        build: &BuildBudget,
        call: &str,
        entry: Option<&str>,
        f: impl FnOnce(&RenderCore, &mut Store<RcState>) -> wasmtime::Result<T>,
    ) -> Result<Result<T, Box<Diagnostic>>, HostError> {
        let whom = entry.map_or_else(String::new, |e| format!(" for {e}"));
        let over_build = || {
            Box::new(
                Diagnostic::error(
                    E_BUDGET_BUILD,
                    format!(
                        "render-core's {call}{whom} didn't finish: the build passed its {} s \
                         time limit",
                        BUILD_TIME_LIMIT_MS / 1000
                    ),
                )
                .with_origin(Origin::Host),
            )
        };
        let remaining = build.remaining_ms();
        if remaining == 0 {
            return Ok(Err(over_build()));
        }
        let cap = build.call_limit_ms;
        let deadline = remaining.min(cap);
        let mut rc = self.render_core()?;
        Ok(match rc.call_within(deadline, f) {
            Ok(v) => Ok(v),
            Err(t) if t.kind == TrapKind::Deadline && deadline < cap => Err(over_build()),
            Err(t) if t.kind == TrapKind::Deadline => Err(Box::new(
                Diagnostic::error(
                    E_BUDGET_DEADLINE,
                    format!(
                        "render-core's {call}{whom} passed its {} s limit",
                        cap / 1000
                    ),
                )
                .with_origin(Origin::Host),
            )),
            Err(t) => Err(t.diagnostic),
        })
    }

    /// `renderer.validate` for one entry, as a top-level call.
    pub fn validate(
        &self,
        module: &Arc<LoadedModule>,
        inst: &imp::types::Instance,
        build: &BuildBudget,
    ) -> Result<CallOutcome<()>, HostError> {
        let owned = inst.clone();
        let mut out = self.top_level(module, Some(&inst.id), build, move |g, s| {
            g.call_validate(s, &owned)
        })?;
        let value = out.value.take().map(|ds| {
            merge_module_diags(&mut out.diagnostics, ds, &module.id);
        });
        Ok(CallOutcome {
            value,
            diagnostics: out.diagnostics,
        })
    }

    /// `describe()` for install (01 §2.1): the package's own component
    /// linked with its manifest's capabilities and deadline, without a
    /// parent, so `parent.*` gets the `E-MODULE-NO-PARENT` stub. A module
    /// describes its own fields; the host folds the chain (01 §2.4). Any
    /// error diagnostic fails it. Fits [`crate::install::Describe`].
    pub fn describe_package(
        &self,
        component: &Component,
        manifest: &Manifest,
    ) -> Result<String, Vec<Diagnostic>> {
        let m = self
            .load(ModuleSpec {
                id: manifest.module.id.clone(),
                deadline_ms: manifest.limits.deadline_ms(),
                capabilities: &manifest.capabilities.imports,
                component,
                parent: None,
            })
            .map_err(|d| vec![*d])?;
        let out = self.describe(&m, &BuildBudget::start()).map_err(|e| {
            // A busy pool ran nothing: it isn't a trap (PR #20 proposal 19).
            let code = match e {
                HostError::PoolBusy => E_HOST_BUSY,
                _ => E_MODULE_TRAP,
            };
            vec![Diagnostic::error(code, e.to_string()).with_origin(Origin::Host)]
        })?;
        if out.failed() {
            return Err(out.diagnostics);
        }
        out.value.ok_or_else(Vec::new)
    }

    /// `renderer.describe`, as a top-level call.
    pub fn describe(
        &self,
        module: &Arc<LoadedModule>,
        build: &BuildBudget,
    ) -> Result<CallOutcome<String>, HostError> {
        self.top_level(module, None, build, |g, s| g.call_describe(s))
    }

    /// One top-level call, run on the pool (04 M9, DEC-22): see
    /// [`run_top_level`].
    fn top_level<T, F>(
        &self,
        module: &Arc<LoadedModule>,
        instance: Option<&str>,
        build: &BuildBudget,
        f: F,
    ) -> Result<CallOutcome<T>, HostError>
    where
        T: Send + 'static,
        F: FnOnce(&Renderer, &mut Store<ModState>) -> wasmtime::Result<T> + Send + 'static,
    {
        // Calls on one host are serialized: concurrent ones would share
        // render-core's frames and deadline. Parallel workers each need
        // their own ModuleHost and render-core. The gate is taken first,
        // here; the worker reads the budget after the wait, so waiting for
        // the gate or for a worker counts against the build (decision C).
        let _gate = self.gate()?;
        let rc = Arc::clone(&self.rc);
        let module = Arc::clone(module);
        let instance = instance.map(str::to_owned);
        let (build, return_limit) = (*build, self.return_limit);
        self.on_pool(move || {
            run_top_level(&rc, &module, instance.as_deref(), &build, return_limit, f)
        })?
    }
}

/// The body of one top-level call, on a pool worker under the caller's
/// gate: a fresh deadline on render-core and on every module Store the
/// call creates (DEC-16), a fresh call stack and return budget, and the
/// module's frame.
fn run_top_level<T>(
    rc: &Arc<Mutex<RenderCoreHost>>,
    module: &Arc<LoadedModule>,
    instance: Option<&str>,
    build: &BuildBudget,
    return_limit: u64,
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
        rc: Arc::clone(rc),
        instance: instance.map(str::to_owned),
        stack: Mutex::new(Vec::new()),
        returned: AtomicU64::new(0),
        return_limit,
        diagnostics: Mutex::new(Vec::new()),
        start: Instant::now(),
        deadline_ms,
    });
    rc.lock()
        .map_err(|_| poisoned())?
        .start_top_level(deadline_ms);
    let r = run_frame(&call, module, f);
    let mut diagnostics = std::mem::take(&mut *call.diagnostics.lock().map_err(|_| poisoned())?);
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

/// The output caps at the render boundary (01 §4.3, 04 M9; plan-13 G):
/// `main`, each aux file, their number and their total. Each cap passed
/// gives one `E-BUDGET` that names the module and the instance.
fn output_over_caps(o: &imp::types::Output, module: &ModuleId, instance: &str) -> Vec<Diagnostic> {
    let refuse = |what: String| {
        Diagnostic::error(E_BUDGET, format!("{module} ({instance}) returned {what}"))
            .with_origin(Origin::Host)
    };
    let mib = |n: usize| n >> 20;
    let mut over = Vec::new();
    let main = o.page.as_ref().map_or(0, |p| p.main.len());
    if main > MAX_OUTPUT_MAIN_BYTES {
        over.push(refuse(format!(
            "a page part of {main} bytes; the limit is {} MiB",
            mib(MAX_OUTPUT_MAIN_BYTES)
        )));
    }
    if o.aux_files.len() > MAX_AUX_FILES {
        over.push(refuse(format!(
            "{} aux files; the limit is {MAX_AUX_FILES}",
            o.aux_files.len()
        )));
    }
    for (name, data) in &o.aux_files {
        if data.len() > MAX_AUX_FILE_BYTES {
            over.push(refuse(format!(
                "the aux file {name:?} of {} bytes; the limit is {} MiB",
                data.len(),
                mib(MAX_AUX_FILE_BYTES)
            )));
        }
    }
    let total = o
        .aux_files
        .iter()
        .fold(main, |sum, (_, data)| sum.saturating_add(data.len()));
    if total > MAX_OUTPUT_BYTES {
        over.push(refuse(format!(
            "{total} bytes in all; the limit is {} MiB",
            mib(MAX_OUTPUT_BYTES)
        )));
    }
    over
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
    /// Bytes returned to guests so far, and the cap (decision C).
    returned: AtomicU64,
    return_limit: u64,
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
    #[error("more than the allowed bytes were returned to the module in one call")]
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
        // Unreachable through the public API today (a parent is loaded
        // before its child, so a chain can't loop), kept as the guard 01
        // §4.4 rule 4 names.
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
        rc.bookkeeping(call.remaining_ms(), |b, s| {
            b.site_module_snapshot().call_enter_call(s, &caller)
        })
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
        match rc.bookkeeping(call.remaining_ms(), |b, s| {
            b.site_module_snapshot().call_exit_call(s)
        }) {
            Ok(ds) => call.push_diagnostics(attribute_frame(ds, &module.id)),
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
                        "module {} received more than {} bytes from the host while rendering \
                         {}",
                        module.id,
                        call.return_limit,
                        instance.as_deref().unwrap_or("(no instance)")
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

/// render-core's warning that a transclusion's source is missing (spec
/// §7.2, TR2), which it writes into the frame of the module that asked for
/// the copy (phase 11 decision B). render-core refuses the code from a
/// module, so a frame's `W-TX-MISSING` is always render-core's.
const W_TX_MISSING: &str = "W-TX-MISSING";

/// A frame's diagnostics from `exit-call`, attributed (DEC-20 D2): the
/// module's, except render-core's own `E-MODULE-DIAGNOSTIC`, which it
/// writes for a report past its cap and for a report it refuses (a code
/// whose prefix doesn't match the severity, a caller that isn't a module
/// id, a [`W_TX_MISSING`] report), anywhere in the frame, and its
/// [`W_TX_MISSING`]. A module that reports `E-MODULE-DIAGNOSTIC` itself is
/// shown as render-core's too; under SEC5 (bugs, not malice) that is
/// accepted, and render-core reserving the code is a PROPOSAL.
fn attribute_frame(ds: Vec<rcx::types::Diagnostic>, id: &ModuleId) -> Vec<Diagnostic> {
    ds.into_iter()
        .map(|d| {
            let origin = if d.code == E_MODULE_DIAGNOSTIC || d.code == W_TX_MISSING {
                Origin::RenderCore
            } else {
                Origin::Module(id.clone())
            };
            rc::from_wit(d, origin)
        })
        .collect()
}

/// Adds a module's returned diagnostics: at most
/// [`MAX_MODULE_DIAGNOSTICS`], then one notice counting the rest
/// (decision C), and without copies of a refusal the host already
/// recorded (same code and message), which a guest passing its parent's
/// error up would otherwise duplicate.
fn merge_module_diags(all: &mut Vec<Diagnostic>, ds: Vec<imp::types::Diagnostic>, id: &ModuleId) {
    let mut kept = 0usize;
    let mut dropped = 0usize;
    for d in ds {
        let dup = all
            .iter()
            .any(|h| h.origin == Origin::Host && h.code == d.code && h.message == d.message);
        if dup {
            continue;
        }
        if kept == MAX_MODULE_DIAGNOSTICS {
            dropped += 1;
            continue;
        }
        kept += 1;
        all.push(module_diag(d, id));
    }
    if dropped > 0 {
        all.push(
            Diagnostic::error(
                E_MODULE_DIAGNOSTIC,
                format!(
                    "module {id} returned {dropped} more diagnostics than the \
                     {MAX_MODULE_DIAGNOSTICS} allowed; they were dropped"
                ),
            )
            .with_origin(Origin::Host),
        );
    }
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
        f: impl FnOnce(&RenderCore, &mut Store<RcState>) -> wasmtime::Result<R>,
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
        if before.saturating_add(bytes) > self.call.return_limit {
            return Err(wasmtime::Error::new(HostStop::Return));
        }
        Ok(())
    }

    /// A refusal returned to the guest as data. With `record`, the host
    /// also keeps it, so a guest that drops it still fails the call (over-
    /// depth and re-entry, 01 §4.4 rule 4). A root's `parent.*` stub isn't
    /// recorded: falling back when there is no parent is legitimate
    /// (01 §4.2).
    fn refusal(&self, code: &str, message: String, record: bool) -> imp::types::Diagnostic {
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
        if record {
            self.call.push_diagnostics([host]);
        }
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
                false,
            );
            return Ok(refused(d));
        };
        match run_frame(&self.call, &parent, f) {
            Ok(Ok(v)) => {
                self.charge(v.returned())?;
                Ok(v)
            }
            Ok(Err(d)) => {
                let d = self.refusal(&d.code, d.message, true);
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

/// A module's output as render-core's `build.assemble-page` takes it
/// (01 §3.2): the same record in render-core's bindings.
pub fn output_to_rc(o: imp::types::Output) -> rcx::types::Output {
    rcx::types::Output {
        page: o.page.map(|p| rcx::types::Page {
            main: p.main,
            head: rcx::types::HeadMeta {
                title: p.head.title,
                description: p.head.description,
                image: p.head.image,
                image_alt: p.head.image_alt,
                published: p.head.published,
                modified: p.head.modified,
            },
            libraries: p.libraries,
            search_index: p.search_index.map(query_to_rc),
        }),
        aux_files: o.aux_files,
    }
}

/// render-core's instance for an entry (`build.instance`) as the
/// instance a module renders (01 §2.6): the same record in the module's
/// bindings.
pub fn instance_from_rc(i: rcx::types::Instance) -> imp::types::Instance {
    imp::types::Instance {
        id: i.id,
        path: i.path,
        header: i.header,
        sections: i.sections,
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

impl<A: Returned, B: Returned> Returned for (A, B) {
    fn returned(&self) -> u64 {
        self.0.returned() + self.1.returned()
    }
}

impl Returned for imp::types::Query {
    fn returned(&self) -> u64 {
        self.modules.returned()
            + self.path_prefix.returned()
            + self.tags_all.returned()
            + self.series.returned()
            + self.where_eq.returned()
            + self.order_by.returned()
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
                + p.head.published.returned()
                + p.head.modified.returned()
                + p.libraries.returned()
                + p.search_index.returned()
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

    /// 04 M9, plan-13 F: a real build allows each `build.*` call 10 s
    /// within its 300 s, whatever the test-support override does.
    #[test]
    fn m9_build_budget_keeps_the_10_s_call_limit() {
        for b in [BuildBudget::start(), BuildBudget::with_limit_ms(5)] {
            assert_eq!(b.call_limit_ms, MAX_DEADLINE_MS);
        }
        assert_eq!(MAX_DEADLINE_MS, 10_000);
        assert_eq!(BuildBudget::start().limit_ms, BUILD_TIME_LIMIT_MS);
    }

    /// 01 §3.2, §2.6 (phase 13): the converters between the module's and
    /// render-core's bindings keep every field.
    #[test]
    fn output_and_instance_converters_keep_every_field() {
        let q = imp::types::Query {
            modules: vec!["t.echo".into()],
            path_prefix: Some("blog/".into()),
            tags_all: vec!["a".into()],
            series: Some("s".into()),
            where_eq: vec![("k".into(), "1".into())],
            order_by: vec!["-date".into()],
            limit: Some(3),
        };
        let o = output_to_rc(imp::types::Output {
            page: Some(imp::types::Page {
                main: "<p>m</p>".into(),
                head: imp::types::HeadMeta {
                    title: "T".into(),
                    description: Some("D".into()),
                    image: Some("i.png".into()),
                    image_alt: Some("A".into()),
                    published: Some("2026-12-01".into()),
                    modified: Some("2026-12-02".into()),
                },
                libraries: vec!["lib".into()],
                search_index: Some(q),
            }),
            aux_files: vec![("feed.xml".into(), b"x".to_vec())],
        });
        let p = o.page.unwrap();
        assert_eq!(p.main, "<p>m</p>");
        assert_eq!(
            (p.head.title.as_str(), p.head.description.as_deref()),
            ("T", Some("D"))
        );
        assert_eq!(
            (p.head.image.as_deref(), p.head.image_alt.as_deref()),
            (Some("i.png"), Some("A"))
        );
        assert_eq!(
            (p.head.published.as_deref(), p.head.modified.as_deref()),
            (Some("2026-12-01"), Some("2026-12-02"))
        );
        assert_eq!(p.libraries, ["lib"]);
        let q = p.search_index.unwrap();
        assert_eq!(
            (q.path_prefix.as_deref(), q.limit),
            (Some("blog/"), Some(3))
        );
        assert_eq!(q.order_by, ["-date"]);
        assert_eq!(o.aux_files, [("feed.xml".to_owned(), b"x".to_vec())]);
        let i = instance_from_rc(rcx::types::Instance {
            id: "e1".into(),
            path: "blog/e1".into(),
            header: "{}".into(),
            sections: vec![("body".into(), "Text.".into())],
        });
        assert_eq!(
            (i.id.as_str(), i.path.as_str(), i.header.as_str()),
            ("e1", "blog/e1", "{}")
        );
        assert_eq!(i.sections, [("body".to_owned(), "Text.".to_owned())]);
    }

    /// The host is shared with install's `describe` callback and the call
    /// pool's threads (01 §1.1).
    #[test]
    fn host_types_are_send_and_sync() {
        fn send_sync<T: Send + Sync>() {}
        send_sync::<ModuleHost>();
        send_sync::<LoadedModule>();
        fn takes_describe(_: &crate::install::Describe<'_>) {}
        let _ = |host: &ModuleHost| takes_describe(&|c, m| host.describe_package(c, m));
    }

    /// Decision C: every string and byte field of an `Output` a parent
    /// returns counts against the child's budget.
    #[test]
    fn m9_returned_counts_every_output_field() {
        let s = |n: usize| "x".repeat(n);
        let out = imp::types::Output {
            page: Some(imp::types::Page {
                main: s(1),
                head: imp::types::HeadMeta {
                    title: s(2),
                    description: Some(s(4)),
                    image: Some(s(8)),
                    image_alt: Some(s(16)),
                    published: Some(s(32)),
                    modified: Some(s(64)),
                },
                libraries: vec![s(128)],
                search_index: Some(imp::types::Query {
                    modules: vec![s(256)],
                    path_prefix: Some(s(512)),
                    tags_all: vec![s(1024)],
                    series: Some(s(2048)),
                    where_eq: vec![(s(4096), s(8192))],
                    order_by: vec![s(16384)],
                    limit: Some(3),
                }),
            }),
            aux_files: vec![(s(32768), vec![0; 65536])],
        };
        assert_eq!(out.returned(), (1 << 17) - 1);
    }

    fn wit_diag(code: &str, message: &str) -> imp::types::Diagnostic {
        imp::types::Diagnostic {
            severity: imp::types::Severity::Warning,
            code: code.to_owned(),
            message: message.to_owned(),
            entry: None,
            part: None,
            field: None,
            range: None,
        }
    }

    /// xtask's rule for the target folder, shared by every reader (DEC-14
    /// D1).
    mod target_dir {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../xtask/src/target_dir.rs"
        ));
    }

    /// A file under `target/`, built by xtask; missing is a failure with
    /// the build instruction, never a skip (phase 07 decision G). The
    /// target folder is `CARGO_TARGET_DIR`, read from the workspace root
    /// when relative, else `<workspace>/target` (phase 14 decision N).
    fn built(path: &str, build: &str) -> Vec<u8> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = target_dir::target_dir(&root, std::env::var_os("CARGO_TARGET_DIR")).join(path);
        std::fs::read(&path).unwrap_or_else(|e| {
            panic!(
                "{} is missing ({e}). Build it first with `{build}` \
                 (phase 07 decision G: this test never skips).",
                path.display()
            )
        })
    }

    fn render_core(h: &HostEngine) -> RenderCoreHost {
        let wasm = built("render-core.wasm", "cargo xtask build-wasm");
        RenderCoreHost::new(h, &Component::new(h.engine(), wasm).unwrap()).unwrap()
    }

    /// 04 M9, DEC-22 "Process model": a top-level call runs on a pool
    /// worker, whose native stack fits a full chain, not on the caller's
    /// thread.
    #[test]
    fn m9_top_level_call_runs_on_a_pool_worker() {
        let h = HostEngine::new().unwrap();
        let pool = Arc::new(CallPool::with_workers(1).unwrap());
        let host = ModuleHost::new(&h, render_core(&h), pool);
        let build = "cargo xtask test-modules --build-only";
        let toml = built("test-modules/t.echo/module.toml", build);
        let manifest = Manifest::parse(std::str::from_utf8(&toml).unwrap()).unwrap();
        let wasm = built("test-modules/t.echo/renderer.wasm", build);
        let component = Component::new(h.engine(), wasm).unwrap();
        let echo = host
            .load(ModuleSpec {
                id: manifest.module.id.clone(),
                deadline_ms: manifest.limits.deadline_ms(),
                capabilities: &manifest.capabilities.imports,
                component: &component,
                parent: None,
            })
            .unwrap();
        let out = host
            .top_level(&echo, Some("e1"), &BuildBudget::start(), |g, s| {
                let thread = std::thread::current().name().map(str::to_owned);
                g.call_describe(s).map(|_| thread)
            })
            .unwrap();
        assert!(!out.failed(), "{:?}", out.diagnostics);
        assert_eq!(out.value.flatten().as_deref(), Some("wasm-call-0"));
        assert!(!pool::on_worker());
    }

    /// DEC-20 D2, through the real render-core: its refusal of a report
    /// whose code doesn't match its severity (inside the frame) and its
    /// cap notice (after 100 reports) are render-core's; the module's own
    /// reports are the module's (phase 07 security review 2, low 2).
    #[test]
    fn dec20_d2_frame_attribution_through_render_core() {
        let h = HostEngine::new().unwrap();
        let mut rc = render_core(&h);
        let id = ModuleId::parse("t.echo").unwrap();
        let caller = rcx::snapshot::Caller {
            module_id: id.as_str().to_owned(),
            instance: Some("e1".to_owned()),
        };
        rc.start_top_level(MAX_DEADLINE_MS);
        rc.invoke(|b, s| b.site_module_snapshot().call_enter_call(s, &caller))
            .unwrap();
        let mut mismatched = wit_diag("W-X", "error with a warning code");
        mismatched.severity = imp::types::Severity::Error;
        let reports = std::iter::once(mismatched)
            .chain((0..150).map(|i| wit_diag("W-X", &i.to_string())))
            .map(diag_to_rc);
        for d in reports {
            rc.invoke(|b, s| b.site_module_diagnostics().call_report(s, &d))
                .unwrap();
        }
        let ds = rc
            .invoke(|b, s| b.site_module_snapshot().call_exit_call(s))
            .unwrap();
        let got = attribute_frame(ds, &id);
        assert_eq!(got.len(), MAX_MODULE_DIAGNOSTICS + 1, "{got:?}");
        let rc_codes: Vec<usize> = (0..got.len())
            .filter(|&i| got[i].origin == Origin::RenderCore)
            .collect();
        assert_eq!(rc_codes, [0, MAX_MODULE_DIAGNOSTICS], "{got:?}");
        assert!(rc_codes.iter().all(|&i| got[i].code == E_MODULE_DIAGNOSTIC));
        assert!(
            got[0].message.contains("must match the severity"),
            "{:?}",
            got[0]
        );
        assert!(
            got[MAX_MODULE_DIAGNOSTICS].message.contains("51 more"),
            "{:?}",
            got.last()
        );
        assert!(
            got[1..MAX_MODULE_DIAGNOSTICS]
                .iter()
                .all(|d| d.origin == Origin::Module(id.clone()) && d.code == "W-X")
        );
    }

    /// Phase 11 decision B, through the real render-core: the
    /// `W-TX-MISSING` that `transclusion.embed` writes into a module's
    /// frame is render-core's, with the caller's instance as its entry; a
    /// module that reports the code itself is refused (TR2).
    #[test]
    fn tr2_tx_missing_in_a_frame_is_render_cores() {
        let h = HostEngine::new().unwrap();
        let mut rc = render_core(&h);
        let id = ModuleId::parse("t.echo").unwrap();
        let caller = rcx::snapshot::Caller {
            module_id: id.as_str().to_owned(),
            instance: Some("e1".to_owned()),
        };
        rc.start_top_level(MAX_DEADLINE_MS);
        let snap = br#"{"version":1,"profile":"editor","entries":[{"path":"_source/e.md",
            "source":"+++\nid = \"e1\"\n+++\n::: title\nT\n:::\n::: body\nB\n:::\n"}],
            "config":null,"lock":null,"manifests":[],"files":[]}"#;
        rc.invoke(|b, s| b.site_module_snapshot().call_load(s, snap))
            .unwrap()
            .unwrap();
        rc.invoke(|b, s| b.site_module_snapshot().call_enter_call(s, &caller))
            .unwrap();
        let (gone, x) = ("gone".to_owned(), "x".to_owned());
        let html = rc
            .invoke(|b, s| b.site_module_transclusion().call_embed(s, &gone, &x))
            .unwrap()
            .unwrap();
        assert!(
            html.contains("<p class=\"tx-missing\" role=\"note\">"),
            "{html}"
        );
        let forged = diag_to_rc(wit_diag(W_TX_MISSING, "a module's own"));
        rc.invoke(|b, s| b.site_module_diagnostics().call_report(s, &forged))
            .unwrap();
        let ds = rc
            .invoke(|b, s| b.site_module_snapshot().call_exit_call(s))
            .unwrap();
        let got = attribute_frame(ds, &id);
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(
            got.iter().all(|d| d.origin == Origin::RenderCore),
            "{got:?}"
        );
        assert_eq!(got[0].code, W_TX_MISSING);
        assert_eq!(got[0].entry.as_ref().map(|e| e.as_str()), Some("e1"));
        assert_eq!(got[1].code, E_MODULE_DIAGNOSTIC);
        assert!(got[1].message.contains("only render-core"), "{:?}", got[1]);
    }

    /// Decision C: returned diagnostics are capped like reports.
    #[test]
    fn dec20_d2_returned_diagnostics_are_capped() {
        let id = ModuleId::parse("t.echo").unwrap();
        let ds = (0..MAX_MODULE_DIAGNOSTICS + 7)
            .map(|i| wit_diag("W-X", &i.to_string()))
            .collect();
        let mut all = Vec::new();
        merge_module_diags(&mut all, ds, &id);
        assert_eq!(all.len(), MAX_MODULE_DIAGNOSTICS + 1);
        let last = all.last().unwrap();
        assert_eq!(
            (last.code.as_str(), &last.origin),
            (E_MODULE_DIAGNOSTIC, &Origin::Host)
        );
        assert!(last.message.contains(" 7 more"), "{}", last.message);
    }

    /// Decision C: the build budget counts down and stops at zero.
    #[test]
    fn m9_build_budget_counts_down() {
        assert_eq!(BuildBudget::with_limit_ms(0).remaining_ms(), 0);
        let b = BuildBudget::start();
        assert!(b.remaining_ms() <= BUILD_TIME_LIMIT_MS && b.remaining_ms() > 0);
    }
}

//! render-core in its own Store (01 §3.5, §4.3; DEC-14 D1; DEC-16, S04).
//!
//! - The Store has the epoch deadline and the 256 MiB limiter, like every
//!   module Store (04 M9). Its deadline is set again at the start of each
//!   top-level call, because the Store outlives calls (DEC-16, S04).
//! - A trap inside render-core poisons its Store (every later call fails
//!   with `CannotEnterComponent`), so the host drops it, instantiates
//!   render-core again and replays the last snapshot and the deltas since
//!   (01 §4.3 "Crash"; DEC-16, S04).
//! - The deltas kept for that replay are capped: at most
//!   [`MAX_KEPT_DELTAS`] and [`MAX_KEPT_DELTA_BYTES`] since the last
//!   successful load. Past either, `apply_delta` is refused with
//!   `E-SNAPSHOT` and nothing changes, until the host loads a snapshot
//!   again (04 M9, DEC-22; phase 08 decision H).
//! - render-core imports nothing, so its linker is empty (01 §1.2).

use model::{ByteRange, Diagnostic, EntryId, Origin, Severity};
use wasmtime::component::{Component, Linker};
use wasmtime::{Engine, Store, Trap};

use crate::cache::{CacheOutcome, load_component};
use crate::codes::{E_BUDGET_DEADLINE, E_BUDGET_MEMORY, E_MODULE_TRAP, E_SNAPSHOT};
use crate::limiter::Limiter;
use crate::limits::{MAX_DEADLINE_MS, MAX_KEPT_DELTA_BYTES, MAX_KEPT_DELTAS, RC_BOOKKEEPING_MS};
use crate::{HostEngine, HostError};

/// Host-side bindings for `world render-core` (wit/site-module.wit).
pub mod bindings {
    wasmtime::component::bindgen!({
        path: "../../wit",
        world: "render-core",
    });
}

use bindings::exports::site::module::types as wit;
use bindings::{RenderCore, RenderCorePre};

/// A Store's data: only the limiter (render-core has no imports).
#[derive(Debug, Default)]
pub struct RcState {
    limiter: Limiter,
}

/// Why a call into render-core (or a module) stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrapKind {
    /// The epoch deadline passed (`E-BUDGET-DEADLINE`).
    Deadline,
    /// The limiter refused memory growth (`E-BUDGET-MEMORY`).
    Memory,
    /// Any other trap (`E-MODULE-TRAP`).
    Other,
}

impl TrapKind {
    /// Classifies a wasmtime error; `memory_hit` comes from the limiter.
    pub fn classify(err: &wasmtime::Error, memory_hit: bool) -> Self {
        if memory_hit {
            Self::Memory
        } else if err.downcast_ref::<Trap>() == Some(&Trap::Interrupt) {
            Self::Deadline
        } else {
            Self::Other
        }
    }

    /// The diagnostic code for this kind.
    pub fn code(self) -> &'static str {
        match self {
            Self::Deadline => E_BUDGET_DEADLINE,
            Self::Memory => E_BUDGET_MEMORY,
            Self::Other => E_MODULE_TRAP,
        }
    }
}

/// A call that trapped: the diagnostic to report (01 §4.3 "Crash").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trapped {
    /// What stopped the call.
    pub kind: TrapKind,
    /// The error diagnostic, origin host (boxed: `Trapped` travels in
    /// `Result`s).
    pub diagnostic: Box<Diagnostic>,
}

/// render-core's instance and Store, owned by the host.
pub struct RenderCoreHost {
    /// Keeps the epoch ticker running for as long as this host lives.
    host: HostEngine,
    limiter: Limiter,
    pre: RenderCorePre<RcState>,
    store: Store<RcState>,
    rc: RenderCore,
    snapshot: Option<Vec<u8>>,
    deltas: Vec<Vec<u8>>,
    rebuilds: u64,
    /// A rebuild couldn't replay the snapshot: every call fails until the
    /// host loads one again, rather than seeing an empty site.
    lost: bool,
}

impl std::fmt::Debug for RenderCoreHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderCoreHost")
            .field("has_snapshot", &self.snapshot.is_some())
            .field("deltas", &self.deltas.len())
            .field("rebuilds", &self.rebuilds)
            .finish_non_exhaustive()
    }
}

fn new_store(engine: &Engine, limiter: &Limiter) -> Store<RcState> {
    let mut store = Store::new(
        engine,
        RcState {
            limiter: limiter.clone(),
        },
    );
    store.limiter(|s| &mut s.limiter);
    store.epoch_deadline_trap();
    store.set_epoch_deadline(MAX_DEADLINE_MS);
    store
}

impl RenderCoreHost {
    /// Instantiates render-core from its compiled component. Linking fails
    /// if the component imports anything (01 §1.2): the linker is empty.
    pub fn new(engine: &HostEngine, component: &Component) -> Result<Self, HostError> {
        Self::build(engine, component, Limiter::new())
    }

    /// Compiles render-core through the editor's cache, or loads it from
    /// there (01 §2.2, S15: deserialized only from our own cache), and
    /// instantiates it. The binary passes the `render-core.wasm` it embeds.
    pub async fn from_cache(
        engine: &HostEngine,
        store: &dyn store::Store,
        wasm: &[u8],
    ) -> Result<(Self, CacheOutcome), HostError> {
        let (component, outcome) = load_component(engine, store, wasm).await?;
        Ok((Self::new(engine, &component)?, outcome))
    }

    /// The same with another memory cap. Only tests use this.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn with_limiter(
        engine: &HostEngine,
        component: &Component,
        limiter: Limiter,
    ) -> Result<Self, HostError> {
        Self::build(engine, component, limiter)
    }

    fn build(
        engine: &HostEngine,
        component: &Component,
        limiter: Limiter,
    ) -> Result<Self, HostError> {
        let linker = Linker::<RcState>::new(engine.engine());
        let pre = RenderCorePre::new(linker.instantiate_pre(component)?)?;
        let mut store = new_store(engine.engine(), &limiter);
        let rc = pre.instantiate(&mut store)?;
        Ok(Self {
            host: engine.clone(),
            limiter,
            pre,
            store,
            rc,
            snapshot: None,
            deltas: Vec::new(),
            rebuilds: 0,
            lost: false,
        })
    }

    /// How many times the Store was rebuilt after a trap.
    pub fn rebuilds(&self) -> u64 {
        self.rebuilds
    }

    /// Starts a top-level call: a fresh deadline and a cleared memory flag
    /// (DEC-16, S04). Module calls pass their own `deadline-ms`.
    pub fn start_top_level(&mut self, deadline_ms: u64) {
        self.store.set_epoch_deadline(deadline_ms);
        self.store.data_mut().limiter.reset();
    }

    /// Runs `f` against render-core without touching the deadline. On a
    /// trap the Store is rebuilt and the snapshot replayed before this
    /// returns, so the next call finds a working render-core.
    pub fn invoke<T>(
        &mut self,
        f: impl FnOnce(&RenderCore, &mut Store<RcState>) -> wasmtime::Result<T>,
    ) -> Result<T, Trapped> {
        if self.lost {
            return Err(Trapped {
                kind: TrapKind::Other,
                diagnostic: Box::new(Diagnostic::error(
                    E_MODULE_TRAP,
                    "render-core lost the site data after a trap; load the snapshot again",
                )),
            });
        }
        match f(&self.rc, &mut self.store) {
            Ok(v) => Ok(v),
            Err(e) => {
                let kind = TrapKind::classify(&e, self.store.data().limiter.hit());
                let diagnostic = Box::new(Diagnostic::error(
                    kind.code(),
                    format!("render-core stopped: {}", trap_summary(&e)),
                ));
                self.rebuild();
                Err(Trapped { kind, diagnostic })
            }
        }
    }

    /// Host bookkeeping inside a module call (`enter-call`, `exit-call`):
    /// a short deadline of its own, then `restore_ms`, what is left of the
    /// call's budget (DEC-16, S04).
    pub fn bookkeeping<T>(
        &mut self,
        restore_ms: u64,
        f: impl FnOnce(&RenderCore, &mut Store<RcState>) -> wasmtime::Result<T>,
    ) -> Result<T, Trapped> {
        self.store.set_epoch_deadline(RC_BOOKKEEPING_MS);
        let r = self.invoke(f);
        self.store.set_epoch_deadline(restore_ms);
        r
    }

    /// Whether a failed replay left render-core without site data.
    pub fn lost(&self) -> bool {
        self.lost
    }

    /// The deltas kept since the last successful load, and their bytes
    /// (04 M9; phase 08 decision H: at most [`MAX_KEPT_DELTAS`] and
    /// [`MAX_KEPT_DELTA_BYTES`]).
    pub fn kept_deltas(&self) -> (usize, usize) {
        (self.deltas.len(), self.deltas.iter().map(Vec::len).sum())
    }

    /// The refusal for a delta of `len` bytes that would pass the cap on
    /// kept deltas, if it would (04 M9, DEC-22; phase 08 decision H).
    fn delta_cap_refusal(&self, len: usize) -> Option<Diagnostic> {
        let (count, bytes) = self.kept_deltas();
        if count < MAX_KEPT_DELTAS && bytes.saturating_add(len) <= MAX_KEPT_DELTA_BYTES {
            return None;
        }
        Some(Diagnostic::error(
            E_SNAPSHOT,
            format!(
                "too many changes since the last snapshot load ({count} deltas, {bytes} bytes \
                 kept; at most {MAX_KEPT_DELTAS} deltas and {} MiB): load the snapshot again",
                MAX_KEPT_DELTA_BYTES >> 20
            ),
        ))
    }

    /// Spoils the kept snapshot so the next rebuild's replay fails. Only
    /// tests use this.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn spoil_snapshot_for_test(&mut self) {
        if let Some(s) = self.snapshot.as_mut() {
            *s = b"not json".to_vec();
        }
    }

    /// A direct call from the host (not on behalf of a module), with the
    /// largest deadline.
    fn direct<T>(
        &mut self,
        f: impl FnOnce(&RenderCore, &mut Store<RcState>) -> wasmtime::Result<T>,
    ) -> Result<T, Trapped> {
        self.start_top_level(MAX_DEADLINE_MS);
        self.invoke(f)
    }

    /// Drops the poisoned Store, instantiates render-core again and replays
    /// the snapshot and deltas under one deadline for the whole replay. If
    /// the replay fails, render-core is marked lost and refuses every call
    /// until the next `load` (fail closed).
    fn rebuild(&mut self) {
        self.rebuilds += 1;
        let mut store = new_store(self.host.engine(), &self.limiter);
        let Ok(rc) = self.pre.instantiate(&mut store) else {
            // Instantiating a component that instantiated before can only
            // fail on resource exhaustion; keep the old (poisoned) Store,
            // whose calls will keep failing with a trap diagnostic.
            return;
        };
        self.store = store;
        self.rc = rc;
        let (snapshot, deltas) = (self.snapshot.take(), std::mem::take(&mut self.deltas));
        let Some(snapshot) = snapshot else { return };
        self.start_top_level(MAX_DEADLINE_MS);
        let loaded = self
            .rc
            .site_module_snapshot()
            .call_load(&mut self.store, &snapshot);
        if !matches!(loaded, Ok(Ok(()))) {
            self.lost = true;
            return;
        }
        for d in &deltas {
            let applied = self
                .rc
                .site_module_snapshot()
                .call_apply_delta(&mut self.store, d);
            if !matches!(applied, Ok(Ok(()))) {
                self.lost = true;
                return;
            }
        }
        self.snapshot = Some(snapshot);
        self.deltas = deltas;
    }

    /// `snapshot.load` (01 §3.5): `Ok(Err(..))` is render-core refusing the
    /// snapshot, `Err` a trap.
    pub fn load_snapshot(&mut self, data: &[u8]) -> Result<Result<(), Vec<Diagnostic>>, Trapped> {
        // The one call allowed while lost. Only a successful load clears
        // it: a refusal or a trap leaves it as it was, or as the trap's
        // rebuild set it (phase 07 security review 2, low 1).
        let was_lost = std::mem::replace(&mut self.lost, false);
        let r = match self.direct(|rc, s| rc.site_module_snapshot().call_load(s, data)) {
            Ok(r) => r,
            Err(trapped) => {
                self.lost |= was_lost;
                return Err(trapped);
            }
        };
        Ok(match r {
            Ok(()) => {
                self.snapshot = Some(data.to_vec());
                self.deltas.clear();
                Ok(())
            }
            Err(ds) => {
                self.lost |= was_lost;
                Err(from_wit_list(ds, &Origin::RenderCore))
            }
        })
    }

    /// `snapshot.apply-delta` (01 §3.5). A delta that would pass the cap
    /// on kept deltas is refused with `E-SNAPSHOT` (origin host) before
    /// render-core sees it: render-core's state and the kept deltas stay
    /// as they were, and only a successful [`Self::load_snapshot`] resets
    /// the cap. A delta that fails or traps is not kept (04 M9, DEC-22;
    /// phase 08 decision H).
    pub fn apply_delta(&mut self, data: &[u8]) -> Result<Result<(), Vec<Diagnostic>>, Trapped> {
        if let Some(refused) = self.delta_cap_refusal(data.len()) {
            return Ok(Err(vec![refused]));
        }
        let r = self.direct(|rc, s| rc.site_module_snapshot().call_apply_delta(s, data))?;
        Ok(match r {
            Ok(()) => {
                self.deltas.push(data.to_vec());
                Ok(())
            }
            Err(ds) => Err(from_wit_list(ds, &Origin::RenderCore)),
        })
    }

    /// `build.publish-view` (01 §3.1, D9).
    pub fn publish_view(
        &mut self,
    ) -> Result<
        Result<bindings::exports::site::module::build::PublishFiles, Vec<Diagnostic>>,
        Trapped,
    > {
        let r = self.direct(|rc, s| rc.site_module_build().call_publish_view(s))?;
        Ok(r.map_err(|ds| from_wit_list(ds, &Origin::RenderCore)))
    }

    /// Runs a render-core export with a deadline of its own, at most the
    /// largest per-call deadline: a `build.*` call in a site build
    /// (plan-13 F, 04 M9), through [`crate::linker::ModuleHost::build_call`].
    pub fn call_within<T>(
        &mut self,
        deadline_ms: u64,
        f: impl FnOnce(&RenderCore, &mut Store<RcState>) -> wasmtime::Result<T>,
    ) -> Result<T, Trapped> {
        self.start_top_level(deadline_ms.min(MAX_DEADLINE_MS));
        self.invoke(f)
    }

    /// Runs any render-core export directly, with the largest deadline
    /// (host-function fixtures, determinism runs).
    pub fn call<T>(
        &mut self,
        f: impl FnOnce(&RenderCore, &mut Store<RcState>) -> wasmtime::Result<T>,
    ) -> Result<T, Trapped> {
        self.direct(f)
    }
}

/// The first line of a wasmtime error: the trap and, if known, the wasm
/// frame. Never more than 300 bytes in a message.
pub fn trap_summary(e: &wasmtime::Error) -> String {
    let mut s = match e.downcast_ref::<Trap>() {
        Some(t) => t.to_string(),
        None => e.root_cause().to_string(),
    };
    if let Some(bt) = e.downcast_ref::<wasmtime::WasmBacktrace>()
        && let Some(frame) = bt.frames().first()
        && let Some(name) = frame.func_name()
    {
        s.push_str(" in ");
        s.push_str(name);
    }
    let mut end = s.len().min(300);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s.truncate(end);
    s
}

/// Converts render-core's WIT diagnostics; `origin` is who reported them.
pub fn from_wit_list(ds: Vec<wit::Diagnostic>, origin: &Origin) -> Vec<Diagnostic> {
    ds.into_iter()
        .map(|d| from_wit(d, origin.clone()))
        .collect()
}

/// Converts one WIT diagnostic (01 §3.1; DEC-20 D2: the host sets origin).
pub fn from_wit(d: wit::Diagnostic, origin: Origin) -> Diagnostic {
    let severity = match d.severity {
        wit::Severity::Error => Severity::Error,
        wit::Severity::Warning => Severity::Warning,
        wit::Severity::Info => Severity::Info,
    };
    let mut out = match severity {
        Severity::Error => Diagnostic::error(d.code, d.message),
        Severity::Warning => Diagnostic::warning(d.code, d.message),
        Severity::Info => Diagnostic::info(d.code, d.message),
    }
    .with_origin(origin);
    out.entry = d.entry.and_then(|e| EntryId::parse(&e).ok());
    out.part = d.part;
    out.field = d.field;
    out.range = d.range.and_then(|(a, b)| ByteRange::new(a, b).ok());
    out
}

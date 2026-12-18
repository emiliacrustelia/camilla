//! The one wasmtime [`Engine`] of an editor process (01 §1.1; 04 M14).
//!
//! The `Config` is the M14 posture: Cranelift only, epoch interruption,
//! NaN canonicalization, deterministic relaxed SIMD, unused proposals off,
//! and a module-version string naming this exact build, so wasmtime itself
//! refuses a `.cwasm` from any other build (DEC-16, S15).

use std::hash::Hasher;
use std::sync::Arc;

use sha2::{Digest, Sha256};
use wasmtime::{Config, Engine, ModuleVersionStrategy, OptLevel, Strategy, WasmFeatures};

use crate::HostError;
use crate::limits::WASM_STACK_BYTES;
use crate::ticker::EpochTicker;

/// The exact wasmtime release this crate is built against (04 M14: the 48
/// LTS line, approved 2026-12-14; 48.0.12 for RUSTSEC-2026-0691 to -0693,
/// approved 2026-12-18). A test checks it against `Cargo.lock`.
pub const WASMTIME_VERSION: &str = "48.0.12";

/// The editor's version. Every workspace crate shares it, so this is the
/// version of the `camilla` binary that links this crate.
pub const EDITOR_VERSION: &str = env!("CARGO_PKG_VERSION");

/// One epoch tick is one millisecond of monotonic time (DEC-16, S04), so a
/// Store's epoch deadline is its `deadline-ms`.
pub const TICK_MS: u64 = 1;

/// The string wasmtime writes into, and requires of, every precompiled
/// artifact (`ModuleVersionStrategy::Custom`, DEC-16, S15).
pub fn module_version_tag() -> String {
    format!("wasmtime-{WASMTIME_VERSION}+camilla-{EDITOR_VERSION}")
}

/// Proposals the host never enables (04 M14). render-core and modules are
/// Rust built for `wasm32-unknown-unknown` (Wasm 2.0 plus SIMD), wrapped as
/// synchronous components.
pub const UNUSED_PROPOSALS: WasmFeatures = WasmFeatures::THREADS
    .union(WasmFeatures::SHARED_EVERYTHING_THREADS)
    .union(WasmFeatures::TAIL_CALL)
    .union(WasmFeatures::MULTI_MEMORY)
    .union(WasmFeatures::EXCEPTIONS)
    .union(WasmFeatures::LEGACY_EXCEPTIONS)
    .union(WasmFeatures::MEMORY64)
    .union(WasmFeatures::EXTENDED_CONST)
    .union(WasmFeatures::FUNCTION_REFERENCES)
    .union(WasmFeatures::MEMORY_CONTROL)
    .union(WasmFeatures::GC)
    .union(WasmFeatures::CUSTOM_PAGE_SIZES)
    .union(WasmFeatures::STACK_SWITCHING)
    .union(WasmFeatures::WIDE_ARITHMETIC)
    .union(WasmFeatures::CUSTOM_DESCRIPTORS)
    .union(WasmFeatures::COMPACT_IMPORTS)
    .union(WasmFeatures::CM_VALUES)
    .union(WasmFeatures::CM_ASYNC)
    .union(WasmFeatures::CM_ASYNC_STACKFUL)
    .union(WasmFeatures::CM_MORE_ASYNC_BUILTINS)
    .union(WasmFeatures::CM_THREADING)
    .union(WasmFeatures::CM_ERROR_CONTEXT)
    .union(WasmFeatures::CM_FIXED_LENGTH_LISTS)
    .union(WasmFeatures::CM_GC)
    .union(WasmFeatures::CM_MAP)
    .union(WasmFeatures::CM64)
    .union(WasmFeatures::CM_IMPLEMENTS)
    // Off by default already; listed so the posture is explicit and a
    // test can require every flag to be classified.
    .union(WasmFeatures::GC_TYPES)
    .union(WasmFeatures::CM_NESTED_NAMES)
    .union(WasmFeatures::CM_CANON_NAMES);

/// The M14 `Config`. Implements 04 M14 and 01 §4.3 "Determinism".
pub fn posture_config() -> Result<Config, HostError> {
    let mut c = Config::new();
    c.strategy(Strategy::Cranelift)
        .cranelift_opt_level(OptLevel::Speed)
        // Identical server builds across CPUs (01 §3.6 item 4b, DEC-16).
        .cranelift_nan_canonicalization(true)
        .wasm_simd(true)
        .wasm_relaxed_simd(true)
        .relaxed_simd_deterministic(true)
        // Deadlines (01 §4.3); no fuel.
        .epoch_interruption(true)
        .max_wasm_stack(WASM_STACK_BYTES)
        .consume_fuel(false)
        .wasm_component_model(true)
        .parallel_compilation(true)
        // What Rust's wasm32-unknown-unknown output uses (Wasm 2.0).
        // Reference types are on by default; their setter needs the `gc`
        // feature, which stays off.
        .wasm_bulk_memory(true)
        .wasm_multi_value(true)
        // Unused proposals off (04 M14). Several per-proposal setters
        // exist only with wasmtime features this crate leaves off, so the
        // set is turned off in one call.
        .wasm_features(UNUSED_PROPOSALS, false);
    c.module_version(ModuleVersionStrategy::Custom(module_version_tag()))?;
    Ok(c)
}

/// The engine, its epoch ticker and the compatibility fingerprint used in
/// cache keys (01 §1.1, §2.2). Cloning is cheap and shares the ticker: it
/// runs until the last clone is dropped, and every host that sets
/// deadlines keeps one, so no deadline can silently stop firing (04 M9).
#[derive(Debug, Clone)]
pub struct HostEngine {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    engine: Engine,
    compat: String,
    _ticker: EpochTicker,
}

impl HostEngine {
    /// Builds the engine from [`posture_config`] and starts its ticker.
    pub fn new() -> Result<Self, HostError> {
        Self::build(&posture_config()?)
    }

    /// Builds an engine from another `Config`. Only tests use this, to show
    /// that artifacts from a different `Config` are never loaded
    /// (`test-support`, never enabled outside this crate's tests).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn from_config(config: &Config) -> Result<Self, HostError> {
        Self::build(config)
    }

    fn build(config: &Config) -> Result<Self, HostError> {
        let engine = Engine::new(config)?;
        let compat = compatibility_fingerprint(&engine);
        let ticker = EpochTicker::start(engine.clone())?;
        Ok(Self {
            inner: Arc::new(Inner {
                engine,
                compat,
                _ticker: ticker,
            }),
        })
    }

    /// The wasmtime engine.
    pub fn engine(&self) -> &Engine {
        &self.inner.engine
    }

    /// 16 hex digits of sha256 over `Engine::precompile_compatibility_hash`.
    /// It changes with any setting that affects compiled code (DEC-16, S15).
    /// Only meaningful within one editor version, which the cache key also
    /// carries.
    pub fn compatibility_fingerprint(&self) -> &str {
        &self.inner.compat
    }
}

fn compatibility_fingerprint(engine: &Engine) -> String {
    let mut h = ShaHasher(Sha256::new());
    std::hash::Hash::hash(&engine.precompile_compatibility_hash(), &mut h);
    let digest = h.0.finalize();
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// A `Hasher` that feeds sha256, so the fingerprint doesn't depend on
/// `DefaultHasher`'s unspecified algorithm.
struct ShaHasher(Sha256);

impl Hasher for ShaHasher {
    fn finish(&self) -> u64 {
        let d = self.0.clone().finalize();
        u64::from_le_bytes([d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]])
    }
    fn write(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }
}

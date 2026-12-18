//! Engine posture, epoch ticker, call pool and `.cwasm` cache
//! (04 M14, T4.9; 01 §1.1, §2.2, §4.3; DEC-16, S04, S15).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::mpsc;
use std::time::{Duration, Instant};

use module_host::cache::{CacheOutcome, cache_key, load_component};
use module_host::engine::{
    EDITOR_VERSION, HostEngine, UNUSED_PROPOSALS, WASMTIME_VERSION, module_version_tag,
    posture_config,
};
use module_host::pool::{CallPool, QUEUE_CAPACITY};
use module_host::{HostError, cache};
use store::{LocalFs, Precondition, Store as _};
use wasmtime::component::Component;
use wasmtime::{Instance, Module, ModuleVersionStrategy, Store, Trap};

/// `(func (export "f") (param i32) (result i32)
///    local.get 0 f32.reinterpret_i32 f32.const 0 f32.add i32.reinterpret_f32)`
const NAN_ADD: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, // header
    0x01, 0x06, 0x01, 0x60, 0x01, 0x7f, 0x01, 0x7f, // type (i32) -> i32
    0x03, 0x02, 0x01, 0x00, // func 0: type 0
    0x07, 0x05, 0x01, 0x01, b'f', 0x00, 0x00, // export "f"
    0x0a, 0x0e, 0x01, 0x0c, 0x00, 0x20, 0x00, 0xbe, 0x43, 0x00, 0x00, 0x00, 0x00, 0x92, 0xbc, 0x0b,
];

/// `(func (export "spin") (loop br 0))`
const SPIN: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, // header
    0x01, 0x04, 0x01, 0x60, 0x00, 0x00, // type () -> ()
    0x03, 0x02, 0x01, 0x00, // func 0: type 0
    0x07, 0x08, 0x01, 0x04, b's', b'p', b'i', b'n', 0x00, 0x00, // export "spin"
    0x0a, 0x09, 0x01, 0x07, 0x00, 0x03, 0x40, 0x0c, 0x00, 0x0b, 0x0b,
];

/// A shared memory (threads proposal): `(memory 1 1 shared)`.
const SHARED_MEMORY: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x05, 0x04, 0x01, 0x03, 0x01, 0x01,
];

/// A 64-bit memory (memory64 proposal): `(memory i64 1)`.
const MEMORY64: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x05, 0x03, 0x01, 0x04, 0x01,
];

/// The empty component.
const EMPTY_COMPONENT: &[u8] = &[0x00, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00];

fn host() -> HostEngine {
    HostEngine::new().unwrap()
}

/// 04 M14: the `Config` assertion. wasmtime's `Debug` lists every
/// `WasmFeatures` flag, the compiler settings and the tunables.
#[test]
fn m14_config_posture() {
    let dbg = format!("{:?}", posture_config().unwrap());
    let on = [
        "wasm_simd: true",
        "wasm_relaxed_simd: true",
        "wasm_bulk_memory: true",
        "wasm_multi_value: true",
        "wasm_reference_types: true",
        "wasm_component_model: true",
    ];
    // Every unused proposal, from the set itself, so a flag added to it
    // is checked too (Config's Debug prints each flag as `wasm_<name>`).
    let off: Vec<String> = UNUSED_PROPOSALS
        .iter_names()
        .map(|(name, _)| format!("wasm_{}: false", name.to_lowercase()))
        .collect();
    assert!(off.len() >= 27, "{off:?}");
    for want in on.iter().copied().chain(off.iter().map(String::as_str)) {
        assert!(dbg.contains(want), "Config lacks `{want}`:\n{dbg}");
    }
    for want in [
        "Cranelift",
        "\"enable_nan_canonicalization\": (\"true\"",
        "epoch_interruption: true",
        "consume_fuel: false",
        "relaxed_simd_deterministic: true",
    ] {
        assert!(dbg.contains(want), "Config lacks `{want}`:\n{dbg}");
    }
    assert!(
        !dbg.contains("Winch"),
        "Winch must never be configured:\n{dbg}"
    );
}

/// 04 M14 "Cranelift only": the crate enables no wasmtime feature beyond
/// the approved five (no `winch`, `async`, `cache`, WASI or profiling).
/// `engine` links the same wasmtime, and cargo unites the features both
/// crates ask for, so its line is pinned too.
#[test]
fn m14_wasmtime_features_are_the_approved_set() {
    let line = |toml: &'static str| toml.lines().find(|l| l.starts_with("wasmtime = ")).unwrap();
    assert_eq!(
        line(include_str!("../Cargo.toml")),
        "wasmtime = { version = \"=48.0.12\", default-features = false, features = \
         [\"cranelift\", \"runtime\", \"std\", \"component-model\", \"parallel-compilation\"] }"
    );
    assert_eq!(
        line(include_str!("../../engine/Cargo.toml")),
        "wasmtime = { version = \"=48.0.12\", default-features = false, features = \
         [\"runtime\", \"component-model\", \"std\"] }"
    );
}

/// `WASMTIME_VERSION` (in every cache key and the module-version tag) is
/// the version `Cargo.lock` resolved (DEC-16, S15).
#[test]
fn m14_wasmtime_version_matches_the_lockfile() {
    let lock = include_str!("../../../Cargo.lock");
    let mut lines = lock.lines();
    let mut found = None;
    while let Some(l) = lines.next() {
        if l == "name = \"wasmtime\"" {
            found = lines.next().map(str::to_owned);
        }
    }
    assert_eq!(found, Some(format!("version = \"{WASMTIME_VERSION}\"")));
    assert_eq!(
        module_version_tag(),
        format!("wasmtime-{WASMTIME_VERSION}+camilla-{EDITOR_VERSION}")
    );
}

/// 01 §3.6 item 4b: NaN canonicalization is on. A NaN with a payload comes
/// back canonical; without the setting it keeps its payload, so the test
/// tells the two apart.
#[test]
fn m14_nan_canonicalization() {
    fn add_zero(engine: &wasmtime::Engine, bits: i32) -> i32 {
        let module = Module::new(engine, NAN_ADD).unwrap();
        let mut store = Store::new(engine, ());
        store.set_epoch_deadline(10_000);
        let inst = Instance::new(&mut store, &module, &[]).unwrap();
        let f = inst.get_typed_func::<i32, i32>(&mut store, "f").unwrap();
        f.call(&mut store, bits).unwrap()
    }
    let payload = 0x7fa0_0001_u32 as i32;
    assert_eq!(add_zero(host().engine(), payload) as u32, 0x7fc0_0000);
    let mut lax = posture_config().unwrap();
    lax.cranelift_nan_canonicalization(false);
    let lax = HostEngine::from_config(&lax).unwrap();
    assert_ne!(add_zero(lax.engine(), payload) as u32, 0x7fc0_0000);
}

/// 04 M14: modules using a disabled proposal don't compile.
#[test]
fn m14_unused_proposals_are_refused() {
    let h = host();
    for (name, bytes) in [("threads", SHARED_MEMORY), ("memory64", MEMORY64)] {
        assert!(
            Module::new(h.engine(), bytes).is_err(),
            "{name} module compiled"
        );
    }
    Module::new(h.engine(), NAN_ADD).unwrap();
}

/// 01 §4.3, DEC-16 (S04): an epoch deadline of `n` ms interrupts a loop
/// after about `n` ms of monotonic time, within the 10% the phase allows.
#[test]
fn m9_epoch_deadline_is_milliseconds() {
    let h = host();
    let module = Module::new(h.engine(), SPIN).unwrap();
    let mut store = Store::new(h.engine(), ());
    let inst = Instance::new(&mut store, &module, &[]).unwrap();
    let spin = inst.get_typed_func::<(), ()>(&mut store, "spin").unwrap();
    let deadline = 300;
    store.set_epoch_deadline(deadline);
    let t = Instant::now();
    let err = spin.call(&mut store, ()).unwrap_err();
    let ms = t.elapsed().as_millis() as u64;
    assert_eq!(err.downcast_ref::<Trap>(), Some(&Trap::Interrupt));
    assert!(
        ms + 2 >= deadline && ms <= deadline + deadline / 10,
        "interrupted after {ms} ms, deadline {deadline} ms"
    );
}

#[test]
fn pool_runs_calls_and_survives_panics() {
    let pool = CallPool::with_workers(2).unwrap();
    assert_eq!(pool.workers(), 2);
    assert_eq!(pool.submit(|| 6 * 7).unwrap().join().unwrap(), 42);
    let r = pool.submit(|| -> u8 { panic!("host bug") }).unwrap().join();
    assert!(matches!(r, Err(HostError::CallPanicked)));
    assert_eq!(pool.submit(|| 1).unwrap().join().unwrap(), 1);
}

/// 01 §1.1: the queue is bounded; a full pool refuses at once.
#[test]
fn pool_is_bounded() {
    let pool = CallPool::with_workers(1).unwrap();
    let (release, wait) = mpsc::channel::<()>();
    let (started, is_running) = mpsc::channel::<()>();
    let blocker = pool
        .submit(move || {
            started.send(()).unwrap();
            wait.recv().unwrap();
        })
        .unwrap();
    is_running.recv_timeout(Duration::from_secs(5)).unwrap();
    let queued: Vec<_> = (0..QUEUE_CAPACITY)
        .map(|i| pool.submit(move || i).unwrap())
        .collect();
    assert!(matches!(pool.submit(|| 0), Err(HostError::PoolBusy)));
    release.send(()).unwrap();
    blocker.join().unwrap();
    for (i, h) in queued.into_iter().enumerate() {
        assert_eq!(h.join().unwrap(), i);
    }
}

async fn cache_store() -> (tempfile::TempDir, LocalFs) {
    let dir = tempfile::tempdir().unwrap();
    let fs = LocalFs::open(dir.path()).unwrap();
    (dir, fs)
}

/// 01 §2.2, S15: compiled once, then loaded from the cache.
#[tokio::test]
async fn t4_9_cache_compiles_once_then_loads() {
    let h = host();
    let (_dir, fs) = cache_store().await;
    let (_, first) = load_component(&h, &fs, EMPTY_COMPONENT).await.unwrap();
    assert_eq!(first, CacheOutcome::Compiled);
    let (_, second) = load_component(&h, &fs, EMPTY_COMPONENT).await.unwrap();
    assert_eq!(second, CacheOutcome::Loaded);
    let key = cache_key(&h, EMPTY_COMPONENT).unwrap();
    assert!(key.as_str().starts_with("cache/cwasm/"));
    assert!(key.as_str().contains(&cache::sha256_hex(EMPTY_COMPONENT)));
    assert!(key.as_str().contains(WASMTIME_VERSION));
    assert!(key.as_str().contains(EDITOR_VERSION));
    assert!(key.as_str().contains(h.compatibility_fingerprint()));
}

/// 04 M14 (DEC-16, S15): an artifact compiled under another `Config`
/// (here without NaN canonicalization, which wasmtime itself doesn't check)
/// has another key, so it is never looked up.
#[tokio::test]
async fn m14_other_config_has_another_key() {
    let h = host();
    let mut lax = posture_config().unwrap();
    lax.cranelift_nan_canonicalization(false);
    let lax = HostEngine::from_config(&lax).unwrap();
    assert_ne!(
        h.compatibility_fingerprint(),
        lax.compatibility_fingerprint()
    );
    assert_ne!(
        cache_key(&h, EMPTY_COMPONENT).unwrap(),
        cache_key(&lax, EMPTY_COMPONENT).unwrap()
    );
    let (_dir, fs) = cache_store().await;
    let (_, o) = load_component(&lax, &fs, EMPTY_COMPONENT).await.unwrap();
    assert_eq!(o, CacheOutcome::Compiled);
    let (_, o) = load_component(&h, &fs, EMPTY_COMPONENT).await.unwrap();
    assert_eq!(o, CacheOutcome::Compiled, "the lax artifact was used");
}

/// 04 M14, T4.9: an artifact from another build (another module-version
/// string), even under our key, is refused by wasmtime and replaced. The
/// second tag is the one every artifact had before DEC-29 renamed the
/// binary, and the third an artifact from wasmtime 48.0.11, before the
/// RUSTSEC-2026-0691 to -0693 upgrade: such a cache is compiled again once,
/// never loaded.
#[tokio::test]
async fn m14_artifact_from_another_build_is_refused() {
    let h = host();
    for tag in [
        "wasmtime-0.0.0+camilla-x".to_owned(),
        format!("wasmtime-{WASMTIME_VERSION}+site-editor-{EDITOR_VERSION}"),
        format!("wasmtime-48.0.11+camilla-{EDITOR_VERSION}"),
    ] {
        let mut other = posture_config().unwrap();
        other
            .module_version(ModuleVersionStrategy::Custom(tag.clone()))
            .unwrap();
        let other = HostEngine::from_config(&other).unwrap();
        let foreign = Component::new(other.engine(), EMPTY_COMPONENT)
            .unwrap()
            .serialize()
            .unwrap();
        let (_dir, fs) = cache_store().await;
        let key = cache_key(&h, EMPTY_COMPONENT).unwrap();
        fs.put(&key, foreign.into(), Precondition::None)
            .await
            .unwrap();
        let (_, o) = load_component(&h, &fs, EMPTY_COMPONENT).await.unwrap();
        assert_eq!(o, CacheOutcome::Compiled, "{tag}");
        let (_, o) = load_component(&h, &fs, EMPTY_COMPONENT).await.unwrap();
        assert_eq!(o, CacheOutcome::Loaded, "the replacement wasn't written");
    }
}

/// A corrupt entry is compiled again and replaced, never trusted.
#[tokio::test]
async fn t4_9_corrupt_entry_is_replaced() {
    let h = host();
    let (_dir, fs) = cache_store().await;
    let key = cache_key(&h, EMPTY_COMPONENT).unwrap();
    fs.put(&key, b"not an artifact".to_vec().into(), Precondition::None)
        .await
        .unwrap();
    let (_, o) = load_component(&h, &fs, EMPTY_COMPONENT).await.unwrap();
    assert_eq!(o, CacheOutcome::Compiled);
}

/// 04 M9: a Store holds at most `MAX_MEMORIES` linear memories and
/// `MAX_INSTANCES` instances, so the 256 MiB cap per memory bounds the
/// whole Store.
#[test]
fn m9_store_counts_are_capped() {
    use module_host::limiter::{Limiter, MAX_INSTANCES, MAX_MEMORIES};
    // `(module (memory 1))` and `(module)`.
    const ONE_MEMORY: &[u8] = &[
        0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x05, 0x03, 0x01, 0x00, 0x01,
    ];
    const EMPTY: &[u8] = &[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
    let h = HostEngine::new().unwrap();
    let with_memory = Module::new(h.engine(), ONE_MEMORY).unwrap();
    let mut store = Store::new(h.engine(), Limiter::new());
    store.limiter(|l| l);
    for _ in 0..MAX_MEMORIES {
        Instance::new(&mut store, &with_memory, &[]).unwrap();
    }
    assert!(Instance::new(&mut store, &with_memory, &[]).is_err());

    let empty = Module::new(h.engine(), EMPTY).unwrap();
    let mut store = Store::new(h.engine(), Limiter::new());
    store.limiter(|l| l);
    for _ in 0..MAX_INSTANCES {
        Instance::new(&mut store, &empty, &[]).unwrap();
    }
    assert!(Instance::new(&mut store, &empty, &[]).is_err());
}

/// One level of the nested-Store stack test: a fresh Store with the
/// standard limiter runs `run(n)`, which recurses `n` times and then calls
/// `h.next`; below `last`, `next` runs the next level in another Store,
/// the way a module's `parent.*` call does (01 §4.4).
fn stack_level(
    engine: &wasmtime::Engine,
    module: &Module,
    level: usize,
    last: usize,
    n: i32,
    deepest: i32,
    reached: &std::sync::Arc<std::sync::atomic::AtomicUsize>,
) -> wasmtime::Result<()> {
    use module_host::limiter::Limiter;
    reached.fetch_max(level, std::sync::atomic::Ordering::SeqCst);
    let mut store = Store::new(engine, Limiter::new());
    store.limiter(|l| l);
    store.set_epoch_deadline(600_000);
    let mut linker = wasmtime::Linker::new(engine);
    let (e, m, r) = (engine.clone(), module.clone(), reached.clone());
    linker.func_wrap(
        "h",
        "next",
        move |_: wasmtime::Caller<'_, Limiter>| -> wasmtime::Result<()> {
            if level < last {
                stack_level(&e, &m, level + 1, last, n, deepest, &r)
            } else {
                Ok(())
            }
        },
    )?;
    let instance = linker.instantiate(&mut store, module)?;
    let run = instance.get_typed_func::<i32, ()>(&mut store, "run")?;
    run.call(&mut store, if level == last { deepest } else { n })
}

/// 04 M9 (phase 07 security review 2, low 4): a full chain, 8 module
/// Stores plus render-core's, each recursing to 90% of `max_wasm_stack`,
/// with a stack overflow in the last, traps on a call-pool worker instead
/// of overflowing the native stack. That needs about 4.2 MiB, more than a
/// default 2 MiB thread holds, so without the worker's stack size the
/// test process aborts.
#[test]
fn m9_full_chain_of_deep_stacks_traps_on_a_pool_worker() {
    use module_host::limits::MAX_CHAIN_DEPTH;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    // (module
    //   (import "h" "next" (func))
    //   (func (export "run") (param i32)
    //     (if (i32.eqz (local.get 0))
    //       (then (call 0))
    //       (else (call 1 (i32.sub (local.get 0) (i32.const 1)))))))
    const RECURSE: &[u8] = &[
        0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, // header
        0x01, 0x08, 0x02, 0x60, 0x01, 0x7f, 0x00, 0x60, 0x00, 0x00, // types
        0x02, 0x0a, 0x01, 0x01, 0x68, 0x04, 0x6e, 0x65, 0x78, 0x74, 0x00, 0x01, // import
        0x03, 0x02, 0x01, 0x00, // functions
        0x07, 0x07, 0x01, 0x03, 0x72, 0x75, 0x6e, 0x00, 0x01, // export
        0x0a, 0x14, 0x01, 0x12, 0x00, 0x20, 0x00, 0x45, 0x04, 0x40, 0x10, 0x00, 0x05, 0x20, 0x00,
        0x41, 0x01, 0x6b, 0x10, 0x01, 0x0b, 0x0b, // code
    ];
    let h = HostEngine::new().unwrap();
    let module = Module::new(h.engine(), RECURSE).unwrap();
    let none = Arc::new(AtomicUsize::new(0));
    // The deepest recursion one Store allows, found by bisection.
    let fits = |n: i32| stack_level(h.engine(), &module, 0, 0, 0, n, &none).is_ok();
    let (mut lo, mut hi) = (0i32, 1 << 24);
    assert!(fits(lo) && !fits(hi));
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if fits(mid) { lo = mid } else { hi = mid }
    }
    let n = lo / 10 * 9;
    assert!(n > 1000, "{lo}");

    let pool = CallPool::with_workers(1).unwrap();
    let reached = Arc::new(AtomicUsize::new(0));
    let (h2, m2, r2) = (h.clone(), module.clone(), reached.clone());
    let out = pool
        .submit(move || {
            stack_level(h2.engine(), &m2, 0, MAX_CHAIN_DEPTH, n, i32::MAX, &r2)
                .map_err(|e| e.downcast_ref::<Trap>().copied())
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(out, Err(Some(Trap::StackOverflow)));
    // Every Store got its own stack budget: the overflow came from the last.
    assert_eq!(reached.load(Ordering::SeqCst), MAX_CHAIN_DEPTH);
}

/// 04 M14: every wasm feature flag is either enabled on purpose, in
/// `UNUSED_PROPOSALS`, or core Wasm that wasmtime always has; a flag a
/// wasmtime upgrade adds fails here until someone classifies it.
#[test]
fn m14_every_feature_flag_is_classified() {
    let dbg = format!("{:?}", posture_config().unwrap());
    let on = [
        "SIMD",
        "RELAXED_SIMD",
        "BULK_MEMORY",
        "MULTI_VALUE",
        "REFERENCE_TYPES",
        "COMPONENT_MODEL",
    ];
    // Wasm 1.0 and 2.0 core features, always on.
    let core = [
        "MUTABLE_GLOBAL",
        "SATURATING_FLOAT_TO_INT",
        "SIGN_EXTENSION",
        "FLOATS",
    ];
    let unused: Vec<&str> = UNUSED_PROPOSALS.iter_names().map(|(n, _)| n).collect();
    let mut unclassified = Vec::new();
    for (name, _) in wasmtime::WasmFeatures::all().iter_names() {
        let state = if dbg.contains(&format!("wasm_{}: true", name.to_lowercase())) {
            "on"
        } else {
            "off"
        };
        let ok = match state {
            "on" => on.contains(&name) || core.contains(&name),
            _ => unused.contains(&name),
        };
        if !ok {
            unclassified.push(format!("{name} ({state})"));
        }
    }
    assert!(unclassified.is_empty(), "unclassified: {unclassified:?}");
}

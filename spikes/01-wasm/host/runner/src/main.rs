//! Phase 01 spike host for S04 (forwarding across Stores, 01 §3.5, §4.4) and
//! S15 (`.cwasm` cache, 01 §2.2, 04 T4.9). Throwaway code.
//!
//! Run from `spikes/01-wasm/host` after `./build-guests.sh`:
//!   cargo run --locked --release -p runner -- s04
//!   cargo run --locked --release -p runner -- s04-bench
//!   cargo run --locked --release -p runner -- s15 [component.wasm ...]

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wasmtime::component::{Component, Linker};
use wasmtime::{
    Config, Engine, ModuleVersionStrategy, Result, Store, StoreContextMut, StoreLimits,
    StoreLimitsBuilder, Trap, format_err,
};

mod bind_rc {
    wasmtime::component::bindgen!({ path: "../wit", world: "rc" });
}
mod bind_mod {
    wasmtime::component::bindgen!({ path: "../wit", world: "module" });
}

/// 01 §4.4 rule 4: chain depth is at most 8.
const MAX_DEPTH: usize = 8;
/// 01 §4.3: 256 MiB per linear memory.
const MEMORY_LIMIT: usize = 256 << 20;
/// Epoch tick; deadlines below are in ticks, so 1 tick = 1 ms.
const TICK: Duration = Duration::from_millis(1);
/// 01 §4.3: `limits.deadline-ms` default.
const DEADLINE_MS: u64 = 2000;

fn components_dir() -> PathBuf {
    std::env::var_os("SPIKE_COMPONENTS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/components"))
}

/// The engine posture from 04 M14 / .claude/rules/module-host-wasm.md.
fn posture() -> Config {
    let mut c = Config::new();
    c.strategy(wasmtime::Strategy::Cranelift);
    c.wasm_component_model(true);
    c.epoch_interruption(true);
    c.cranelift_nan_canonicalization(true);
    c.relaxed_simd_deterministic(true);
    c
}

fn limits() -> StoreLimits {
    StoreLimitsBuilder::new().memory_size(MEMORY_LIMIT).build()
}

// ---------------------------------------------------------------- S04 types

/// render-core's Store state.
struct RcState {
    limits: StoreLimits,
}

/// render-core's own Store plus its typed exports. One per build.
struct RcNode {
    store: Store<RcState>,
    rc: bind_rc::Rc,
}

/// A module instance's Store state. It owns its parent's Store (01 §4.4 rule
/// 2) and shares render-core's Store and the host call stack.
struct ModState {
    name: String,
    limits: StoreLimits,
    rc: Arc<Mutex<RcNode>>,
    parent: Option<Box<ModNode>>,
    stack: Arc<Mutex<Vec<String>>>,
    /// Only for experiment (d): the host re-enters this module's own instance.
    reenter_self: Option<Arc<bind_mod::Module>>,
}

struct ModNode {
    name: String,
    store: Store<ModState>,
    m: Arc<bind_mod::Module>,
}

// Compile-time check: the host state, and so every Store, is `Send`.
const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<Store<ModState>>();
    assert_send::<Store<RcState>>();
    assert_send::<Arc<Mutex<RcNode>>>();
    assert_send::<ModNode>();
};

fn new_rc(engine: &Engine, comp: &Component, limits: StoreLimits) -> Result<Arc<Mutex<RcNode>>> {
    let mut store = Store::new(engine, RcState { limits });
    store.limiter(|s| &mut s.limits);
    store.set_epoch_deadline(u64::MAX / 2);
    // rc imports nothing: an empty linker.
    let linker: Linker<RcState> = Linker::new(engine);
    let rc = bind_rc::Rc::instantiate(&mut store, comp, &linker)?;
    rc.spike_s04_snapshot().call_load(&mut store, "snap-1")?;
    Ok(Arc::new(Mutex::new(RcNode { store, rc })))
}

fn lock<T>(m: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>> {
    m.lock().map_err(|_| format_err!("mutex poisoned"))
}

/// Links the module world's imports: `content` forwards into rc's Store,
/// `parent` forwards into the parent's Store (01 §3.5, §4.4 rule 2).
fn module_linker(engine: &Engine) -> Result<Linker<ModState>> {
    let mut l: Linker<ModState> = Linker::new(engine);
    l.instance("spike:s04/content@0.1.0")?.func_wrap(
        "markdown",
        |mut cx: StoreContextMut<'_, ModState>, (src,): (String,)| {
            let st = cx.data_mut();
            let name = st.name.clone();
            let rc = Arc::clone(&st.rc);
            let mut guard = lock(&rc)?;
            let node = &mut *guard;
            // enter-call / exit-call bracket (01 §3.5).
            node.rc
                .spike_s04_snapshot()
                .call_enter_call(&mut node.store, &name)?;
            let out = node
                .rc
                .spike_s04_content()
                .call_markdown(&mut node.store, &src)
                .map_err(|e| e.context(format!("render-core trapped in a call from `{name}`")))?;
            node.rc
                .spike_s04_snapshot()
                .call_exit_call(&mut node.store)?;
            Ok((out,))
        },
    )?;
    l.instance("spike:s04/parent@0.1.0")?.func_wrap(
        "render",
        |mut cx: StoreContextMut<'_, ModState>, (input, depth): (String, u32)| {
            if let Some(me) = cx.data_mut().reenter_self.take() {
                // Experiment (d): deliberately call back into the caller's own
                // instance, which is still on the stack.
                let r = me
                    .spike_s04_renderer()
                    .call_render(&mut cx, "reentered", depth);
                return r
                    .map(|v| (v,))
                    .map_err(|e| e.context("host re-entered the calling instance"));
            }
            let st = cx.data_mut();
            let stack = Arc::clone(&st.stack);
            let Some(p) = st.parent.as_mut() else {
                return Ok((Err("E-NO-PARENT".to_string()),));
            };
            {
                let mut s = lock(&stack)?;
                if s.len() >= MAX_DEPTH {
                    return Ok((Err(format!(
                        "E-DEPTH: calling `{}` from [{}] would exceed depth {MAX_DEPTH}",
                        p.name,
                        s.join(" > ")
                    )),));
                }
                s.push(p.name.clone());
            }
            let r =
                p.m.spike_s04_renderer()
                    .call_render(&mut p.store, &input, depth);
            lock(&stack)?.pop();
            let name = p.name.clone();
            let v = r.map_err(|e| e.context(format!("parent module `{name}` failed")))?;
            Ok((v,))
        },
    )?;
    Ok(l)
}

struct Fixture {
    engine: Engine,
    linker: Linker<ModState>,
    rc_comp: Component,
    child: Component,
    parent: Component,
}

impl Fixture {
    fn new() -> Result<Self> {
        let engine = Engine::new(&posture())?;
        // Epoch ticker: 1 tick per ms for the whole process.
        let e = engine.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(TICK);
                e.increment_epoch();
            }
        });
        let dir = components_dir();
        let load = |n: &str| Component::from_file(&engine, dir.join(format!("{n}.wasm")));
        Ok(Self {
            linker: module_linker(&engine)?,
            rc_comp: load("rc")?,
            child: load("child")?,
            parent: load("parent")?,
            engine,
        })
    }

    fn rc(&self) -> Result<Arc<Mutex<RcNode>>> {
        new_rc(&self.engine, &self.rc_comp, limits())
    }

    /// Builds `child` plus `n - 1` parents, each in its own Store. The last
    /// one is the root (its `parent` import is the error stub).
    fn chain(&self, n: usize, rc: &Arc<Mutex<RcNode>>) -> Result<ModNode> {
        let stack = Arc::new(Mutex::new(Vec::new()));
        let mut up: Option<Box<ModNode>> = None;
        for i in (0..n).rev() {
            let (name, comp) = if i == 0 {
                ("child".to_string(), &self.child)
            } else {
                (format!("parent-{i}"), &self.parent)
            };
            let mut store = Store::new(
                &self.engine,
                ModState {
                    name: name.clone(),
                    limits: limits(),
                    rc: Arc::clone(rc),
                    parent: up.take(),
                    stack: Arc::clone(&stack),
                    reenter_self: None,
                },
            );
            store.limiter(|s| &mut s.limits);
            store.set_epoch_deadline(u64::MAX / 2);
            let m = bind_mod::Module::instantiate(&mut store, comp, &self.linker)?;
            up = Some(Box::new(ModNode {
                name,
                store,
                m: Arc::new(m),
            }));
        }
        up.map(|b| *b).ok_or_else(|| format_err!("empty chain"))
    }
}

/// Sets the per-top-level-call deadline on every Store involved (01 §4.3).
fn set_deadlines(node: &mut ModNode, rc: &Arc<Mutex<RcNode>>, ticks: u64) -> Result<()> {
    lock(rc)?.store.set_epoch_deadline(ticks);
    let mut cur = Some(node);
    while let Some(n) = cur {
        n.store.set_epoch_deadline(ticks);
        cur = n.store.data_mut().parent.as_deref_mut();
    }
    Ok(())
}

/// One top-level call: deadline on all Stores, host call stack starts with
/// the top module.
fn top_render(
    node: &mut ModNode,
    rc: &Arc<Mutex<RcNode>>,
    input: &str,
    deadline_ms: u64,
) -> (Result<Result<String, String>>, Duration) {
    if let Err(e) = set_deadlines(node, rc, deadline_ms) {
        return (Err(e), Duration::ZERO);
    }
    let stack = Arc::clone(&node.store.data().stack);
    if let Ok(mut s) = stack.lock() {
        s.clear();
        s.push(node.name.clone());
    }
    let t = Instant::now();
    let r = node
        .m
        .spike_s04_renderer()
        .call_render(&mut node.store, input, 1);
    let el = t.elapsed();
    if let Ok(mut s) = stack.lock() {
        s.clear();
    }
    (r, el)
}

fn describe_err(e: &wasmtime::Error) -> String {
    let chain: Vec<String> = e.chain().map(|c| c.to_string()).collect();
    let trap = e.downcast_ref::<Trap>().map(|t| format!("{t:?}"));
    format!(
        "Trap={} | chain: {}",
        trap.unwrap_or_else(|| "none".into()),
        chain.join(" <- ")
    )
}

fn show(label: &str, r: &Result<Result<String, String>>, el: Duration) {
    let shown = match r {
        Ok(Ok(s)) if s.len() > 400 => format!("Ok(Ok({}... {} bytes))", &s[..200], s.len()),
        Ok(Ok(s)) => format!("Ok(Ok({s}))"),
        Ok(Err(s)) => format!("Ok(Err({s}))"),
        Err(e) => format!("Err({})", describe_err(e)),
    };
    println!("[{label}] {:.1} ms -> {shown}", el.as_secs_f64() * 1e3);
}

fn rc_calls(rc: &Arc<Mutex<RcNode>>) -> String {
    match lock(rc) {
        Ok(mut g) => {
            let node = &mut *g;
            // A fresh deadline for this probe (it is its own top-level call).
            node.store.set_epoch_deadline(DEADLINE_MS);
            match node.rc.spike_s04_snapshot().call_calls(&mut node.store) {
                Ok(n) => format!("Ok({n})"),
                Err(e) => format!("Err({})", describe_err(&e)),
            }
        }
        Err(e) => format!("Err({e})"),
    }
}

fn s04() -> Result<()> {
    let f = Fixture::new()?;
    println!(
        "wasmtime {} ; deadline {DEADLINE_MS} ms ; tick {TICK:?}",
        env!("WASMTIME_FULL_VERSION")
    );
    // How long does the ticker's sleep(1 ms) really take on this machine?
    let t = Instant::now();
    for _ in 0..500 {
        std::thread::sleep(TICK);
    }
    println!(
        "measured sleep({TICK:?}) = {:.3} ms on average",
        t.elapsed().as_secs_f64() * 1e3 / 500.0
    );

    // (a) correct results.
    let rc = f.rc()?;
    let mut c2 = f.chain(2, &rc)?;
    let (r, el) = top_render(&mut c2, &rc, "hello", DEADLINE_MS);
    show("a: child+parent", &r, el);
    let expected = "<child depth=\"1\"><p data-caller=\"child\" data-snap=\"snap-1\">child:hello</p>\
<parent depth=\"2\" root><p data-caller=\"parent-1\" data-snap=\"snap-1\">parent:hello</p></parent></child>";
    println!(
        "[a] matches expected: {}",
        matches!(&r, Ok(Ok(s)) if s == expected)
    );
    println!("[a] rc snapshot.calls() = {}", rc_calls(&rc));
    let (r, el) = top_render(&mut c2, &rc, "again", DEADLINE_MS);
    show("a: second top-level call, same Stores", &r, el);
    println!("[a] rc snapshot.calls() = {}", rc_calls(&rc));

    // (b1) deadline interrupts a loop in rc triggered by a module call.
    let rc = f.rc()?;
    let mut c2 = f.chain(2, &rc)?;
    let (r, el) = top_render(&mut c2, &rc, "@loop", DEADLINE_MS);
    show("b1: loop in rc", &r, el);
    println!(
        "[b1] rc Store afterwards: snapshot.calls() = {}",
        rc_calls(&rc)
    );
    let (r, el) = top_render(&mut c2, &rc, "hello", DEADLINE_MS);
    show("b1: child Store afterwards", &r, el);
    let rc_fresh = f.rc()?;
    let mut c_fresh = f.chain(2, &rc_fresh)?;
    let (r, el) = top_render(&mut c_fresh, &rc_fresh, "hello", DEADLINE_MS);
    show("b1: fresh Stores after dropping both", &r, el);

    // (b2) deadline interrupts a loop in the module itself; rc unaffected.
    let rc = f.rc()?;
    let mut c2 = f.chain(2, &rc)?;
    let (r, el) = top_render(&mut c2, &rc, "@spin", DEADLINE_MS);
    show("b2: loop in child", &r, el);
    println!(
        "[b2] rc Store afterwards: snapshot.calls() = {}",
        rc_calls(&rc)
    );

    // (c) depth 8 works, depth 9 returns an error (not a trap).
    for n in [8usize, 9] {
        let rc = f.rc()?;
        let mut c = f.chain(n, &rc)?;
        let (r, el) = top_render(&mut c, &rc, "x", DEADLINE_MS);
        let nest = match &r {
            Ok(Ok(s)) => s.matches("depth=").count(),
            _ => 0,
        };
        show(&format!("c: chain of {n} modules"), &r, el);
        println!(
            "[c] n={n}: nested renders in output = {nest}; rc calls = {}",
            rc_calls(&rc)
        );
        let (r, el) = top_render(&mut c, &rc, "y", DEADLINE_MS);
        show(
            &format!("c: chain of {n}, second call (Stores still usable?)"),
            &r,
            el,
        );
    }

    // (d) deliberate re-entry into the calling instance.
    let rc = f.rc()?;
    let mut c2 = f.chain(2, &rc)?;
    let me = Arc::clone(&c2.m);
    c2.store.data_mut().reenter_self = Some(me);
    let (r, el) = top_render(&mut c2, &rc, "hello", DEADLINE_MS);
    show("d: host re-enters child from child's parent import", &r, el);
    let (r, el) = top_render(&mut c2, &rc, "hello", DEADLINE_MS);
    show("d: child Store afterwards", &r, el);
    println!(
        "[d] rc Store afterwards: snapshot.calls() = {}",
        rc_calls(&rc)
    );

    // (f) StoreLimits: rc tries to grow past 256 MiB.
    let rc = f.rc()?;
    let mut c2 = f.chain(2, &rc)?;
    let (r, el) = top_render(&mut c2, &rc, "@grow", DEADLINE_MS);
    show("f: rc grows past 256 MiB", &r, el);
    // (f2) the same with trap_on_grow_failure(true).
    let rc = new_rc(
        &f.engine,
        &f.rc_comp,
        StoreLimitsBuilder::new()
            .memory_size(MEMORY_LIMIT)
            .trap_on_grow_failure(true)
            .build(),
    )?;
    let mut c2 = f.chain(2, &rc)?;
    let (r, el) = top_render(&mut c2, &rc, "@grow", DEADLINE_MS);
    show("f2: rc grows past 256 MiB, trap_on_grow_failure", &r, el);
    Ok(())
}

// ------------------------------------------------------------- S04 bench

fn pct(mut v: Vec<f64>) -> (f64, f64) {
    v.sort_by(f64::total_cmp);
    let med = v[v.len() / 2];
    let i95 = ((v.len() as f64 * 0.95).ceil() as usize).clamp(1, v.len()) - 1;
    (med, v[i95])
}

fn s04_bench() -> Result<()> {
    let f = Fixture::new()?;
    let small = "hello *world*".to_string();
    let big = "a".repeat(1 << 20);
    println!(
        "wasmtime {} ; release={} ; per-call µs, median / p95 over batches",
        env!("WASMTIME_FULL_VERSION"),
        !cfg!(debug_assertions)
    );
    println!("| Path | Input | calls/batch | batches | median µs | p95 µs |");
    println!("|---|---|---|---|---|---|");
    for (label, src, n, batches) in [("13 B", &small, 1000u32, 40usize), ("1 MiB", &big, 10, 40)] {
        let rc = f.rc()?;
        let mut c2 = f.chain(2, &rc)?;
        set_deadlines(&mut c2, &rc, u64::MAX / 4)?;
        // Warm-up.
        c2.m.spike_s04_bench().call_run(&mut c2.store, src, n, 0)?;

        let mut direct = Vec::new();
        let mut bracket = Vec::new();
        let mut fwd = Vec::new();
        let mut hop = Vec::new();
        for _ in 0..batches {
            {
                let mut g = lock(&rc)?;
                let node = &mut *g;
                let t = Instant::now();
                for _ in 0..n {
                    let s = node
                        .rc
                        .spike_s04_content()
                        .call_markdown(&mut node.store, src)?;
                    std::hint::black_box(s);
                }
                direct.push(t.elapsed().as_secs_f64() * 1e6 / n as f64);
                let t = Instant::now();
                for _ in 0..n {
                    node.rc
                        .spike_s04_snapshot()
                        .call_enter_call(&mut node.store, "bench")?;
                    let s = node
                        .rc
                        .spike_s04_content()
                        .call_markdown(&mut node.store, src)?;
                    node.rc
                        .spike_s04_snapshot()
                        .call_exit_call(&mut node.store)?;
                    std::hint::black_box(s);
                }
                bracket.push(t.elapsed().as_secs_f64() * 1e6 / n as f64);
            }
            let t = Instant::now();
            c2.m.spike_s04_bench().call_run(&mut c2.store, src, n, 0)?;
            fwd.push(t.elapsed().as_secs_f64() * 1e6 / n as f64);
            let stack = Arc::clone(&c2.store.data().stack);
            lock(&stack)?.push("child".into());
            let t = Instant::now();
            c2.m.spike_s04_bench().call_run(&mut c2.store, src, n, 1)?;
            hop.push(t.elapsed().as_secs_f64() * 1e6 / n as f64);
            lock(&stack)?.clear();
        }
        for (path, v) in [
            ("host -> rc `markdown` (baseline)", direct),
            ("host -> rc enter-call + markdown + exit-call", bracket),
            ("module -> host -> rc (forwarded `content`, bracketed)", fwd),
            (
                "module -> host -> parent Store (`parent.render`, which calls `content` once)",
                hop,
            ),
        ] {
            let (m, p) = pct(v);
            println!("| {path} | {label} | {n} | {batches} | {m:.2} | {p:.2} |");
        }
    }

    // Rule 5 (fresh instance per top-level call): cost of a new Store + instance.
    let pre = f.linker.instantiate_pre(&f.child)?;
    let pre = bind_mod::ModulePre::new(pre)?;
    let rc = f.rc()?;
    let mut v = Vec::new();
    for _ in 0..200 {
        let t = Instant::now();
        let mut store = Store::new(
            &f.engine,
            ModState {
                name: "child".into(),
                limits: limits(),
                rc: Arc::clone(&rc),
                parent: None,
                stack: Arc::new(Mutex::new(Vec::new())),
                reenter_self: None,
            },
        );
        store.limiter(|s| &mut s.limits);
        store.set_epoch_deadline(DEADLINE_MS);
        let m = pre.instantiate(&mut store)?;
        std::hint::black_box(m);
        v.push(t.elapsed().as_secs_f64() * 1e6);
    }
    let (m, p) = pct(v);
    println!("| new Store + instantiate `child` (InstancePre) | - | 1 | 200 | {m:.2} | {p:.2} |");
    Ok(())
}

// ------------------------------------------------------------------- S15

fn compat_hash(engine: &Engine) -> u64 {
    let mut h = DefaultHasher::new();
    engine.precompile_compatibility_hash().hash(&mut h);
    h.finish()
}

fn content_hash(bytes: &[u8]) -> u64 {
    // Spike only: production keys on the module's sha256 (01 §2.2).
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

/// `<content>-wasmtime-<full version>-cfg-<compatibility hash>`.
fn cache_key(engine: &Engine, wasm: &[u8]) -> String {
    format!(
        "{:016x}-wasmtime-{}-cfg-{:016x}",
        content_hash(wasm),
        env!("WASMTIME_FULL_VERSION"),
        compat_hash(engine)
    )
}

fn median_ms(mut f: impl FnMut() -> Result<()>, runs: usize) -> Result<(f64, f64)> {
    let mut v = Vec::with_capacity(runs);
    for _ in 0..runs {
        let t = Instant::now();
        f()?;
        v.push(t.elapsed().as_secs_f64() * 1e3);
    }
    Ok(pct(v))
}

fn try_deser(label: &str, engine: &Engine, bytes: &[u8]) {
    // SAFETY: spike experiment. The bytes are either our own serialize()
    // output or a deliberately modified copy that is never instantiated.
    let r = unsafe { Component::deserialize(engine, bytes) };
    match r {
        Ok(_) => println!("[{label}] deserialize -> Ok"),
        Err(e) => println!("[{label}] deserialize -> Err: {}", describe_err(&e)),
    }
}

fn engine_with(f: impl FnOnce(&mut Config) -> Result<()>) -> Result<Engine> {
    let mut c = posture();
    f(&mut c)?;
    Engine::new(&c)
}

fn s15(paths: &[PathBuf]) -> Result<()> {
    let engine = Engine::new(&posture())?;
    let cache_dir = PathBuf::from("target/cwasm-cache");
    std::fs::create_dir_all(&cache_dir)?;
    println!(
        "wasmtime {} ; compat hash {:016x} ; available_parallelism {:?}",
        env!("WASMTIME_FULL_VERSION"),
        compat_hash(&engine),
        std::thread::available_parallelism().map(|n| n.get())
    );

    // 1. Start-up: compile from .wasm vs deserialize from .cwasm.
    println!(
        "| Component | .wasm bytes | .cwasm bytes | compile median / p95 ms | deserialize (bytes) median / p95 ms | deserialize_file median / p95 ms | speed-up (file) |"
    );
    println!("|---|---|---|---|---|---|---|");
    for p in paths {
        let wasm = std::fs::read(p)?;
        let (cm, cp) = median_ms(|| Component::from_binary(&engine, &wasm).map(drop), 5)?;
        let comp = Component::from_binary(&engine, &wasm)?;
        let cwasm = comp.serialize()?;
        let key = cache_key(&engine, &wasm);
        let file = cache_dir.join(format!("{key}.cwasm"));
        std::fs::write(&file, &cwasm)?;
        let (dm, dp) = median_ms(
            || {
                // SAFETY: `cwasm` is this process's own serialize() output.
                unsafe { Component::deserialize(&engine, &cwasm) }.map(drop)
            },
            20,
        )?;
        let (fm, fp) = median_ms(
            || {
                // SAFETY: the file is our own cache entry, written above and
                // not modified while the Component lives.
                unsafe { Component::deserialize_file(&engine, &file) }.map(drop)
            },
            20,
        )?;
        let name = p
            .file_name()
            .map(|s| s.to_string_lossy())
            .unwrap_or_default();
        println!(
            "| {name} | {} | {} | {cm:.1} / {cp:.1} | {dm:.2} / {dp:.2} | {fm:.2} / {fp:.2} | {:.0}x |",
            wasm.len(),
            cwasm.len(),
            cm / fm
        );
        // The deserialized component works: instantiate and call it (rc world).
        // SAFETY: own cache entry, as above.
        let c2 = unsafe { Component::deserialize_file(&engine, &file) }?;
        let mut store = Store::new(&engine, RcState { limits: limits() });
        store.limiter(|s| &mut s.limits);
        store.set_epoch_deadline(u64::MAX / 2);
        let linker: Linker<RcState> = Linker::new(&engine);
        let rc = bind_rc::Rc::instantiate(&mut store, &c2, &linker)?;
        let out = rc
            .spike_s04_content()
            .call_markdown(&mut store, "a,b;c d")?;
        println!(
            "[{name}] cache key {key}; call after deserialize_file -> {} bytes",
            out.len()
        );
        // Is serialize() byte-identical across compiles?
        let again = Component::from_binary(&engine, &wasm)?.serialize()?;
        println!(
            "[{name}] serialize() identical across two compiles: {}",
            again == cwasm
        );
        println!(
            "[{name}] detect_precompiled(.wasm) = {:?}, detect_precompiled(.cwasm) = {:?}",
            Engine::detect_precompiled(&wasm),
            Engine::detect_precompiled(&cwasm)
        );
    }

    // 2. Compatibility checks, using the small rc component.
    let rc_wasm = std::fs::read(components_dir().join("rc.wasm"))?;
    let cwasm = Component::from_binary(&engine, &rc_wasm)?.serialize()?;

    let same = Engine::new(&posture())?;
    println!(
        "[cfg same] hash {:016x} equal: {}",
        compat_hash(&same),
        compat_hash(&same) == compat_hash(&engine)
    );
    try_deser("cfg same", &same, &cwasm);

    let variants: Vec<(&str, Engine)> = vec![
        (
            "nan canonicalization off",
            engine_with(|c| {
                c.cranelift_nan_canonicalization(false);
                Ok(())
            })?,
        ),
        (
            "epoch interruption off",
            engine_with(|c| {
                c.epoch_interruption(false);
                Ok(())
            })?,
        ),
        (
            "opt level none",
            engine_with(|c| {
                c.cranelift_opt_level(wasmtime::OptLevel::None);
                Ok(())
            })?,
        ),
        (
            "relaxed simd deterministic off",
            engine_with(|c| {
                c.relaxed_simd_deterministic(false);
                Ok(())
            })?,
        ),
    ];
    for (label, e) in &variants {
        println!(
            "[cfg {label}] hash {:016x} differs: {}",
            compat_hash(e),
            compat_hash(e) != compat_hash(&engine)
        );
        try_deser(&format!("cfg {label}"), e, &cwasm);
    }

    // Reverse direction: artifacts from a weaker Config, loaded by the posture engine.
    for (label, e) in &variants {
        let weaker = Component::from_binary(e, &rc_wasm)?.serialize()?;
        try_deser(
            &format!("artifact from '{label}' engine, posture engine"),
            &engine,
            &weaker,
        );
    }

    // 3. Version strings. Default strategy embeds the *major* version only.
    for v in ["50", "51", "51.0.0", "52"] {
        let e = engine_with(|c| {
            c.module_version(ModuleVersionStrategy::Custom(v.into()))?;
            Ok(())
        })?;
        let bytes = Component::from_binary(&e, &rc_wasm)?.serialize()?;
        try_deser(
            &format!("artifact tagged '{v}', default engine"),
            &engine,
            &bytes,
        );
    }
    let none = engine_with(|c| {
        c.module_version(ModuleVersionStrategy::None)?;
        Ok(())
    })?;
    let tagged50 = Component::from_binary(
        &engine_with(|c| {
            c.module_version(ModuleVersionStrategy::Custom("50".into()))?;
            Ok(())
        })?,
        &rc_wasm,
    )?
    .serialize()?;
    try_deser(
        "artifact tagged '50', engine with ModuleVersionStrategy::None",
        &none,
        &tagged50,
    );

    // 4. Tampering: is the artifact integrity-checked? (never instantiated)
    for frac in [0.25f64, 0.5, 0.75] {
        let mut t = cwasm.clone();
        let i = (t.len() as f64 * frac) as usize;
        t[i] ^= 0xff;
        try_deser(
            &format!("tamper: flip byte {i} of {}", cwasm.len()),
            &engine,
            &t,
        );
    }
    let text = find_section(&cwasm, b".text");
    if let Some((off, len)) = text {
        let mut t = cwasm.clone();
        let i = off + len / 2;
        t[i] ^= 0xff;
        try_deser(
            &format!("tamper: flip byte {i} inside .text ({off}+{len})"),
            &engine,
            &t,
        );
    }
    try_deser("truncated to half", &engine, &cwasm[..cwasm.len() / 2]);
    try_deser("raw .wasm passed as .cwasm", &engine, &rc_wasm);
    Ok(())
}

/// Minimal ELF64 little-endian section lookup, for the tamper test only.
fn find_section(elf: &[u8], want: &[u8]) -> Option<(usize, usize)> {
    let rd16 = |o: usize| {
        elf.get(o..o + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
    };
    let rd32 = |o: usize| {
        elf.get(o..o + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    let rd64 = |o: usize| {
        elf.get(o..o + 8)
            .map(|b| u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as usize)
    };
    let shoff = rd64(0x28)?;
    let shentsize = rd16(0x3a)?;
    let shnum = rd16(0x3c)?;
    let shstrndx = rd16(0x3e)?;
    let strtab = rd64(shoff + shstrndx * shentsize + 0x18)?;
    for i in 0..shnum {
        let sh = shoff + i * shentsize;
        let name_off = strtab + rd32(sh)?;
        let name = elf.get(name_off..)?.split(|b| *b == 0).next()?;
        if name == want {
            return Some((rd64(sh + 0x18)?, rd64(sh + 0x20)?));
        }
    }
    None
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("s04") => s04(),
        Some("s04-bench") => s04_bench(),
        Some("s15") => {
            let paths: Vec<PathBuf> = if args.len() > 1 {
                args[1..].iter().map(PathBuf::from).collect()
            } else {
                ["rc.wasm", "bulk.wasm"]
                    .iter()
                    .map(|n| components_dir().join(n))
                    .collect()
            };
            s15(&paths)
        }
        _ => {
            eprintln!("usage: spike s04 | s04-bench | s15 [component.wasm ...]");
            let _ = Path::new(".");
            Ok(())
        }
    }
}

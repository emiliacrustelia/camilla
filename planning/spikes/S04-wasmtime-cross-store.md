# S04 · wasmtime: forwarding module imports across Stores

Phase: 01 · Date: 2026-12-12 · Verdict: confirmed with changes

## Question

01 §3.5, "Module imports" row: "`module-host` links each import to a forwarding function that calls the matching export of the render-core instance, which lives in its own Store (**spike**, shared with §4.4 rule 2)".

01 §4.4 rule 2: "`parent.*` runs in a **different instance**: the parent's own Store, held in the child's host state (spike: confirm with wasmtime; …)".

01 §4.4 rule 4: "Depth is bounded by the chain (≤ 8). The host keeps a call stack and returns an error rather than trapping, so `Trap::CannotEnterComponent` can't occur by design."

01 §4.3: an epoch deadline and `StoreLimits` on the module's Store **and** on render-core's Store.

## Why it matters

- Phase 07 (module host) builds exactly this wiring: every module import reaches render-core through forwarding functions, and `parent` delegation (M5, M6, DEC-9) goes through the host.
- 04 M9 (budgets) and 01 §4.3 (one budget, both hosts) depend on deadlines and memory limits working across the Store boundary.
- If forwarding failed, the server design in 01 §3.5 would need another shape (static composition with wac, or native render-core), which DEC-14 D1 rules out.

## Setup

| Item | Value |
|---|---|
| Machine | Apple M2 Max, 12 cores, macOS 26.7.3 (Darwin 25.6.0) |
| Rust | 1.100.1 (root `rust-toolchain.toml`), target `wasm32-unknown-unknown` for guests |
| wasmtime | 51.0.1, `default-features = false`, features `cranelift`, `runtime`, `std`, `component-model`, `parallel-compilation` (sync API only, no `async`) |
| wit-bindgen | 0.64.1 (guests) |
| wasm-tools | 1.264.0 (`component new`, `validate`, `component wit`) |
| Engine `Config` | Cranelift, component model, epoch interruption, NaN canonicalization, deterministic relaxed SIMD (04 M14) |
| Code | `spikes/01-wasm/host/` (own Cargo workspace and `Cargo.lock`) |

Code layout:

| Path | What it is |
|---|---|
| `wit/s04.wit` | Package `spike:s04@0.1.0`. World `rc` exports `content` (`markdown: func(string) -> string`) and `snapshot` (`load`, `enter-call`, `exit-call`, `calls`), imports nothing. World `module` imports `content` and `parent`, exports `renderer` (`render: func(string, u32) -> result<string, string>`) and a spike-only `bench`. |
| `guests/rc` | render-core stand-in. Holds the snapshot and a caller stack in instance state. Inputs ending in `@loop` spin forever; `@grow` allocates 300 MiB. |
| `guests/child`, `guests/parent` | Module guests. Each calls `content.markdown`, then `parent.render`, and nests the parent's output. `E-NO-PARENT` from the host stub marks the root. `@spin` loops in the module itself. |
| `runner` | The host (`spike` binary). One Store for rc, one Store per module instance. |
| `build-guests.sh` | Builds the guests and wraps them with `wasm-tools component new`. |

No WASI is linked anywhere. `wasm-tools component wit` shows `rc` with only exports, and `child`/`parent` with only `spike:s04/content` and `spike:s04/parent` imports.

How the host holds the Stores:

- `RcNode { store: Store<RcState>, rc: bindings }` sits in an `Arc<Mutex<RcNode>>`, shared by every module Store in the build.
- `ModState` (a module Store's data) owns `parent: Option<Box<ModNode>>`, so a child's Store owns its parent's Store, which owns its own parent, and so on. It also holds the shared `Arc<Mutex<RcNode>>` and the host call stack, `Arc<Mutex<Vec<String>>>`.
- Imports are linked with `Linker::instance(..).func_wrap(..)`. The closure gets `StoreContextMut<ModState>`, takes the parent's `ModNode` (or locks `RcNode`) out of the data, and calls the typed export with `&mut other.store`.
- A compile-time assertion shows `Store<ModState>`, `Store<RcState>`, `Arc<Mutex<RcNode>>` and `ModNode` are all `Send`.
- An epoch ticker thread calls `engine.increment_epoch()` after every `sleep(1 ms)`. Each top-level call sets `set_epoch_deadline(2000)` on every Store in the chain **and** on rc's Store.
- Every Store gets `StoreLimitsBuilder::new().memory_size(256 MiB)` through `store.limiter(..)`.

## Method

1. Build the guests and the host:

   ```sh
   cd spikes/01-wasm/host
   PATH="$HOME/.cargo/bin:$PATH" ./build-guests.sh
   PATH="$HOME/.cargo/bin:$PATH" cargo build --locked --release -p runner
   ```

2. Run the functional experiments (a)–(d) and the memory check (f):

   ```sh
   PATH="$HOME/.cargo/bin:$PATH" cargo run --locked --release -q -p runner -- s04
   ```

   - (a) chain `child` → `parent-1`, input `hello`; compare with the expected string; call again with the same Stores.
   - (b1) input `@loop`: the child's `content` call makes rc spin. Then probe rc's Store, the child's Store, and fresh Stores.
   - (b2) input `@spin`: the child itself spins. Then probe rc's Store with a fresh deadline.
   - (c) chains of 8 and 9 module instances (`child` plus 7 or 8 `parent` instances, each in its own Store). The host refuses a `parent` call when its stack already holds 8 names and returns `Err("E-DEPTH: …")` as the WIT `result` error.
   - (d) the child's `parent` import is rewired to call the child's **own** `renderer.render` on the child's own Store, while the child is still on the stack.
   - (f) input `@grow` with the default `StoreLimits`; (f2) the same with `trap_on_grow_failure(true)`.

3. Run the overhead benchmark three times:

   ```sh
   for i in 1 2 3; do PATH="$HOME/.cargo/bin:$PATH" cargo run --locked --release -q -p runner -- s04-bench; done
   ```

   Each row is 40 batches. Small input: 1,000 calls per batch, 13 bytes (`hello *world*`). Large input: 10 calls per batch, 1 MiB (`a` × 1,048,576). The per-call time is the batch time divided by the calls. The table reports median and p95 over the 40 batches. The module-side rows use the spike-only `bench.run`, which makes the calls in a loop inside the guest.

## Results

### Functional (output of `spike s04`, trimmed)

```text
wasmtime 51.0.1 ; deadline 2000 ms ; tick 1ms
measured sleep(1ms) = 1.253 ms on average
[a: child+parent] 0.1 ms -> Ok(Ok(<child depth="1"><p data-caller="child" data-snap="snap-1">child:hello</p><parent depth="2" root><p data-caller="parent-1" data-snap="snap-1">parent:hello</p></parent></child>))
[a] matches expected: true
[a] rc snapshot.calls() = Ok(2)
[a: second top-level call, same Stores] 0.0 ms -> Ok(Ok(<child depth="1">…child:again…parent:again…</child>))
[a] rc snapshot.calls() = Ok(4)
[b1: loop in rc] 2508.0 ms -> Err(Trap=Interrupt | chain: render-core trapped in a call from `child` <- error while executing at wasm backtrace:
    0:    0x5e0 - rc_guest.wasm!spike:s04/content@0.1.0#markdown <- wasm trap: interrupt)
[b1] rc Store afterwards: snapshot.calls() = Err(Trap=CannotEnterComponent | chain: wasm trap: cannot enter component instance)
[b1: child Store afterwards] 0.0 ms -> Err(Trap=CannotEnterComponent | chain: wasm trap: cannot enter component instance)
[b1: fresh Stores after dropping both] 0.0 ms -> Ok(Ok(<child depth="1">…</child>))
[b2: loop in child] 2510.8 ms -> Err(Trap=Interrupt | chain: error while executing at wasm backtrace:
    0:    0x3f6 - child_guest.wasm!spike:s04/renderer@0.1.0#render <- wasm trap: interrupt)
[b2] rc Store afterwards: snapshot.calls() = Ok(0)
[c: chain of 8 modules] 0.1 ms -> Ok(Ok(<child depth="1">…<parent depth="2">…<parent depth="3">… 671 bytes))
[c] n=8: nested renders in output = 8; rc calls = Ok(8)
[c: chain of 8, second call (Stores still usable?)] 0.0 ms -> Ok(Ok(…))
[c: chain of 9 modules] 0.0 ms -> Ok(Err(E-DEPTH: calling `parent-8` from [child > parent-1 > parent-2 > parent-3 > parent-4 > parent-5 > parent-6 > parent-7] would exceed depth 8))
[c] n=9: nested renders in output = 0; rc calls = Ok(8)
[c: chain of 9, second call (Stores still usable?)] 0.0 ms -> Ok(Err(E-DEPTH: …))
[d: host re-enters child from child's parent import] 0.0 ms -> Ok(Ok(<child depth="1"><p data-caller="child" …>child:hello</p><child depth="2"><p data-caller="child" …>child:reentered</p><parent depth="3" root>…</parent></child></child>))
[d: child Store afterwards] 0.0 ms -> Ok(Ok(…))
[d] rc Store afterwards: snapshot.calls() = Ok(5)
[f: rc grows past 256 MiB] 0.1 ms -> Err(Trap=UnreachableCodeReached | chain: render-core trapped in a call from `child` <- … rust_oom … handle_alloc_error … spike:s04/content@0.1.0#markdown <- wasm trap: wasm `unreachable` instruction executed)
[f2: rc grows past 256 MiB, trap_on_grow_failure] 0.0 ms -> Err(Trap=none | chain: render-core trapped in a call from `child` <- … dlmalloc … spike:s04/content@0.1.0#markdown <- forcing trap when growing memory to 315817984 bytes)
```

| Test | Expected (design) | Observed |
|---|---|---|
| (a) results | Correct HTML; rc state visible across Stores | Exact match. rc's `snapshot` state (`snap-1`) and the `enter-call` caller name reach every forwarded call. rc's call counter persists across two top-level calls (2, then 4). |
| (b1) loop in rc, triggered by a module call | Deadline interrupts render-core | `Trap::Interrupt` in rc after 2,508 ms. The forwarding function returns the error, so the child traps too. The top-level call gets `Err` whose chain names the calling module (the host's context) and rc's wasm frame. |
| (b1) afterwards | — | **Both** rc's Store and the child's Store are poisoned: every later call returns `Trap::CannotEnterComponent`. Fresh Stores work. |
| (b2) loop in the module | Deadline interrupts the module | `Trap::Interrupt` after 2,511 ms. rc's Store is not poisoned (`calls()` = `Ok(0)` once given a fresh deadline). |
| (c) depth 8 | Works | `Ok`, 8 nested renders, 8 rc calls, 8 Stores. |
| (c) depth 9 | Error, not a trap | `Ok(Err("E-DEPTH: …"))` through the WIT `result`. No trap. The Stores stay usable (second call gives the same error). |
| (d) no `CannotEnterComponent` | Can't occur by design | Never seen in (a), (c). Deliberate re-entry into the calling instance **does not trap** in wasmtime 51: the call runs and returns nested output. `CannotEnterComponent` only appeared after a trap (b1). |
| (f) memory | `StoreLimits` caps growth | Growth past 256 MiB is refused. By default the guest sees a failed `memory.grow`, Rust aborts, and the trap is `UnreachableCodeReached`. With `trap_on_grow_failure(true)` the error is "forcing trap when growing memory to 315817984 bytes", which is not a `Trap` variant (`downcast_ref::<Trap>()` is `None`). |
| Deadline accuracy | 2,000 ms | 2,508–2,553 ms over three runs. `sleep(1 ms)` takes 1.253 ms on average on this machine, so 2,000 ticks take about 2.5 s. |

Why (d) and (b1) behave this way, from the wasmtime 51.0.1 source (`~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/wasmtime-51.0.1/`):

- `src/runtime/func.rs` lines 1473–1477: before entering wasm, the host checks `store.0.may_enter()` and otherwise returns `Trap::CannotEnterComponent`. The comment there says a Store with components is poisoned once anything in it traps.
- `src/runtime/component/store.rs` lines 401–407: `may_enter` returns false "only [if] `self` has been poisoned due to a trap". There is no per-instance re-entrance flag left in the sync path.
- The `Trap::CannotEnterComponent` doc in `wasmtime-environ-51.0.1/src/trap_encoding.rs` (line 162) still describes it as a reentrance-rule violation. The 51.0.1 code no longer uses it that way on the sync path.

### Per-call overhead (release build, three runs)

Median / p95 per call, in µs.

| Path | Input | Run 1 | Run 2 | Run 3 |
|---|---|---|---|---|
| host → rc `markdown` (baseline, one crossing) | 13 B | 0.22 / 0.27 | 0.22 / 0.24 | 0.22 / 0.25 |
| host → rc `enter-call` + `markdown` + `exit-call` | 13 B | 0.36 / 0.41 | 0.36 / 0.38 | 0.36 / 0.40 |
| module → host → rc (forwarded `content`, bracketed) | 13 B | 0.56 / 0.63 | 0.55 / 0.60 | 0.57 / 0.61 |
| module → host → parent Store (`parent.render`, which itself calls `content` once) | 13 B | 1.53 / 1.75 | 1.54 / 1.61 | 1.57 / 1.74 |
| host → rc `markdown` (baseline) | 1 MiB | 86.4 / 91.9 | 92.9 / 104.4 | 103.8 / 120.9 |
| host → rc bracketed | 1 MiB | 85.1 / 90.4 | 89.7 / 98.9 | 98.8 / 109.0 |
| module → host → rc (forwarded, bracketed) | 1 MiB | 176.2 / 197.6 | 190.7 / 204.4 | 216.1 / 234.8 |
| module → host → parent Store (`parent.render` + `content`) | 1 MiB | 449.8 / 485.8 | 480.6 / 525.6 | 531.9 / 583.1 |
| new Store + instantiate `child` from `InstancePre` (01 §4.4 rule 5) | — | 8.67 / 12.58 | 9.29 / 15.54 | 8.58 / 12.29 |

Reading the numbers:

- A forwarded small call costs about 0.56 µs, of which about 0.34 µs is the module → host crossing plus the `enter-call`/`exit-call` bracket.
- For 1 MiB, cost is dominated by copying. The forwarded path copies the string four times (guest → host → rc → host → guest), the baseline twice, so it takes about twice as long (176–216 µs vs 86–104 µs).
- The `parent.render` row includes the parent's own `content` call and its output nesting, so it is an upper bound for one hop.
- A fresh module instance per top-level call costs about 9 µs.

### Ownership, Send/Sync and API notes

| Question | Observed |
|---|---|
| Who owns the parent's Store? | The child's Store data (`ModState.parent: Option<Box<ModNode>>`). Dropping the child's Store drops the whole chain. |
| Who owns render-core's Store? | The host, as `Arc<Mutex<RcNode>>`, cloned into every module Store's data. rc imports nothing, so the lock can't be re-entered while held. |
| `Send` | `Store<ModState>`, `Store<RcState>`, `Arc<Mutex<RcNode>>` and `ModNode` are `Send` (compile-time assertion passes). |
| `Linker::func_wrap` bounds | The closure must be `Send + Sync + 'static`. It reaches the other Store only through `StoreContextMut<T>::data_mut()`, so the state itself needs no `Sync`. |
| Sync vs async | Tested with the sync API only (`async` feature off). The async variants (`call_async`, `func_wrap_async`) need `Data: Send`, which this state satisfies. A `std::sync::Mutex` held across an `.await` would need replacing. Not tested. |
| Memory limits | `StoreLimits` is per Store, so each Store (rc and every module) gets its own 256 MiB cap. |

## Verdict

Confirmed with changes. Forwarding module imports into render-core's own Store works, and so does routing `parent` calls to the parent's instance in a third Store held in the child's host state. Results are correct, rc's snapshot state is shared across calls, depth 8 works, and depth 9 comes back as a WIT error with no trap. Epoch deadlines interrupt a loop in render-core that a module triggered, and a loop in the module. Overhead is about 0.56 µs per small forwarded call and about 2× the baseline copy cost for 1 MiB strings. Two assumptions in 01 don't hold as written for wasmtime 51.0.1. First, re-entering a component instance does not trap, so the host's call stack is the only guard against re-entry. Second, `Trap::CannotEnterComponent` now means "this Store already trapped", and a trap in render-core during a module's call poisons render-core's shared Store as well as the module's.

## Design impact

| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|
| 01 §3.5 "Module imports" row; §4.4 rule 2 | The forwarding design works as written: a host function on the module's Linker calls render-core's typed export with `&mut` render-core's Store, and `parent` calls go to the parent's Store owned by the child's Store data. No change. | none (confirmed) | 07 |
| 01 §4.4 rule 4: "so `Trap::CannotEnterComponent` can't occur by design" | In wasmtime 51.0.1 this trap means "the Store was poisoned by an earlier trap", not re-entry. Re-entering an instance from the host succeeds without a trap (test d). Reword rule 4: the host call stack is the **only** guard against re-entry, and `CannotEnterComponent` is expected on any reuse of a Store after a trap. Add a host test that a module can't reach its own instance through any import. | PROPOSAL | 07 |
| 01 §4.3 "Crash" row: "trap → `Err`; Store dropped" | A trap inside render-core during a module's call poisons **render-core's** Store as well (test b1). The host must drop and rebuild render-core's Store (and reload the snapshot) after any trap in it, not only the module's Store. A trap in the module alone leaves render-core's Store usable (test b2). | PROPOSAL | 07, 08 |
| 01 §4.3 "Runaway CPU" row: deadline per top-level call on both Stores | render-core's Store lives across top-level calls, so its epoch deadline must be reset at the start of **each** top-level call (in a first run of test b2, before the probe set its own deadline, the probe into render-core's Store trapped with `Interrupt` because the deadline set 2.5 s earlier had passed; that trap then poisoned the Store; the current code resets the deadline per probe). | PROPOSAL | 07 |
| 01 §4.3 "one budget, both hosts" (05 B27) | A ticker that sleeps 1 ms gives ticks of about 1.25 ms on macOS, so a 2,000-tick deadline fired at about 2.5 s. Derive ticks from a monotonic clock (advance the epoch by elapsed ms) or compute the deadline from wall time, so the server and the worker watchdog agree. The current error is in the safe direction (server laxer than preview). | PROPOSAL | 07, 08 |
| 01 §4.3 "Memory" row (`E-BUDGET-MEMORY`) | With default `StoreLimits`, hitting 256 MiB shows up as a guest `unreachable` trap (Rust OOM abort), which can't be told apart from other aborts. Use a limiter that records "limit hit" (or `trap_on_grow_failure(true)`, whose error text names the size) so the host can report `E-BUDGET-MEMORY`. | PROPOSAL | 07 |

No CONFLICT: every requirement, DEC and spec rule tested here can be met.

## Fallback (if refuted)

Not needed. The design's fallbacks (static composition with `wac plug`, research/wasm-modules.md §4; or the native render-core build, ruled out by DEC-14 D1) were not tried.

## Follow-ups

| Item | Who decides |
|---|---|
| Accept the five PROPOSALs above into 01 §4.3 / §4.4 before phase 07. | User (🧪 checkpoint) |
| Phase 07: repeat test (d) against the real `site:module` world, and keep a regression test that re-entry is impossible through the linked imports. | Phase 07 |
| The async API was not tested. If phase 07 moves to `call_async`, re-run this spike with `features = ["async"]`. | Phase 07 |
| `bulk`-sized render-core: measure forwarding with the real render-core.wasm once it exists (string sizes of real pages). | Phase 08 |

## Sources

- planning/design/01-system-architecture.md §3.5, §4.1, §4.3, §4.4.
- planning/design/00-overview.md "Early spikes" #4.
- planning/research/wasm-modules.md §4–§6.
- planning/design/04-stride-threat-model.md T4.1, M14.
- wasmtime 51.0.1 source in `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/wasmtime-51.0.1/`: `src/runtime/func.rs` (lines 1473–1477), `src/runtime/component/store.rs` (lines 389–407), `src/runtime/vm/traphandlers.rs` (lines 320–335), `src/runtime/component/func/typed.rs` (`TypedFunc::call` docs: post-return now runs automatically), `src/runtime/store.rs` (`epoch_deadline_trap` docs), `src/runtime/limits.rs` (`trap_on_grow_failure`).
- wasmtime-environ 51.0.1 `src/trap_encoding.rs` (line 162, `CannotEnterComponent` doc).
- docs.rs: <https://docs.rs/wasmtime/51.0.1/wasmtime/enum.Trap.html>, <https://docs.rs/wasmtime/51.0.1/wasmtime/struct.Store.html#method.set_epoch_deadline>, <https://docs.rs/wasmtime/51.0.1/wasmtime/struct.StoreLimitsBuilder.html>, <https://docs.rs/wasmtime/51.0.1/wasmtime/component/struct.Linker.html> (not fetched in this session; the quoted behaviour is from the local source above).

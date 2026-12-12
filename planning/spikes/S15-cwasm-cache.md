# S15 · `.cwasm` cache: `Component::serialize`/`deserialize` safety and cache key

Phase: 01 · Date: 2026-12-12 · Verdict: confirmed with changes

## Question

01 §2.2 "Install": "precompile (`Component::serialize` into `cache/…/<wasmtime-version>.cwasm`, deserialized only from our own cache; the unsafe-deserialization claim is unverified, confirm in spike)".

01 §3.5: render-core is "precompiled to `.cwasm` at first start".

04 T4.9: "A tampered `.cwasm` cache file (deserializing it is unsafe), including the precompiled render-core", rated L with "Own cache only".

Phase prompt 01 task 5: check that the cache key includes the wasmtime version and the `Config` fingerprint, and measure the start-up saving.

## Why it matters

- Phase 07 (module host) writes and reads this cache for every module and for render-core.
- 04 M14 and `.claude/rules/module-host-wasm.md` ("`.cwasm` files are deserialized only from our own cache, keyed by wasmtime version (spike S15)") rest on what wasmtime checks and what it doesn't.
- Start-up time of `site-editor` depends on whether render-core must be compiled at every start.

## Setup

| Item | Value |
|---|---|
| Machine | Apple M2 Max, 12 cores, macOS 26.7.3 (Darwin 25.6.0) |
| Rust | 1.100.1 |
| wasmtime | 51.0.1, features `cranelift`, `runtime`, `std`, `component-model`, `parallel-compilation` |
| Engine `Config` ("posture") | Cranelift, component model, epoch interruption, NaN canonicalization, deterministic relaxed SIMD (04 M14) |
| Code | `spikes/01-wasm/host/runner/src/main.rs`, subcommand `s15` |
| Components | `rc.wasm` (31,608 bytes, the S04 render-core stand-in) and `bulk.wasm` (3,905,100 bytes) |

`bulk.wasm` is the largest component available here. It is synthetic: `guests/bulk/build.rs` generates 300 distinct Rust functions (string splitting, `BTreeMap`, sorting with a distinct closure each, `write!` formatting) behind the same import-free `rc` world. It stands in for render-core.wasm, which doesn't exist yet. Real render-core (Markdown parser, Hayagriva, sanitizer) will differ in code shape; its size is expected to be in the low MB range, but that is an assumption until phase 08 builds it.

The wasmtime version in the cache key comes from `Cargo.lock` through `runner/build.rs` (`WASMTIME_FULL_VERSION`), because wasmtime exposes no public constant for its full version.

## Method

1. Build:

   ```sh
   cd spikes/01-wasm/host
   PATH="$HOME/.cargo/bin:$PATH" ./build-guests.sh
   PATH="$HOME/.cargo/bin:$PATH" cargo build --locked --release -p runner
   ```

2. Run (twice, for the timing table):

   ```sh
   PATH="$HOME/.cargo/bin:$PATH" cargo run --locked --release -q -p runner -- s15
   # or with other components:
   PATH="$HOME/.cargo/bin:$PATH" cargo run --locked --release -q -p runner -- s15 path/to/a.wasm path/to/b.wasm
   ```

   The `s15` command:

   1. For each component: compiles it 5 times with `Component::from_binary` (median, p95), serializes it, writes it to `target/cwasm-cache/<key>.cwasm`, then deserializes 20 times from bytes (`Component::deserialize`) and 20 times from the file (`Component::deserialize_file`). It instantiates the deserialized component and calls `content.markdown` to show it works. It compiles twice more to check `serialize()` is byte-identical, and calls `Engine::detect_precompiled` on both files.
   2. Builds the cache key `<content hash>-wasmtime-<full version>-cfg-<hash of Engine::precompile_compatibility_hash()>`. The content hash here is `DefaultHasher` (spike only; production uses the module's sha256, 01 §2.2).
   3. Config mismatch, both directions: engines that differ from the posture in one setting (NaN canonicalization off, epoch interruption off, opt level none, deterministic relaxed SIMD off). It compares the compatibility hash and tries `Component::deserialize`.
   4. Version mismatch: compiles with `Config::module_version(ModuleVersionStrategy::Custom(v))` for `v` in `50`, `51`, `51.0.0`, `52`, and deserializes with the default engine. Also tries `ModuleVersionStrategy::None`.
   5. Tampering: flips one byte at 25 %, 50 % and 75 % of the file and one in the middle of the ELF `.text` section, truncates the file to half, and passes a raw `.wasm` as `.cwasm`. Tampered artifacts are only deserialized, never instantiated.

## Results

### What wasmtime 51.0.1 documents

Source: `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/wasmtime-51.0.1/`. The docs.rs pages carry the same doc comments.

| API | docs.rs | What the docs say (short quotes, rest paraphrased) |
|---|---|---|
| `Component::deserialize` (`src/runtime/component/component.rs` l. 222–245) | <https://docs.rs/wasmtime/51.0.1/wasmtime/component/struct.Component.html#method.deserialize> | `unsafe`. "The unsafety of this method is the same as that of the `Module::deserialize` method." Input must be output of `Engine::precompile_component` or `Component::serialize`. |
| `Module::deserialize` (`src/runtime/module.rs` l. 374–425) | <https://docs.rs/wasmtime/51.0.1/wasmtime/struct.Module.html#method.deserialize> | Invalid input "could lead to memory safety vulnerabilities"; it must not be exposed to arbitrary user input. The blob is only lightly validated; arbitrary input could swap in other compiled code and so execute arbitrary code. Calls are safe only if the exact, unmodified output of `serialize`/`precompile_*` is passed. Output of any other wasmtime version (older or newer) is rejected deterministically with an `Err`. |
| `Component::deserialize_file` (`component.rs` l. 264–287) | <https://docs.rs/wasmtime/51.0.1/wasmtime/component/struct.Component.html#method.deserialize_file> | Same unsafety as `Module::deserialize_file`. |
| `Module::deserialize_file` (`module.rs` l. 452–481) | <https://docs.rs/wasmtime/51.0.1/wasmtime/struct.Module.html#method.deserialize_file> | All the reasons above, plus: the file is memory-mapped, so it must stay unchanged and valid for the whole lifetime of the returned value; later changes to the file can change what future instantiations run. |
| `Component::serialize` (`component.rs` l. 615–629) | <https://docs.rs/wasmtime/51.0.1/wasmtime/component/struct.Component.html#method.serialize> | Same as `Module::serialize`; the output must go to `Component::deserialize`. Safe (not `unsafe`). |
| `Engine::precompile_compatibility_hash` (`src/engine.rs` l. 933–942) | <https://docs.rs/wasmtime/51.0.1/wasmtime/struct.Engine.html#method.precompile_compatibility_hash> | Returns an `impl Hash`. If it matches between two engines, artifacts from one "are guaranteed to deserialize in the other". It hashes target triple, compiler flags, ISA flags, tunables, wasm features, `wmemcheck` and the module version strategy (`src/compile/code_builder.rs` l. 846–866). |
| `Config::module_version` / `ModuleVersionStrategy` (`src/config.rs` l. 86–118, 2260–2265) | <https://docs.rs/wasmtime/51.0.1/wasmtime/enum.ModuleVersionStrategy.html> | Default is `WasmtimeVersion`, described as "the wasmtime crate's Cargo package version". **But** `as_str()` returns `env!("CARGO_PKG_VERSION_MAJOR")`, so the string written into and checked in the artifact is only the major version (`51`). The `Hash` impl uses the full `CARGO_PKG_VERSION`. `None` accepts all versions. |
| Compatibility check (`src/engine/serialization.rs` l. 49–131, 204–211; `src/engine.rs` l. 511–533) | — | Checks ELF header and kind (module vs component), the version string, target triple, Cranelift shared flags, ISA flags, tunables and wasm features. A fixed list of Cranelift flags is **ignored** because, per the comment, they don't change the module's interface or function, including `enable_nan_canonicalization`, `opt_level` and both Spectre mitigation flags. No checksum of the code. |

### Start-up: compile vs deserialize

Two runs, median / p95 in ms. Compile uses parallel compilation on 12 cores.

| Component | `.wasm` bytes | `.cwasm` bytes | Run | Compile | `deserialize` (bytes) | `deserialize_file` | Speed-up (file) |
|---|---|---|---|---|---|---|---|
| `rc.wasm` | 31,608 | 156,520 | 1 | 4.6 / 9.4 | 0.05 / 0.07 | 0.06 / 0.12 | 83× |
| | | | 2 | 5.4 / 14.0 | 0.05 / 0.06 | 0.05 / 0.06 | 99× |
| `bulk.wasm` | 3,905,100 | 8,869,728 | 1 | 366.0 / 450.1 | 1.84 / 1.95 | 1.41 / 1.55 | 260× |
| | | | 2 | 330.7 / 361.3 | 2.21 / 2.66 | 1.62 / 1.98 | 204× |

A third run (after adding the reverse-direction checks) gave `bulk.wasm` 319.6 ms compile vs 1.54 ms `deserialize_file` (208×).

Other observations:

```text
[rc.wasm] cache key 7d3c94a227665797-wasmtime-51.0.1-cfg-7b70f2c92e3b281c; call after deserialize_file -> 43 bytes
[rc.wasm] serialize() identical across two compiles: true
[rc.wasm] detect_precompiled(.wasm) = None, detect_precompiled(.cwasm) = Some(Component)
[bulk.wasm] cache key 5e0b21fdf73391dc-wasmtime-51.0.1-cfg-7b70f2c92e3b281c; call after deserialize_file -> 89 bytes
[bulk.wasm] serialize() identical across two compiles: true
```

The `.cwasm` is about 2.3–5× the size of the `.wasm`.

### Config mismatch

```text
[cfg same] hash 7b70f2c92e3b281c equal: true
[cfg same] deserialize -> Ok
[cfg nan canonicalization off] hash a25dbade88a926c2 differs: true
[cfg nan canonicalization off] deserialize -> Ok
[cfg epoch interruption off] hash 9ae0a9e4f48fee95 differs: true
[cfg epoch interruption off] deserialize -> Err: Module was compiled with epoch interruption but it is not enabled for the host
[cfg opt level none] hash 524db84ae6f3e091 differs: true
[cfg opt level none] deserialize -> Ok
[cfg relaxed simd deterministic off] hash 2286e3d422565b1b differs: true
[cfg relaxed simd deterministic off] deserialize -> Err: Module was compiled with relaxed simd deterministic semantics but it is not enabled for the host
[artifact from 'nan canonicalization off' engine, posture engine] deserialize -> Ok
[artifact from 'epoch interruption off' engine, posture engine] deserialize -> Err: Module was compiled without epoch interruption but it is enabled for the host
[artifact from 'opt level none' engine, posture engine] deserialize -> Ok
[artifact from 'relaxed simd deterministic off' engine, posture engine] deserialize -> Err: Module was compiled without relaxed simd deterministic semantics but it is enabled for the host
```

| Setting changed | Compatibility hash | wasmtime's own check |
|---|---|---|
| NaN canonicalization | differs | **accepts**, both directions |
| Cranelift opt level | differs | accepts, both directions |
| Epoch interruption | differs | rejects, both directions |
| Deterministic relaxed SIMD | differs | rejects, both directions |

So an artifact compiled **without** NaN canonicalization loads into the posture engine without error. Only the compatibility hash tells them apart.

### Version mismatch

```text
[artifact tagged '50', default engine] deserialize -> Err: Module was compiled with incompatible version '50'
[artifact tagged '51', default engine] deserialize -> Ok
[artifact tagged '51.0.0', default engine] deserialize -> Err: Module was compiled with incompatible version '51.0.0'
[artifact tagged '52', default engine] deserialize -> Err: Module was compiled with incompatible version '52'
[artifact tagged '50', engine with ModuleVersionStrategy::None] deserialize -> Ok
```

An artifact tagged `51` loads into the default 51.0.1 engine, which confirms that wasmtime writes and checks only the major version. A 51.0.2 build would accept a 51.0.1 artifact. Patch releases are where security fixes land (04 M14: a release within 7 days of an advisory).

### Tampering

```text
[tamper: flip byte 39130 of 156520] deserialize -> Ok
[tamper: flip byte 78260 of 156520] deserialize -> Ok
[tamper: flip byte 117390 of 156520] deserialize -> Ok
[tamper: flip byte 49152 inside .text (16384+65536)] deserialize -> Ok
[truncated to half] deserialize -> Err: failed to parse section headers <- Invalid ELF section header offset/size/alignment
[raw .wasm passed as .cwasm] deserialize -> Err: failed to parse precompiled artifact as an ELF <- Unsupported ELF header
```

A changed byte in the code section is accepted. Only structural damage (truncation, a non-ELF file) is rejected. This matches the docs: there is no integrity check on the compiled code.

## Verdict

Confirmed with changes. wasmtime 51.0.1 documents `Component::deserialize` and `deserialize_file` as `unsafe`, with arbitrary code execution possible from a modified file, so 01 §2.2's "deserialized only from our own cache" and 04 T4.9 stand as written. A flipped byte in `.text` is accepted (test above). Precompiling pays off: for a 3.9 MB component, `deserialize_file` takes about 1.4–1.6 ms against 320–366 ms to compile (about 200×). The cache key in 01 §2.2, `<wasmtime-version>.cwasm`, is not enough on its own, for two reasons. wasmtime embeds and checks only the **major** version. And it accepts artifacts compiled with a different NaN canonicalization or opt level, which would silently undo the M14 determinism setting. `Engine::precompile_compatibility_hash` does catch both, so the key must include it as well as the full wasmtime version.

## Design impact

| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|
| 01 §2.2 "Install": "the unsafe-deserialization claim is unverified, confirm in spike" | Confirmed by the wasmtime 51.0.1 docs and by the tamper test. Drop "unverified". | PROPOSAL (doc wording) | 07 |
| 01 §2.2 "`cache/…/<wasmtime-version>.cwasm`"; `.claude/rules/module-host-wasm.md` "keyed by wasmtime version (spike S15)" | Key each entry by: module sha256 + **full** wasmtime version (from `Cargo.lock` at build time, as in `runner/build.rs`) + a hash of `Engine::precompile_compatibility_hash()` + the `site-editor` version. Also set `Config::module_version(ModuleVersionStrategy::Custom("<wasmtime full version>+<site-editor version>"))`, so that wasmtime itself rejects an artifact from any other build, even if a file ends up under the wrong key. Reason: the default strategy writes and checks only `51`, and NaN canonicalization and opt level are not checked at all. | PROPOSAL | 07, 30 |
| 04 M14: "NaN canonicalization … A test asserts the `Config`" | The `Config` assertion test should also assert that a `.cwasm` compiled under a different compatibility hash is never loaded. Without the hash in the key, a stale artifact compiled without NaN canonicalization loads silently. | PROPOSAL | 07 |
| 01 §2.2, 04 T4.9 | `deserialize_file` memory-maps the file, and the docs require it to stay unchanged while the `Component` lives. Write cache entries to a temporary file and rename them into place; never rewrite an entry in place; delete only entries that no live `Component` uses (or use `deserialize` from bytes for entries that may be replaced). | PROPOSAL | 07 |
| 04 T4.9 ("Needs same-user write already; High if hosted") | No change. A checksum beside the file would not stop a same-user attacker, who can rewrite both. The rating and "own cache only" hold. For a hosted Store (E4, S3), the 04 note "sign or recompile" stands. | none (confirmed) | — |
| 01 §3.5 "precompiled to `.cwasm` at first start" | Holds. Compiling render-core at every start would cost a few hundred ms for a component of a few MB (measured 320–366 ms for 3.9 MB on 12 cores; slower on fewer cores). `serialize()` output is byte-identical across compiles, so a rebuilt entry doesn't churn. | none (confirmed) | 07, 08 |

No CONFLICT.

## Fallback (if refuted)

Not needed. The design's implicit fallback (compile from `.wasm` at every start, no cache) costs about 0.3–0.4 s per MB-sized component on this machine and remains available if the cache is ever distrusted.

## Follow-ups

| Item | Who decides |
|---|---|
| Accept the cache-key PROPOSAL (full version, compatibility hash, custom `module_version`) into 01 §2.2 and the module-host rule. | User (🧪 checkpoint) |
| `precompile_compatibility_hash` returns `impl Hash`; with `DefaultHasher` the number is only stable within one binary. That is fine if the binary's version is also in the key; phase 07 should not persist the hash as a cross-version identifier. | Phase 07 |
| Re-measure with the real `render-core.wasm` (phase 08) and on a 4-core Windows or Linux machine, since compile time scales with cores. | Phase 08 |
| Check the wasmtime 52 changelog for any change to `ModuleVersionStrategy` before the next upgrade. | Phase 30 (release process) |

## Sources

- planning/design/01-system-architecture.md §2.2, §3.5.
- planning/design/04-stride-threat-model.md T4.1, T4.9, M14, and the "`.cwasm` from S3" note.
- planning/research/wasm-modules.md §6 ("Compile and instantiate").
- wasmtime 51.0.1 source, `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/wasmtime-51.0.1/`: `src/runtime/component/component.rs`, `src/runtime/module.rs`, `src/engine.rs`, `src/engine/serialization.rs`, `src/compile/code_builder.rs`, `src/config.rs`.
- docs.rs (same doc comments; not fetched in this session): <https://docs.rs/wasmtime/51.0.1/wasmtime/component/struct.Component.html>, <https://docs.rs/wasmtime/51.0.1/wasmtime/struct.Module.html#method.deserialize>, <https://docs.rs/wasmtime/51.0.1/wasmtime/struct.Engine.html#method.precompile_compatibility_hash>, <https://docs.rs/wasmtime/51.0.1/wasmtime/enum.ModuleVersionStrategy.html>, <https://docs.rs/wasmtime/51.0.1/wasmtime/struct.Config.html#method.module_version>.

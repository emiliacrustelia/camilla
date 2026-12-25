---
paths:
  - "crates/module-host/**"
  - "crates/render-core/**"
  - "crates/render-core-wasm/**"
  - "crates/module-sdk/**"
  - "crates/model/**"
  - "wit/**"
  - "modules/**/src/**"
  - "modules/**/module.toml"
  - "tests/modules/**"
  - "ui/preview-worker/**"
---

# Module host and WASM rules

Sources: 01 §1.2, §2.1–§2.6, §3.5, §3.6, §4.1–§4.4; DEC-1, DEC-9, DEC-10, DEC-14 D1, DEC-25, DEC-32; 04 TB4, M8, M9, M11, M14; SEC5.

## Layering and determinism (01 §1.2, §3.6)

- `render-core` depends only on `model`. No I/O, clock, randomness, threads, tokio, wasmtime or environment access. Use ordered maps or fixed-seed hashing only, and never iterate a `HashMap` into output.
- `render-core.wasm` **imports nothing**: no WASI, no host functions. `cargo xtask check-imports` must pass.
- Output is byte-deterministic. Keep floats out of output paths. Re-saving an unchanged entry produces no git diff (spec §4.7 RT2).
- The native build of `render-core` is for `cargo test` only. It never produces site output (D1).

## Imports are capabilities (01 §4.2)

- The host links only the interfaces listed in the manifest's `capabilities.imports`. A component whose actual imports aren't a subset of that list is refused at install and fails to instantiate.
- No WASI is ever linked into a module. In the browser, the jco glue receives only render-core's exports.
- Install transpiles each renderer for the browser and refuses with `E-MODULE-TRANSPILE` one jco can't transpile without rewriting its core wasm, an import outside `site:module/`, a core module with a memory it doesn't export, and a core name jco would write into the glue unsafely (DEC-32). The glue's string decoders keep a leading U+FEFF and fail on invalid UTF-8, as wasmtime does; never loosen that rewrite.
- Host imports return data. None of them calls back into its caller (01 §4.4 rule 1).

## Limits and containment (01 §4.3, 04 M9)

- **One budget, enforced by both hosts:** `limits.deadline-ms` (default 2000, at most 10000) per top-level call, and 256 MiB per linear memory.
- **Server:** epoch deadline and `StoreLimits` on the module's Store **and** on render-core's Store.
- **Worker:** a watchdog with the same deadline terminates and respawns the worker; after each call, check memory size against the limit (`E-BUDGET-MEMORY`). A respawned worker compiles its own modules: no compiled module crosses to the page, whose CSP allows no wasm (DEC-32).
- **Input caps:** source ≤ 1 MiB (DEC-24); ≤ 5,000 query results; `main` and each aux file ≤ 16 MiB; nesting depth and annotations per entry capped (`E-BUDGET`); bytes returned to the guest capped per call; a time limit per build.
- **On a trap:** return `Err`, drop the Store, and emit a diagnostic that names the module and the instance. The build fails. There is no "last good page".
- Each top-level call gets a **fresh module instance**. No state carries between calls.

## Reentrancy and inheritance (DEC-9, M5, M6, 01 §2.4, §4.4)

- `parent.*` runs in a different instance in its own Store. A parent never calls a child: no interface allows it.
- Module imports reach render-core on the server through forwarding functions into render-core's own Store (spike S04). Each call is bracketed with `enter-call`/`exit-call` for asset scoping and diagnostic attribution.
- A render never triggers another module's render. Chain depth is at most 8. The host keeps a call stack and returns an error rather than trapping.
- Effective-manifest folding follows the table in 01 §2.4 exactly. A child may never change a field's type or remove a field.

## Wasmtime posture (M14, T4.1, T4.9)

- Cranelift only (no Winch), a supported LTS line, and no unused proposals. Enable NaN canonicalization and deterministic relaxed SIMD. A test asserts the `Config`.
- `.cwasm` files are deserialized **only** from our own cache. The key is the component's sha256 + the full wasmtime version + `Engine::precompile_compatibility_hash` + the editor version, and `ModuleVersionStrategy::Custom` names this build (DEC-16, S15; phase 07 decision F).
- A RustSec advisory against wasmtime means a release within 7 days.

## Identity and output (M8, M11)

- `core.*` ids are reserved for built-ins served from the binary. A module's sha256 is re-checked at **every** load, not only at install.
- Aux files: one path segment, `.xml`, `.json` or `.txt` only, and never a reserved host name (`index.html`, `index.json`, `fragments.json`). Page assembly refuses `.xml` aux files that carry the script vectors DEC-25 lists (`E-AUX-CONTENT`): never loosen that check, and write aux files only after `build.assemble-page` succeeds.
- Module HTML is sanitized with the `module` profile at the host boundary (01 §3.2 step 1). The host writes all output; modules have no write import.

## WIT changes

- The package is `site:module@0.x` (01 §4.1). Additive changes bump the minor version, and the host supports the current and the previous minor through adapters.
- Exception (user decision, 2026-12-25, for DEC-35's changes to `editor`): a change to `editor`, `snapshot` or `build` only, additive or not, keeps the version. Only `render-core.wasm` exports them, no module may import them, and it ships in the same binary as its host. A type they share with a module's interfaces isn't covered.
- Every WIT function has a host fixture in `tests/host/<interface>/<function>/`. A meta-test fails on any function without one (DEC-10).
- WIT changes also need: an update to 01's interface list noted in the PR (PROPOSAL if not already designed), and a `security-reviewer` pass.

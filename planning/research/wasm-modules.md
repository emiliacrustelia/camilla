# WASM modules and the backend renderer: how they fit

Status: exploratory note (Candidate A), 2026-12-09, for Q2, M4, M5, DEC-1, SEC5. Ecosystem facts checked on the web the same day.

**Short answer.** Yes, but only the functions the host chooses to give it. The host (the Rust editor service, embedding wasmtime) calls the module's exported `render`. While it runs, the module calls imported **host functions** (`markdown`, `site.query`…), which execute as ordinary native Rust in the server. The module gets nothing else: no files, no network, no direct access to content.

## 1. Mental model

- **Exports and imports.** The host compiles the `.wasm` once, registers host functions in a `Linker`, and instantiates into a `Store` (the instance's memory and limits). Exports are the module's API (`describe`, `validate`, `render`); imports are what it needs. Instantiation fails unless the host supplies every import, so the import list *is* the permission list.
- **Core modules vs components.** A core module can only pass `i32/i64/f32/f64`. A string becomes a pointer and length into the module's memory, and both sides hand-write the glue. The **Component Model** adds an interface language, **WIT** (strings, lists, records, variants, options, results, `resource` handles), plus a **Canonical ABI** that fixes how those values are laid out. Components share nothing: each has private memory and talks to the outside only through its imports and exports.
- **How values cross.** Passing a `string` or `record` copies it into the callee's memory (allocated through the module's `cabi_realloc`). Results are copied back. No pointers are shared. `wasmtime::component::bindgen!` turns WIT into Rust traits the host implements, and `wit-bindgen` does the same in the module, so both sides write plain Rust.
- **Two limits.** WIT has no recursive types (an open proposal), so nested field trees travel as JSON. And a component instance can't be re-entered mid-call (`Trap::CannotEnterComponent`), so host functions should return data rather than call back into their caller.

## 2. Who does what

Rule of thumb: logic that must behave the same for every module, touches storage, or protects the site goes in the host. Logic that defines a content type goes in the module. `render` then becomes a pure function: (fields, read-only site view) → page.

| Host shared services (one crate, `render-core`) | Module |
|---|---|
| Markdown + LaTeX → HTML | Field schema (M1c), returned by `describe` |
| Annotation parsing and numbering (AN1–AN8). Spans cross Markdown and must respect math, so this sits beside the Markdown parser | Validating field values |
| HTML sanitizing and output checks | `render`: layout and which services to call |
| Read-only site queries (A2) | Parent link (M5), in the manifest |
| Asset/media resolution and copying | Graphics-library list (M1b), own assets |
| Parent resolution and delegation (M5) | Optional responsive checks (P5) |
| Transclusion placeholders (TR1–TR4): same-site check, standard markup, dependency tracking | |

Illustrative WIT (a sketch, not a spec):

```wit
package site:modules@0.1.0;

interface types {
  record diagnostic { field: option<string>, message: string }
  record page { title: string, html: string, libraries: list<string>, assets: list<string> }
  record entry { id: string, module: string, title: string, url: option<string> }
}
interface render-services {                  // host
  use types.{diagnostic};
  markdown: func(src: string, math: bool, annotations: bool) -> result<string, diagnostic>;
  sanitize: func(html: string) -> string;
}
interface site {                             // host, read-only (A2)
  use types.{entry};
  get: func(id: string) -> option<entry>;
  query: func(module: string) -> list<entry>;
  fields: func(id: string) -> option<string>; // JSON
}
interface assets { resolve: func(reference: string) -> result<string, string>; }
interface transclusion { placeholder: func(source: string) -> result<string, string>; }

interface module-api {                       // every module
  use types.{diagnostic, page};
  describe: func() -> string;                // schema, parent, libraries (JSON)
  validate: func(fields: string) -> list<diagnostic>;
  render: func(instance: string, fields: string) -> result<option<page>, diagnostic>; // M3
}

world content-module {
  import render-services; import site; import assets; import transclusion;
  import parent: interface { render: func(instance: string, fields: string) -> string; } // host-wired
  export module-api;                         // no WASI imports at all
}
```

## 3. One renderer, two places (DEC-1)

DEC-1's wording needs adjusting. If modules load at runtime as WASM (Q2), the backend runs the module's `.wasm` in wasmtime, not a native build. A native build still serves `cargo test`, but the **same `.wasm` bytes** run on both sides, which is a stronger guarantee than "same source".

Browsers don't run components natively, and Component Model 1.0 is waiting on native support in two browser engines. Options:

- **jco transpile (recommended).** Converts a component into core WASM plus an ES-module wrapper. With `--instantiation`, the wrapper exports `instantiate(…, imports)`, keyed by WIT interface name, so the editor supplies host functions at runtime. Same artifact, same contract as the server.
- **Core module + wasm-bindgen.** Mature, but it is a second build and a second ABI per module, which is what DEC-1 wants to avoid.

The host imports must exist in the browser too. **Compile `render-core` to a WASM component as well** and wire the module's imports to it. That leaves `site` and `assets` as thin JS adapters over a site snapshot from the backend API.

**Drift risk.** The adapters exist twice, and native vs WASM builds of one crate can differ in edge cases. Mitigations: keep browser adapters data-only; run one golden-file suite (fixtures → HTML) in CI against both builds; if drift persists, have the backend load `render-core.wasm` too, so both sides run identical bytes. Run the preview in a **Web Worker** so a runaway module can be terminated.

## 4. Inheritance (M5) across the boundary

A child can't reach another component's exports directly. Something must wire its `parent` import.

- **Host-mediated delegation (start here).** The host instantiates parent and child separately and forwards the child's `parent` calls to the parent instance (a different instance, so no re-entrancy problem). Pros: late binding (upgrade a parent once); the host enforces single inheritance, catches cycles, and keeps limits and error attribution per module. In the browser, pass the parent's exports as the child's import. Con: forwarding exists in both hosts.
- **Static composition (wac).** `wac plug child.wasm --plug parent.wasm` yields one component with the parent wired in and hidden. Pro: one artifact, identical everywhere. Cons: children must be recomposed whenever a parent changes, and the tooling calls itself early-stage and doesn't resolve transitive dependencies.

Either way this is *delegation*: a child can wrap the parent's `render`, but a parent can't call child "overrides" unless it imports a hooks interface. Leave that out of v1.

## 5. Safety for SEC5 (bugs, not malice)

- **Crashes.** A panic or bad memory access becomes a trap, returned to the host as an `Err`. The server keeps running. Use a fresh `Store` per render job and discard it after a trap.
- **Runaway loops.** **Epoch interruption** (wall-clock deadline, about 10% overhead, non-deterministic) for real renders, **fuel** (deterministic budget, more overhead) for reproducible tests.
- **Memory.** `StoreLimits` caps linear-memory growth. Host functions run *outside* the sandbox, so they must cap their own inputs too.
- **No ambient authority.** Link no WASI: no filesystem, network, clock or environment. The site view is read-only and the host writes all output, so a module can't corrupt content or other modules.
- **Bad output.** Before the P3 checks, the host sanitizes HTML against an allowlist (extensible per manifest for library markup), checks assets exist and links are same-site, and keeps the last good output on failure.
- Malicious modules (SEC1) need more and are deferred.

## 6. Costs and maturity (as of 2026-12-09)

- **Copying.** Every crossing string or list is copied (a "lazy" ABI is planned: opt-in in 0.3.x, default at 1.0). For KB–MB pages this is minor next to Markdown parsing. Batch site queries.
- **Compile and instantiate.** `Component::new` compiles up front. Precompile at install (`Component::serialize`) and reload with `deserialize` (`unsafe`: load only your own cache). Instantiation is cheap by comparison.
- **Debugging.** Traps carry WASM backtraces; wasmtime supports guest debugging with LLDB (`wasmtime run -g`). Day to day, test renderers natively with `cargo test`.
- **Status:**
  - **WASI.** 0.3.0 (native async: `stream`, `future`, `async func`) was ratified 11 June 2026, 0.3.1 followed 11 August, and releases now ship every two months. 0.2 is stable but superseded. 1.0 has no date and waits for Component Model 1.0.
  - **Component Model.** Not yet 1.0. Mozilla is experimenting and V8 is evaluating, but neither has committed.
  - **wasmtime.** Monthly major releases; v51 (20 Nov 2026) is current, and v46+ run 0.3 by default. Pin and upgrade deliberately.
  - **jco.** Works in Node and browsers and supports WASI 0.3, but its P3 `stream`/`future` shims are Node-only and JSPI async mode is experimental. So keep the module interface **synchronous and WASI-free**.
  - **Rust.** `wasm32-wasip2` is tier 2 and emits components. `wasm32-wasip3` is tier 3 (not on rustup). A WASI-free `wasm32-component` target is a 2026 project goal. wasm-bindgen moved to a new org with new maintainers in 2025.

## 7. Where the TS/CSS graphics libraries fit

They aren't WASM and never run on the server; they are client-side assets the HTML references. `render` emits markup with hooks (custom elements or `data-` attributes) and names libraries in `page.libraries`. The host resolves names to hashed URLs, dedupes across modules and parents, copies files to the output and injects the `<script type="module">`/`<link>` tags. The transclusion refresher (TR3) is likewise a host-owned script. The preview iframe loads the same files.

## Recommendation

Use WASM **components** behind one WIT world (no WASI, synchronous, pure `render`); a shared `render-core` crate, native on the server and WASM in the browser (modules via jco in a Worker); host-mediated inheritance; fresh Stores, epoch deadlines, memory caps and an output sanitizer. Restate DEC-1 as "the same `.wasm` runs on both sides". Prove it with a blog-module spike and golden tests in both environments.

## Open questions

1. Is restating DEC-1 as "the same `.wasm` in wasmtime and the browser" acceptable? The alternative, compiling modules into the editor binary, gives up runtime loading.
2. Should Markdown and annotation handling be a host service (versioned with the editor) or belong to the blog module and be inherited by its children?
3. Does inheritance need parent-calls-child overrides, or is delegation enough?
4. Must the preview work with no backend running, or may browser adapters call the backend API?

## Sources

- WASI roadmap: https://wasi.dev/roadmap
- WASI releases: https://wasi.dev/releases
- Bytecode Alliance, "WASI 0.3": https://bytecodealliance.org/articles/WASI-0.3
- Bytecode Alliance, "The road to Component Model 1.0" (June 2026): https://bytecodealliance.org/articles/the-road-to-component-model-1-0
- Mozilla Hacks, "Making WebAssembly a first-class language on the web" (Feb 2026): https://hacks.mozilla.org/2026/02/making-webassembly-a-first-class-language-on-the-web/
- Wasmtime releases: https://github.com/bytecodealliance/wasmtime/releases
- Wasmtime, interrupting execution: https://docs.wasmtime.dev/examples-interrupting-wasm.html
- Wasmtime security: https://docs.wasmtime.dev/security.html
- Wasmtime guest debugging: https://docs.wasmtime.dev/examples-debugging-guest.html
- wasmtime `Trap`: https://docs.rs/wasmtime/latest/wasmtime/enum.Trap.html
- wasmtime `StoreLimitsBuilder`: https://docs.rs/wasmtime/latest/wasmtime/struct.StoreLimitsBuilder.html
- wasmtime `component::Component`: https://docs.rs/wasmtime/latest/wasmtime/component/struct.Component.html
- Component Model book, "Why the Component Model?": https://component-model.bytecodealliance.org/design/why-component-model.html
- Component Model book, composing (wac): https://component-model.bytecodealliance.org/composing-and-distributing/composing.html
- WIT recursive types proposal: https://github.com/WebAssembly/component-model/issues/430
- jco docs: https://bytecodealliance.github.io/jco/print.html
- jco README: https://raw.githubusercontent.com/bytecodealliance/jco/main/README.md
- Rust 2026 project goal, Wasm components: https://goals.rust-lang.org/2026/wasm-components.html
- rustc platform support, wasm32-wasip2: https://doc.rust-lang.org/rustc/platform-support/wasm32-wasip2.html
- Inside Rust, "Sunsetting the rustwasm GitHub org": https://blog.rust-lang.org/inside-rust/2025/07/21/sunsetting-the-rustwasm-github-org

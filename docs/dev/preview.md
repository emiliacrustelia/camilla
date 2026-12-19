# The live preview

How the browser preview is put together (01 §7.1–§7.5; E5, DEC-10, DEC-14 D1, D6; phase 15). The author-facing description is [features/live-preview.md](../features/live-preview.md).

## Pieces

| Piece | Code | Runs in |
|---|---|---|
| Browser glue: a component's jco glue and core wasm files, made in memory | `crates/module-host/src/transpile.rs` | the editor service |
| The bundle and the snapshot | `crates/api/src/routes/preview.rs`, `crates/api/src/code.rs` | the editor service |
| The capability routes: render-core, glue, module files, media, `frame.html`, `frame.js` | `crates/api/src/routes/cap.rs` | the editor service |
| The worker: render-core, the modules, the budgets | `ui/preview-worker/src/worker.ts`, `host.ts`, `budget.ts` | a dedicated Web Worker, `/ui/worker/preview.js` |
| The client: debounce, render numbers, the watchdog and restarts | `ui/preview-worker/src/client.ts` | the editor page |
| The frame: shows a page, reports links and clicks | `ui/preview-worker/src/frame.ts` | `<iframe sandbox="allow-scripts">` on `/p/{cap}/frame.html` |
| The frame host: one frame per page, the handshake, the checks | `ui/preview-worker/src/frame-host.ts`, `frame-protocol.ts` | the editor page |
| The change feed follower | `ui/preview-worker/src/feed.ts` | the editor page |
| The dev page | `ui/preview-worker/dev/`, `crates/api/src/dev_pages.rs` | test builds only (`dev-pages`) |

## One render

1. The client numbers each request and sends the latest after about 100 ms without typing. One render is in flight at a time, and a result for an older number is dropped.
2. The worker asks render-core for the entry's instance and its module, and resolves the module's chain from the bundle. A module missing from the lock gives `E-MODULE-LOCK`, and a broken chain `E-MODULE-CHAIN`.
3. Every module call runs on a fresh instance, between `enter-call` and `exit-call`, with only the imports its manifest lists. `parent.*` runs the parent in a fresh instance of its own, at most 8 deep. What render-core and the parents return is counted against 64 MiB (`E-BUDGET-RETURN`).
4. The worker checks the output (aux names, output caps) and calls `build.assemble-page`, as the site build does.
5. After every call, the worker reads the size of each WebAssembly memory it created, render-core's included. Past 256 MiB it reports `over-memory`, and the client restarts it. A message from the worker that the page can't read (a `messageerror`) also fails the render in flight with `E-MODULE-TRAP` and restarts the worker, rather than waiting for the watchdog.
6. The client times the oldest request it is owed an answer for: 60 s for compiling the code, 10 s for loading the site data and for each change replayed after a restart, 2 s for a live change, and for a render its module's deadline from when the worker says it began. Past it, the client terminates the worker and starts a new one, which compiles the code again (about 100 ms in each engine). No compiled module goes back to the page: Firefox applies the page's CSP when the page receives one, and the editor's CSP allows no wasm (04 M3; phase 15 CONFLICT D). The new worker loads the snapshot and replays the changes since (at most 256 changes or 32 MiB of them; past that, the client asks for a fresh snapshot).

The numbers live in `budget.ts`, which names the server constants they match (`crates/module-host/src/limits.rs`).

## Browser glue

The editor transpiles render-core and every locked module in memory, from bytes it has just checked against their sha256 (04 M11; phase 15 decision D). The glue is served under the session's capability prefix as `/p/{cap}/g/<component sha256>/<file>`. Nothing is written to disk.

To look at the glue, or to use it in CI, write the same files with the same function:

```bash
cargo xtask transpile
```

```bash
cargo xtask transpile path/to/component.wasm path/to/out
```

With no arguments, it transpiles `target/render-core.wasm` into `target/glue/<component sha256>/`.

Install refuses a renderer the transpiler can't handle without rewriting its core wasm (`E-MODULE-TRANSPILE`), so the browser runs the bytes wasmtime runs. Transpile also refuses, before jco runs:

- a core module that defines a memory it doesn't export, since the worker measures memories through their exports (04 M9);
- a core name (an import, an export, a core instance's argument or export, an alias of one, or a name in a core module type) with a quote, a backslash, a control character, or U+2028 or U+2029. js-component-bindgen 2.11.0 writes core names into the glue as `'<name>'` without escaping them, so such a name could put code into the glue (04 M4, M11). Compilers write names like `cabi_realloc` and `[export]site:module/render@0.1.0`, which pass.

The check that the glue loads no code by itself (`module_import`) reads jco's own output line by line. It is not what keeps a component's code out of the glue; the name check above is, and the worker CSP (no eval, scripts only from `/p/`) contains the worker either way.

Transpile also renames the variables of jco's instantiation runner. js-component-bindgen 2.11.0 binds each imported function by its own name in `instantiate`'s scope, for example `const { resolve } = imports['site:module/assets'];`. Its runner declares `gen`, `promise`, `resolve`, `reject`, `normalizeInstantiationError`, `runNext` and `maybeSyncReturn` in that same scope, and jco doesn't reserve those names. So the glue of any module that imports `assets.resolve` didn't parse, and the worker stopped with "Identifier 'resolve' has already been declared". Transpile puts a `$` in front of each runner name (`$resolve`). jco names an import after its WIT name in camel case, and a WIT name holds no `$`; to be sure, transpile refuses glue that already holds one of the new names. The runner must match 2.11.0's text exactly, apart from each line's indentation, which jco sets per component (0 or 2 spaces); any other runner is refused. Two tests in `crates/module-host/tests/transpile.rs` guard this:

- `s05_glue_declares_each_name_once` checks that no glue declares a name twice in that scope;
- `s05_wit_import_names_are_not_glue_names` checks that no function a module may import has the name of something jco declares itself. A WIT function that fails it needs a look at its glue.

Two details keep the browser's output byte for byte the same as wasmtime's (01 §3.6 item 4c), which the jco determinism smoke checks ([ui.md](ui.md#the-jco-determinism-smoke)):

- The glue's string decoders keep a leading U+FEFF and throw on invalid UTF-8. A default `TextDecoder` drops the mark and replaces invalid input with U+FFFD, where wasmtime keeps the mark and traps. So transpile rewrites jco's decoder lines (`ignoreBOM: true, fatal: true`) and refuses glue that decodes strings any other way. A decoder error in a module's glue is `E-MODULE-TRAP` for that render; the worker stays up. jco's UTF-16 transcoder, used only by components with UTF-16 strings, still replaces lone surrogates.
- `entry-summary.part`, the only float in the WIT, crosses as one canonical NaN when it is NaN. JavaScript engines don't all keep a NaN's sign.

## The frame

- The frame is created per page, on `frame.html#<nonce>`. `frame.html` has its own CSP: `sandbox allow-scripts`, `default-src 'none'`, and sources limited to the capability prefix, `blob:` and `data:` (04 M4).
- The frame posts one hello to the editor's origin, carrying the nonce and one end of a `MessageChannel`. The frame host accepts it only from that frame's window, from origin `null`, with the matching nonce and exactly one port. After that, both sides talk only over the channel, and every message is checked against `frame-protocol.ts`.
- A second `load` event means the frame navigated. The host drops the frame, ignores anything it sends, and shows the page in a new frame.
- The frame shows a page by parsing it and moving its root into `frame.html`'s document. It first puts the page's `<base>` into that document: Firefox and WebKit fetch an image when it is moved in, against the document's base at that moment, so without it a relative image URL resolves from `frame.html`, outside the prefix, and the CSP blocks it.
- The frame turns link clicks into `navigate` (same site) or `open-link` (other sites, `http` and `https` only) messages, and clicks on `data-field` elements into `focus-field`. The host opens off-site links with `noopener,noreferrer`.

## Builds

`cargo xtask ui build` runs three Vite builds of `ui/preview-worker`, one per mode, into `<target>/ui/preview-worker/`:

| Mode | Output | Served at |
|---|---|---|
| `worker` | `preview.js`, an ES module worker | `/ui/worker/preview.js` |
| `frame` | `frame.js`, a classic script with no imports | `/p/{cap}/frame.js` |
| `dev` | `dev/index.html` and `dev/assets/` | `/ui/dev/preview/`, with `dev-pages` only |

`crates/camilla/build.rs` embeds `preview.js` and `frame.js`, so build the ui before building `camilla`. When they're missing, `camilla` still builds, and both routes answer 404.

## The dev page

A test-only page that runs the worker and the frame against a running `camilla`. It needs the `dev-pages` cargo feature, which a build refuses with `--release` (`compile_error!`), and a binary built with it logs a warning at startup. CI checks three things: a default `camilla` build doesn't turn the feature on (`cargo tree`, `lint` job); clippy passes with it; and with it, the page gets the UI's CSP and guards (`g_dev_page_is_guarded_like_the_ui` in `crates/api/tests/ingress.rs`, `test` job).

1. Build render-core, the test modules and the ui:

   ```bash
   cargo xtask build-wasm
   ```

   ```bash
   cargo xtask test-modules --build-only
   ```

   ```bash
   cargo xtask ui install --frozen && cargo xtask ui build
   ```

2. Build `camilla` with the dev page:

   ```bash
   cargo build -p camilla --features dev-pages --locked
   ```

3. Start it on a throwaway data folder, never your real one:

   ```bash
   CAMILLA_DATA_DIR="$(mktemp -d)" target/debug/camilla open
   ```

4. The browser opens the editor. The page needs a site with entries and their modules installed. The end-to-end tests set one up from `tests/sites/basic` (see `site()` in `ui/preview-worker/tests/e2e/camilla.ts`).
5. In the same tab, so the session is kept, go to `/ui/dev/preview/`.

`window.previewDev` holds what the tests read: the status, the results, the latencies and the frame's messages.

## End-to-end tests

The Playwright tests in `ui/preview-worker/tests/e2e/` start `camilla` on loopback, on a temporary data folder, and run in Chromium, Firefox and WebKit. They cover a render round trip, the page's images loading from the prefix, no `/api` request but the change feed while editing (with the edit-to-render latency), `frame.html` and a `/p/` SVG opened top-level, a navigated frame, links, click-to-edit, a runaway render and a render over its memory (`t.loop`, `t.alloc`), and an outside edit arriving through the feed.

They run in Playwright's image, pinned by digest, with no network:

```bash
cargo xtask ui e2e --camilla <a Linux camilla built with dev-pages>
```

`camilla` has to run inside the container, because the container can't reach the host's loopback. So on macOS and Windows the server tests are skipped: `cargo xtask ui e2e` without `--camilla` runs only the tests that need no server. CI's `preview-e2e` job runs them all on Linux. Arguments after `--` go to `playwright test`, for example `cargo xtask ui e2e -- --project webkit`. Traces of failures go to `<target>/ui/e2e-results/`.

# 01 · Core system architecture

Status: design draft, revised 2026-12-11 in the resolution pass: DEC-14 (D1–D18 and the accepted technical choices) and the fixes from 05 Part B are applied. Revised 2026-12-12 with the phase 01 spike results (DEC-16) and the phase 02 spike results (DEC-17). Covers components and packaging, the module system, `render-core`, the host API (WIT), the data model, the editor service API and the preview. The publish pipeline, CI/responsive checks and threat model are covered in sibling docs; here they appear only at their interfaces (§8). **PROPOSAL** marks my own ideas. **CONFLICT** marks a tension with a requirement, a decision or the approved annotation spec. Composite modules are deferred to iteration 2 (DEC-14 D4); their design is kept in §10.

## 0. Shape in one paragraph

One Rust binary on the author's desktop, loopback only, serves an embedded Vue 3 UI (D2), hosts modules as WASM components in wasmtime, builds `site/` and publishes through GitHub. A module is a package (manifest, renderer `.wasm`, TS/CSS libraries, editor custom element) that reaches shared services only through the host imports of one WIT world. Those services live in `render-core`, which ships as **one artifact, `render-core.wasm`**: the server runs it in wasmtime next to the modules, and the browser's preview worker runs the same bytes through jco (DEC-1 as restated by DEC-14 D1; DEC-10). Storage sits behind a `Store` trait so S3 can replace the file system later (E4).

---

## 1. Components and packaging

### 1.1 Components

| Component | Runs in | Responsibility | Traces |
|---|---|---|---|
| **Editor service** | one native process, `127.0.0.1` only | HTTP API + long-poll change feed, session, workspace storage, module registry and wasmtime host (modules and `render-core.wasm`), site build, publish jobs, GitHub (excerpt fetch: iteration 2, DEC-15) | E1, E6, M2, P2, DEC-1, D1 |
| **Host UI** | browser tab | Vue 3 app shell, entries page (*DEC-34; it was an entry tree*), setup wizard, publish panel, local pre-flight runner (§7.6); mounts module editors | E1, DEC-4, DEC-5, D2, D11 |
| **Module editors** | host UI realm (a frame shim later) | one custom element per module, using the `editor-api` contract; a generated `<ek-form>` is the default | M1a, DEC-4 |
| **Preview worker** | dedicated Web Worker | runs `render-core.wasm` plus the module components (JS glue made by jco's transpiler) against a site snapshot | E5, DEC-1, DEC-10 |
| **Preview frame** | sandboxed iframe with an opaque origin | shows the rendered page with the real site CSS, libraries and KaTeX; media through cached capability URLs (D6) | D3, DEC-7, E5 |
| **Page runtime** | published site | `ann-focus.js`, `cite-popup.js`, `tx-refresh.js`, `list-search.js`; KaTeX's CSS and fonts only, since math is pre-rendered at build (DEC-17) | AN10–AN19, B5–B6, TR3, A3, DEC-7, DEC-17 |
| **GitHub integration** | inside the service | App manifest flow, OAuth + PKCE, tokens and permission step-down, git (git2), PR/auto-merge, repo automation | R1–R5, DEC-2, DEC-3, DEC-11, DEC-13, D14 |
| **Capture extension** (iteration 2 or later, DEC-15) | author's Chrome or Firefox | captures excerpts and posts them to the service after pairing | EX5, EX6 |

```mermaid
flowchart LR
  subgraph Browser
    UI[Host UI - Vue 3] -->|properties / events| ME[Module editor elements]
    UI <-->|postMessage| W[Preview worker: render-core.wasm + module wasm]
    W -->|HTML| F[Preview frame, opaque origin]
  end
  subgraph Service[Editor service - one binary]
    API[api: REST + change feed + session] --> ENG[engine: snapshot, publish view, build]
    ENG --> MH[module-host: wasmtime] --> RC[render-core.wasm]
    ENG --> ST[(Store: LocalFs / S3 later)]
    API --> PUB[publish] --> GH[github: git2 + REST/GraphQL]
  end
  UI <-->|REST, long-poll| API
  F -->|GET /p/cap/...| API
  EXT[Capture extension] -.->|paired token| API
  GH --> GitHub[(GitHub repo, Actions, Pages)]
```

**Host UI: Vue 3 + Vite + TypeScript (DEC-14 D2).** Vue's custom-element interop is first-class (module-editor-ui.md §1). The heavy editors are custom elements, and one generic `<ModuleEditorHost>` mounts any of them, so module authors are not bound to Vue. The editor kit is written in Lit.

**Process model.** tokio + axum. Wasmtime calls are synchronous, so they run on a bounded blocking pool, with one epoch-ticker thread shared by module and render-core Stores. One instance runs per OS user, guarded by a lock file plus a local socket (localhost-security.md A.3). `camilla open` asks a running instance for a fresh boot token, or starts one. An in-process, versioned change log feeds the long-poll endpoint (§6.3).

*Amended by DEC-22 (2026-12-14):* the epoch ticker ticks once per millisecond of monotonic time and is shared by every clone of the engine; each host keeps a clone, so deadlines can't stop while a host exists. The blocking pool has at most 4 workers and a queue of 64, and each worker's native stack is (8 + 2) × 512 KiB + 4 MiB, so a full chain of nested Stores plus render-core traps on overflow instead of aborting the process; every top-level module call runs on it. Calls on one module host run one at a time, since they share render-core's Store, deadline and frame stack; parallel builds use one host and render-core per worker.

*Amended by DEC-31 (2026-12-19):* one instance runs per **data folder**: `<data>/run/instance.lock`, held with an OS file lock that the OS releases when the process exits, so it is never stale, plus an owner-only socket `<data>/run/api.sock` (or, on Windows, a named pipe with an owner-only DACL). With the default data folder that is one instance per OS user; a run with `CAMILLA_DATA_DIR` gets its own. `camilla open` with no instance running runs the service in the foreground, as `camilla serve` does without the boot file; Ctrl-C or SIGTERM stops it, with 2 s for requests in flight.

### 1.2 Rust workspace

| Crate | Responsibility | Targets |
|---|---|---|
| `model` | stable IDs, header, entry, diagnostic and manifest types (data only, no rendering logic) | native, wasm32 |
| `render-core` | everything in §3; no I/O | wasm32 (shipped); native for `cargo test` only |
| `render-core-wasm` | component wrapper: host interfaces plus `editor`, `snapshot` and `build` exports (§3.5) | wasm32 component → `render-core.wasm` |
| `module-sdk` | guest crate: bindings, typed fields, native `MockHost` for fast unit tests | wasm32, native |
| `module-host` | packages, install, manifests, inheritance, wasmtime linker, limits, precompile cache, browser transpile; instantiates `render-core.wasm` and forwards module imports to it | native |
| `store` | `Store` trait, `LocalFs`; S3 later | native |
| `engine` | snapshot export, publish view, full build orchestration, copy-plan execution, tree output, check plan. *Amended by DEC-30 (2026-12-19):* `gather` reads `_source/`, the lock and the locked packages first, so the build itself does no I/O; git ids use `sha1`. A new crate, `media-meta` (native, no I/O), finds and strips photo metadata (§3.4) | native |
| `excerpts` | **Iteration 2 (DEC-15):** EX2/EX3 fetch, selectors, re-checks (sanitizing is render-core's `excerpt` profile). Not built in iteration 1 | native |
| `github` | App manifest flow, OAuth + PKCE, keyring, permissions, REST/GraphQL, git via **git2** | native |
| `publish` | publish view → commit (source + site) → force-push with lease → PR → auto-merge; discard and recovery | native |
| `api` | routes, session, change feed, preview bundle, capability route, embedded UI | native |
| `camilla` (bin) | CLI: `open`, `serve`, `build`, `module {new,build,pack,test,link}`, `doctor` | native |
| `xtask` | builds UI, wasm and built-in modules; runs golden and determinism suites | native |

Outside the crates: `wit/` (the `site:module` package), `modules/<name>/` (built-in modules: Rust crate, `ts/`, `module.toml`) and `ui/`, a pnpm workspace (`host`, `editor-kit`, `preview-worker`, `page-runtime`, and `site-checks`, the Playwright harness vendored into site repos; 02 §4.1, 05 B21).

**One render-core artifact (DEC-14 D1).** `render-core` is shipped and run only as `render-core.wasm`. `cargo test` compiles it natively for unit tests and debugging; that build is never shipped and never produces site output, so no native-vs-WASM comparison exists. **Layering rule:** `render-core` depends only on `model`: no I/O, clock, randomness, tokio or wasmtime, and only ordered maps or fixed-seed hashing. CI asserts that the component imports nothing at all (no WASI, no host functions). Output is byte-deterministic, so re-saving produces no git diff (§3.6).

### 1.3 One binary with embedded assets

`cargo xtask dist` builds `ui/` with Vite; builds `render-core.wasm` and transpiles it with `js-component-bindgen` (jco's transpiler core; sync instantiation, see Sources); and packs the built-in modules (`.sitemod`, §2.1). `rust-embed` embeds all of it in `api`, served `Cache-Control: immutable`. At first start the service precompiles `render-core.wasm` into its own `.cwasm` cache (§2.2). Built-in modules are written read-only to the module store. **Built-ins keep their own semver** (e.g. `core.blog@1.2.0`); the editor release that ships them is recorded beside the version in the lock (05 B20, §2.2). *Amended by DEC-31 (2026-12-19):* every build embeds the UI, debug builds included (rust-embed `debug-embed`). `/` and `/boot` are sent `no-store`; an asset whose name carries a content hash is `immutable`, and any other asset is revalidated. *Amended by DEC-32 (2026-12-19):* the browser glue isn't packed: the editor makes it in memory on first need, from render-core's embedded bytes and each package's hash-checked renderer (§2.2); `cargo xtask transpile` writes the same output for CI and debugging.

### 1.4 Installer (E6: desktop only)

| OS | Artifact | Launcher |
|---|---|---|
| macOS | universal binary in a signed, notarized `.app` (dmg); Homebrew formula | the app icon runs `camilla open` |
| Windows | signed MSI | Start-menu shortcut |
| Linux | tarball + shell installer; attested `.deb` and `.rpm` files | `.desktop` file |

`dist` (formerly cargo-dist) covers shell, PowerShell, Homebrew and MSI installers, but has no macOS pkg/dmg, so the `.app`/dmg is a custom CI step (codesign, notarytool). Signed apt/rpm repositories and winget come later (05 B22, 02 §5.3). No auto-update in v1; the security-release check is on by default (02 §5.4). A Tauri shell stays optional and doesn't change the API.

---

## 2. Module system

### 2.1 Package format and manifest

A module package is a `.sitemod` zip file:

```text
module.toml      manifest
renderer.wasm    component, world site:module/content-module (absent ⇒ inherit parent's)
schema.json      field schema, written by `describe()` at pack time
editor/          editor custom element (ES module) + CSS          (optional)
lib/             graphics libraries: ES-module bundles + CSS (M1b)
checks/          in-page check probes, one file per added check (P5b, 02 §4.4)   (optional)
assets/          icons and images the renderer references
browser/         added at install: transpiled glue + core wasm (not shipped)
```

*Amended by DEC-22 (2026-12-14):* the package is read strictly (04 M8): at most 4,096 files, 32 MiB per file and 128 MiB in total, counted while reading; nothing else at the top level, and a shipped `browser/` is refused; paths that escape, `.git`, device names, names (folders included) that differ only in case or Unicode form, a path that is both file and folder, links and other special files are refused; files the manifest names must exist. Problems are `E-PACKAGE`.

```toml
[module]
id = "me.recipe"
version = "1.2.0"
parent = { id = "core.blog", version = "^1" }   # M5: optional, single
requires-js = true                       # M7
host-api = "^0.1"                        # WIT package site:module
format = "recipe/1"                      # content format of its entries

[editor]                                 # M1a, DEC-4
mode = "generated+widgets"               # | "generated" | "custom"
element = "recipe-editor"                # absent ⇒ <ek-form> or parent's element
script = "editor/recipe-editor.js"
editor-api = 1
isolation = "none"                       # "frame" once the shim exists (SEC5)

[renderer]
wasm = "renderer.wasm"
sha256 = "…"

[limits]                                 # one budget, enforced by both hosts (§4.3)
deadline-ms = 2000                       # default 2000; at most 10000

[[libraries]]                            # M1b
name = "recipe-timer"
script = "lib/recipe-timer.js"
css = ["lib/recipe-timer.css"]
custom-elements = ["recipe-timer"]       # admitted by the `module` sanitizer profile
requires-js = true                       # one spelling everywhere (05 B25)

[header]                                 # A7: own namespace only, "<name>.<key>" (DEC-20 D1)
"recipe.serves" = { type = "integer", nullable = true }

[checks]                                 # P5; criterion ids from 02 §4.3
add = ["recipe-steps-visible"]           # probe in checks/recipe-steps-visible.js
[[checks.waive]]
check = "horizontal-overflow"            # criterion 4
scope = { selector = ".recipe-gallery" } # narrow exemption (P5d)
reason = "Gallery scrolls sideways by design"

[slots]
provides = ["entry-header"]              # inner slots its pages expose (A5)

[capabilities]                           # import list = permission list (§4.2)
imports = ["content", "site", "assets", "transclusion", "diagnostics", "parent"]
```

**Slot contributions are manifest data (A5, DEC-14 technical choice, 05 S3).** A module that adds elements to other modules' pages declares them; render-core expands one set per contributing instance. There is no contribution export and no module call to collect them. Example from `core.feed`:

```toml
[[contributions]]
name = "feed"                            # required, unique in the module (DEC-20 D8)
slot = "head-links"
item = "head-link"
rel = "alternate"
mime = "application/atom+xml"
href = "{instance}/feed.xml"             # resolved to a page-relative URL at assembly
label = "{title}"                        # the contributing instance's title part, as plain text (DEC-20 D8)
target = { modules = ["core.blog", "core.aggregator"] }

[[contributions]]
name = "subscribe"
slot = "header"
item = "link"
href = "{instance}/feed.xml"
label = "Subscribe"
icon = "module:feed.svg"
target = { modules = ["core.blog", "core.aggregator"] }
order = 100
requires-js = false
```

Contributions therefore can't depend on site data in v1. None are planned, and A5 already limits v1 to structured items that render-core renders.

**Field schema** (M1c): JSON-Schema-like, with kinds `text`, `markdown`, `annotated-entry`, `media-ref`, `entry-ref`, `transclusion`, `references` (CSL-JSON), `excerpt`, `layout`, `list`, `group`. Each field binds to a header key or a section (§5.2).

**Install-time validation:** id and semver syntax; `core.*` ids only for built-ins served from the binary (04 M11); no waiver of `blank-screen` or `broken-resources` (P5e); a reason on every waiver; check ids known (baseline table in 02 §4.3, or a probe shipped in `checks/`); header keys in the module's own namespace; contribution slots known (standard or provided by a targeted module), items well formed; the component's actual imports ⊆ `capabilities.imports`; `describe()` output equals `schema.json`; `limits.deadline-ms` ≤ 10,000; supported `host-api` and `editor-api`.

- *Amended by DEC-20 D1 and D8 (2026-12-13), with the phase 05 PR's proposals:* also refused at install:
  - an id other than `<scope>.<name>` (two segments of `[a-z][a-z0-9-]{0,31}`), or whose `<name>` is a well-known header field;
  - unknown manifest keys, and file paths (`renderer.wasm`, `editor.script`, library `script` and `css`) that aren't `SafePath`s;
  - header keys other than `"<name>.<key>"`, and any header keys when `<name>` equals an ancestor's namespace;
  - check ids outside `[a-z][a-z0-9-]{0,63}`, reusing 1–16, or repeated in the chain; a waiver of anything but criteria 1–12 or an id added in the chain (13–16 are `core.blog` probes, not baseline);
  - a contribution without a `name` unique in the module, a `head-link` outside `head-links`, a `rel` other than `alternate`, `author`, `license` or `me`, or an `href` that isn't page-relative, `{instance}` followed by `/`, `?`, `#` or nothing, or `https://` (never a leading `/` or `//`, and no `\`, whitespace, control or markup characters); a near miss of a standard slot name (other unknown slots warn);
  - a `custom-elements` name that isn't a valid HTML custom element name, or is one of the eight reserved names (04 M6);
  - `deadline-ms` outside 1–10,000, a root module without `[renderer]`, `isolation = "frame"`, and a `core.*` id from a package or a dev link (04 M11).

  A waiver without `scope` is page-wide; `scope = { selector }` is an element exemption. "Re-enable" (§2.4) and "loosen" (P5c) have no manifest syntax yet. Contributions default to `requires-js = false`.

- *Amended by DEC-22 (2026-12-14):* install stops at the first refusing step: read the package; resolve the chain without the lock, taking the highest installed match (`E-MODULE-CHAIN`); the manifest checks; actual imports ⊆ `capabilities.imports` (`E-MODULE-IMPORTS`); `describe()` equal to `schema.json` as JSON (`E-MODULE-SCHEMA`); store and register. `describe()` runs without a parent, so a child's `parent.describe` gets the `E-MODULE-NO-PARENT` stub. A module without its own renderer skips the import and describe checks. Different bytes under an installed id and version are `E-MODULE-HASH`; a component that won't compile is `E-PACKAGE`.

**Waivers are read-only in the editor.** They live in the hash-locked manifest, so the module management screen shows them but can't change them, except for dev-linked modules (`module link`), whose manifest the author edits in place (05 B28, 03 Design 19).

### 2.2 Installation, discovery and the site lock (M2, D8)

- **Install root:** the per-user data directory (e.g. `$XDG_DATA_HOME/camilla`), reached only through the `Store` namespace `modules/` so E4 can map it to S3. Layout: `modules/<id>/<version>/…`.
  - *Amended by DEC-20 D5 (2026-12-13):* one site per data folder; its layout is in §5.3.
  - *Amended by DEC-22 (2026-12-14):* the package is kept unchanged at `modules/<id>/<version>/package.sitemod`. The lock's `sha256` is that file's hash, and every load re-hashes it and reads it in memory (04 M11). render-core is compiled through the same cache.
- **Install:** unpack, verify hashes, validate, precompile (`Component::serialize` into the editor's own cache, deserialized only from that cache), transpile for the browser. **Cache rules (DEC-16, S15):** `Component::deserialize` is `unsafe` (a modified file can run arbitrary code), and wasmtime checks only its major version and ignores NaN canonicalization. So the cache key is the component's sha256 + the full wasmtime version + `Engine::precompile_compatibility_hash` + the editor version, `ModuleVersionStrategy::Custom` is set to the same versions so wasmtime rejects artifacts from any other build, and entries are written to a temp file and renamed into place, never rewritten.
  - *Amended by DEC-32 (2026-12-19):* transpiling refuses, with `E-MODULE-TRANSPILE`, a renderer jco can't transpile without rewriting its core wasm, an import outside `site:module/`, a core module with a memory it doesn't export, and a core name jco would write into the glue unsafely. The editor makes the glue in memory from the hash-checked package; it isn't stored.
- **Discovery:** at start, scan `modules/*/*/module.toml` into the registry. **Dev links** (`module link <dir>`) point at a build directory that is watched and hot-reloaded into open previews.
  - *Amended by DEC-20 D8 and D9 (2026-12-13):* a dev link to a `core.*` id is refused, and a Save is refused while any entry uses a dev-linked module, which has no lock row.
  - *Amended by DEC-22 (2026-12-14):* the scan reads the `module.toml` inside each `package.sitemod`, and skips with a diagnostic any package in the wrong folder, unreadable, or claiming `core.*`.
- **Site lock (DEC-14 D8):** the repo stores `_source/_site/modules.lock`, not module packages. One row per module the site uses, parents included: `{id, version, sha256, source}` where `source` is `"package"` or `"builtin"`; built-in rows add `editor = "<editor version>"` (05 B20). Missing or mismatched modules raise an install prompt that shows the hash and source (04 M11). `_`-prefixed paths under `_source/` are reserved for system files, so no entry path starts with `_`.
  - *Amended by DEC-20 D9 (2026-12-13):* built-in rows keep `sha256`, the embedded package's hash, and `source = "builtin"` goes with exactly the `core.*` ids.
  - *Amended by DEC-22 (2026-12-14):* with a lock row for a parent id, the chain uses exactly that version, with no fallback. A malformed lock is `E-MODULE-LOCK`, and a mismatch names the id, version, source and full sha256 the lock asks for.

### 2.3 Versioning and compatibility

| Axis | Rule |
|---|---|
| Module | semver, built-ins included; a major bump means the field schema or content format changed incompatibly |
| Entry → module | header `module = "core.blog@1"` (id + major); the lock pins the exact version; an upgrade within a major rebuilds the site (every Save is a full build anyway, D5). *DEC-20 D1: the value is `<id>@<major>` with a plain integer major, checked by the site layer* |
| Content format | `format = "blog-entry/1"` (spec §1.3); a format major bump needs an optional `migrate` export (later); v1 refuses with a diagnostic |
| Host API | WIT `site:module@0.x`; the host supports the current and previous minor through adapters |
| Editor API | integer `editor-api`; unsupported versions are refused |
| Side by side | several versions can be installed; a site uses exactly one per id |

### 2.4 Inheritance resolution (M5, M6, DEC-9)

At load the host builds the parent chain, rejecting a missing parent, an unmet range, a cycle, or depth > 8, and folds an **effective manifest** from the root ancestor down:

| Element | Rule |
|---|---|
| Field schema | child may add fields and override labels, defaults, widgets; never change a type or remove a field (delegated parent calls would break) |
| Renderer, editor element | own if present, else the nearest ancestor's; an editor may subclass the parent's element |
| Libraries, slots, contributions | union, ancestors first; a same-name library is replaced by the child's |
| Assets | `module:` lookups try the child, then ancestors; ancestors never see the child's assets |
| `requires-js` | inherited; a child may set `false` only with its own renderer |
| Checks | inherited; the child may add, waive with a reason, or re-enable. *DEC-20 D8: "re-enable" is deferred; added ids are unique in the chain* |
| Header namespaces | *DEC-20 D1:* a child may use its ancestors' namespaces, inheriting their declarations and never retyping them; a child whose own namespace equals an ancestor's declares no keys |
| Limits | the child's own, else inherited |

At run time each module in the chain is a **separate instance in its own Store**. The host wires the child's `parent` import to the parent instance's `renderer` export, and so on up. No interface lets a parent reach a child (M6).

*Amended by DEC-22 (2026-12-14):* folding lives in the `model` crate. A chain longer than 8 is `E-MODULE-CHAIN` at install and `E-MODULE-DEPTH` at a call. For a module without its own renderer, the renderer's parent is the renderer owner's parent, so the owner's code doesn't run twice. The field-schema row waits for a schema format; until then nothing is folded for it.

### 2.5 Lifecycle

| Stage | When | Who | Result |
|---|---|---|---|
| install / load | user action / startup | module-host | registry entry, effective manifest, compiled code |
| `describe` | pack (writes `schema.json`), load (verify) | export | schema, default instance |
| `validate` | every edit (worker), every build | export | diagnostics; errors block publish |
| `render` | preview, build | export | `output`: at most one page plus aux files |
| contributions | every assembly | render-core, from manifests | slot items (A5) |
| uninstall | user action | module-host | refused while instances use it |

Every export is a pure function of (instance, read-only site view): no clock, randomness or state between calls.

*Amended by DEC-22 (2026-12-14):* uninstall is refused with `E-MODULE-IN-USE` while entries use the module (up to five are named) and for built-ins; it deletes the package first, then the rest of the version folder. Built-ins are added either with every install check or, for `register_builtin`, with the manifest checks only; install refuses dev links.

### 2.6 Instance model (M3)

- **Every instance is an entry**: one source file whose header names the module. The default SPA instance is the root entry `_source/index.md`, created by setup (W1).
- `render` returns an `output`: `page` (at most one, at `site/<path>/index.html`, R6) and `aux-files`.
- **PROPOSAL:** an instance may emit **auxiliary non-HTML files** into its own output folder (e.g. `feed.xml`). They aren't pages, so M3 holds. Names are one segment ending in `.xml`, `.json` or `.txt` (04 M8). **Reserved host names** (`index.html`, `index.json`, `fragments.json`) are refused (05 B26): render-core writes `index.json` for a page that declares a `search-index` query, and `fragments.json` for an entry with anchors. *Amended by DEC-22 (2026-12-14):* the name check also runs at the host boundary: `render` fails with `E-AUX-NAME` before render-core sees the output. Reserved names are compared after case folding. *Amended by DEC-25 (2026-12-17):* page assembly checks each aux file's name again and its 16 MiB cap, and refuses with `E-AUX-CONTENT` an `.xml` file a browser could run script from: a declaration of the XHTML, SVG or MathML namespace in scope, a prefix bound to `""`, a processing instruction whose target starts with `xml`, a DOCTYPE, an encoding other than UTF-8, or XML that isn't well-formed (ARCHITECTURE_NOTES DEC-25). render-core makes `fragments.json` with `build.fragments(id)` (§3.5). *Amended by DEC-30 (2026-12-19):* the module host refuses an output past its caps before render-core sees it (§4.3). The host writes a page's aux files and `index.json` only after its `assemble-page` succeeded, and `fragments.json` in the page folder `assemble-page` returned, all as SafePaths in one output tree. `.xml` aux files get no byte order mark: GitHub Pages serves them as `application/xml` with no charset, XML defaults to UTF-8, and `E-AUX-CONTENT` refuses any other encoding.
- Other content comes in only through host imports: queries (A2) and transclusion (TR). Composite members are iteration 2 (§10).

### 2.7 Built-in modules (iteration 1)

| Module | Reqs | Parent | requires-js | Output | Notes |
|---|---|---|---|---|---|
| `core.spa` | S1, D1–D3, W1 | none | **no** (DEC-14 D7) | root page | WYSIWYG element with hero, layout, footer. Hero, layout and footer render as usable static HTML; the libraries `spa-hero`, `spa-layout`, `spa-footer` (D2) enhance when JavaScript runs. A contribution that requires JavaScript can't be placed on it (A5) |
| `core.blog` | B1–B6, AN1–AN20 | none | yes (AN20) | page per entry | element wraps Tiptap (DEC-6), loads/saves through `render-core.wasm` (DEC-8); `render` calls `content.annotated` |
| `core.aggregator` | A1–A3 | none | no | page + `index.json` (host-written) | full list in the HTML; `list-search.js` adds search, filters, "No entries found."; query-based |
| `core.feed` | A4, A5 | none | no | no page; `feed.xml` | contributions declared in its manifest (§2.1): a `head-links` alternate link and a `header` feed link |

`core.multipart` and `core.minibook` (M3's examples) are deferred to iteration 2 (DEC-14 D4); see §10. Iteration 1 still ships what A6a–d need for them later: stable IDs, tags, typed properties (`series`, `part`) and read-only site queries.

### 2.8 Authoring a user module (M4)

`camilla module new recipe --parent core.blog` scaffolds a Rust `cdylib` on `module-sdk`, a `ts/` directory (editor, libraries and check probes; the author brings Node and a bundler) and a `module.toml`.

```rust
use module_sdk::{prelude::*, content, parent};

struct Recipe;
impl Renderer for Recipe {
    fn render(inst: Instance) -> Result<Output, Vec<Diagnostic>> {
        let f: RecipeFields = inst.fields()?;                    // typed from the schema
        let mut out = parent::render(&inst)?;                    // delegate (M6)
        let page = out.page.get_or_insert_with(Page::default);
        page.main += &content::markdown(&f.method, Profile::Block, None)?;
        page.libraries.push("recipe-timer".into());
        Ok(out)
    }
}
export_module!(Recipe);
```

`module build` runs `cargo build --target wasm32-unknown-unknown`, wraps the result as a component (`wit-component`, in-process), runs `describe` to write `schema.json`, and checks the imports. `module pack` makes the `.sitemod`. `module test` runs golden fixtures in wasmtime against the real `render-core.wasm` with the manifest's budget; this is the authoritative test. `cargo test` runs natively against `MockHost` for fast feedback only. `module link` gives hot reload.

*Amended by DEC-22 (2026-12-14):* `Instance::fields::<T>()` reports `E-FIELDS` when the header doesn't fit; `MockHost` reports `E-MOCK-HOST`, and its `without_parent()` answers `describe` with `"{}"`. module-sdk allows `unsafe_code` only in its generated `bindings` module and in the module `export_module!` emits.

---

## 3. render-core (DEC-1/D1, DEC-7, DEC-8, DEC-10)

### 3.1 Responsibilities

| Area | What it does | Traces |
|---|---|---|
| Envelope | **PROPOSAL:** every entry format reuses the approved envelope (TOML front matter + named `::: part`s); each format lists its parts. New parts (`references`, `excerpts`) come with **spec draft 3 (approved, DEC-15)**. Iteration 1 parses and validates the `excerpts` part per the approved spec, but does not fetch, sanitize or render excerpts (iteration 2). *Amended by DEC-27 (2026-12-17), as spec §7.5 says:* iteration 1 also renders stored captures, and checks their HTML with the `excerpt` profile's `assert_policy` (`E-EX-UNSAFE`); fetching and sanitizing new captures stay in iteration 2 | A7, spec §1.3, D3 |
| Markdown | CommonMark + GFM + the §1.8 math tokenizer; profiles inline, block, note, fragment; atoms with byte ranges (spec §1.7). **Parser (DEC-16, S13): pulldown-cmark** (offset iterator). The §1.8 `$`/`$$` tokenizer is render-core's own, runs in linear time, and plugs in through a two-pass mask (parse with math off, mask formula bytes, parse again). No GFM autolink literals; title, subtitle and notes use the inline profile only; an HTML block is one atom; task-list markers are syntax. The canonical serializer escapes `\[^` in title, subtitle and body, so no footnote definition forms there (spec §1.6). A single leading BOM is stripped before parsing (§7.5). *Amended by DEC-21 (2026-12-13):* on input the canonical serializer never writes, render-core follows the reference checker (spec §1.3, §1.6–§1.8): block syntax in title and subtitle is literal, Python's whitespace and digit classes in the `$` rules, only a formula's interior is masked, so its delimiters stay visible to emphasis flanking | B2, AN8 |
| Annotations | the approved spec (draft 2) in full: tokens, positions, validation, numbering, segments, markup, canonical serializer, editor model JSON; plus the approved draft-3 additions | AN1–AN20, DEC-8, D3 |
| Citations | CSL via **Hayagriva** (official CSL styles; ~100 bundled, incl. APA and Chicago). References are CSL-JSON items in the entry's `references` part (§5.2; the CSL-JSON mapping is a spike item). render-core assigns b-numbers (B5: same source + locator reuses, a new locator gets a new number in short form); APA in-text "(Smith, 2020)" (B6). Emits markers with pop-up text, the "Citations" endnote list (05 B31) and the bibliography; `cite-popup.js` does hover/tap/focus/Escape; without JS a marker is a link to its endnote **Hayagriva rules (DEC-16, S14):** builds for wasm32 with no imports; only APA 7 and Chicago notes-bibliography are built in; styles and locales load once per instance; APA's `cite-group-delimiter` is set to ", " so repeated authors collapse as spec §7.3 shows; CSL-JSON date ranges are rejected as `E-REF-SYNTAX` before Hayagriva sees them (they panic); locator labels map to CSL locator types; render-core formats the output itself (no inline `style`); the CC-BY-SA 3.0 notice of the bundled styles ships with the editor. *Amended by DEC-27 (2026-12-17):* hayagriva =0.10.1 with the features `archive` and `csl-json`, and every archived locale. Chicago is used until a site config is loaded; a style that can't load is `E-CITE-ENGINE`. From the element tree render-core writes only `<i>`, `<b>`, `<sup>` and `<sub>`, and URLs stay text. In APA it puts "; " back before a member that shows its names, and takes a citation whose grouped member Hayagriva leaves empty from a run with grouping off. Caps in §4.3 | B4–B6 |
| Sanitizer | **one sanitizer, `sanitize(html, profile)`, applied where bytes enter** (DEC-14 technical choice, 05 S6): `module` (module output at the host boundary; manifest custom elements allowed), `excerpt` (iteration 2: captures and pastes, at ingestion; stored clean and cleaned again at render, since the repo can be hand-edited) and `svg` (uploaded SVG, likewise). Allowlist (ammonia/html5ever style): standard elements, ARIA, `data-*` where the profile allows; never `script`, `style`, `on*`, `iframe`, `javascript:`. **Reserved runtime vocabulary** (`data-tx-*`, `data-ann*`, `data-requires-js`, `data-field`, classes `tx`, `ann-*`, `math`) is stripped by `excerpt` and `svg`. In iteration 1 the `module` profile allows it, because module output embeds render-core's own annotation markup (SEC5, 05 B10); before third-party modules, host markup moves to placeholders (`<site-frag>`, like `<site-slot>`) and `module` strips it too (04 M6). render-core's own templates are not re-sanitized; the final pass only asserts policy (§3.2 step 7). *Amended by DEC-26 (2026-12-17):* built on html5ever =0.40.1 for HTML, parsed as a `<body>` fragment, and roxmltree =0.21.3 for SVG files, parsed as XML with no entity expanded; not ammonia. `sanitize` and `assert_policy` are render-core functions, not WIT. No profile allows MathML or `style` yet; a disallowed HTML element is unwrapped, and a disallowed SVG element (other than `a` and `switch`, which are unwrapped) or MathML goes with its contents; every profile refuses `//` and root-relative URLs; `<a rel>` loses `opener`. An SVG file that isn't well-formed, has an internal DTD subset or has another root is `E-SVG`. Caps in §4.3; the full policy in ARCHITECTURE_NOTES DEC-26. *Amended by DEC-27 (2026-12-17):* stored captures render in iteration 1, and `excerpt` checks them at render (spec §7.5) | SEC5, EX4, A5 |
| SiteIndex | entries by stable ID, path, header, tags, typed properties; queries; anchors; reference graph; asset metadata. **One code path:** always loaded from a snapshot (`snapshot.load`), on the server and in the browser. *Amended by DEC-21 (2026-12-13):* the snapshot is versioned JSON of raw sources (entries, `config.toml`, `modules.lock`, manifests, the `_source/`-prefixed file list) and render-core parses them; deltas are atomic and leave the state a full reload would; a failed `load` keeps the previous state. Entries without an `id`, and later duplicates of one (`E-ENTRY-ID-DUP`, first by path wins), are absent from `get`, `find` and `header`. Query rules, entry summaries and header JSON are in DEC-21 | A2, A6, A7 |
| Publish view | in the Publish profile, entries with `draft = true` are absent from the SiteIndex, so no module, query, feed or index sees them; render-core also reports which `_source/` files the commit may carry (§5.1). *Amended by DEC-21 (2026-12-13):* in the Publish profile, entries with E-ENV or E-HEADER-TYPE are absent too, and `build.publish-view` fails closed on them: it returns the errors and no file list. It carries published entry files, `_source/_site/**`, the config's `default-image` and the media published entries use (images in title, subtitle, body and notes; the header `image`), resolved as §3.4 says. *Amended by DEC-27 (2026-12-17):* also the `copy` files that a placed excerpt's stored HTML uses; `omit` items, unused items and captures that aren't placed stay local. *Amended by DEC-35 (2026-12-25):* an entry is a draft when it has `draft = true` or its file is under `_source/_drafts/`; the publish view refuses to carry anything from that folder | D9, R3 |
| Contributions | expands the manifests' `[[contributions]]` per contributing instance, filters by target and `requires-js`, orders them (§3.2 step 2) | A5 |
| Page assembly, transclusion, assets | §3.2–§3.4 | A5, AN20, M7, TR, R6, R7 |
| KaTeX | TeX passes through in `.math` (spec §3.5); a formula budget on nesting depth and length (`E-MATH-BUDGET`, limits set in phase 06; *DEC-21: 8,192 bytes of TeX and 64 levels, spec §2*); the site build pre-renders each `.math` element with the pinned KaTeX (0.18.10, 04 M16) and adds KaTeX's CSS and fonts only to pages with math (§3.2) | DEC-7, DEC-17 |
| Search index | host output `index.json` `{id, url, title, subtitle, date, tags}` for a page whose module returns a `search-index` query; Pagefind later for full text. *Amended by DEC-30 (2026-12-19):* `assemble-page` returns it as `assembled.index`, from the publish snapshot (drafts absent), in the query's order and capped like `site.find`, with URLs relative to the page; `E-BUDGET` past 16 MiB | A3 |
| Diagnostics | one type: code, severity, location (entry, part, range), origin (`render-core`, `module:<id>`, `host`). *Amended by DEC-20 D2 (2026-12-13): code, severity, message, entry?, part?, field?, range?, origin. `range` is a byte range in the part's stored source. Severity is authoritative: the host refuses a module diagnostic whose `E-`/`W-` prefix disagrees with it. The host sets `origin`*. *Amended by DEC-21 (2026-12-13):* `range` counts bytes in the file as stored (before CRLF normalisation and the L1 unescape), from the part's first content byte, or from the file's start when no part applies. render-core attributes a module's reports through `enter-call`/`exit-call` and turns a mismatched prefix, a report outside any call, or an unmatched `exit-call` into `E-MODULE-DIAGNOSTIC` | AN6, SEC5 |

**Citation markers.** The marker syntax is fixed by **spec draft 3 (approved, DEC-15)**: the image form `![locator](cite:key)`, with references kept per entry and adjacent APA citations merged into one parenthetical (Chicago keeps one b-number each). A citation is one indivisible inline atom: an annotation boundary can't fall inside it (E-ATOM), and AN4 keeps citations out of notes. The image atom with reserved schemes (`cite:`, `tx:`, `ex:`) follows 05 S10.

### 3.2 Page assembly

1. **Sanitize the module's `page`** with the `module` profile (§3.1). Inner slots in `main` are `<site-slot name="…">` placeholders declared in `slots.provides`.
2. **Fill slots.** The standard slots are, once and for all: `head-links`, `header`, `after-entry`, `footer` (05 B24); modules may add inner slots. Contributions come from manifests (§2.1) and are filtered by target. A `requires-js` contribution on a page whose module doesn't require JavaScript is dropped with a warning (A5, M7). Order: the author's override (`config.toml [slots]`, which can also hide or move), then declared `order`, then module id. v1 items are structured (`head-link`, `link`) and rendered by render-core templates; no raw HTML (A5).
   *Amended by DEC-20 D8 (2026-12-13):* ties break on `order`, then module id, instance path and contribution `name`, which also identifies a contribution for the author's overrides. No target means every page; a target matches the module and its descendants. `head-link` goes only in `head-links`; `{title}` is the contributing instance's title part as plain text.
3. **Head (AN20, N-META):** title, description, Open Graph, canonical URL (configured origin + path; *DEC-20 D10: the config's `url` plus the page's path*), `lang`, alternate links.
4. **Noscript (M7):** driven by the **manifest**, not by scanning output (05 B10). If the page's module declares `requires-js`, render-core puts `data-requires-js` on the root element of the module's page part (for `core.blog`, the spec's `<article class="ann-entry" …>`, which already carries it) and adds the head `<style>` and body notice (spec §3.9).
5. **URLs (DEC-14 technical choice, 05 B9):** every internal URL is **page-relative** (`../../shared/…`), so the same `site/` works at `https://<login>.github.io/<repo>/` before the custom domain is live. Only canonical and Open Graph URLs use the configured origin. Library names resolve to hashed `shared/…` files, deduplicated across the chain; runtime scripts and KaTeX only when used.
6. **Assets:** rewrite references, emit the copy plan, add `width`/`height` (§3.4). *Amended by DEC-30 (2026-12-19):* split between render-core and the host. Assembly's step 1 gives every `<img>` in `main` but the first `loading="lazy"`, fills `width` and `height` from the snapshot for the entry's media and its chain's module assets, and warns `W-IMG-SIZE` or `W-VIDEO-SIZE` for a picture or video still without both. The copy plan comes from `build.copy-plan(id)`, called after the module renders and before `assemble-page`. The host passes each copied `_source/` file and the default image as `media:` keys, then copies the files (§3.4).
7. **Policy assertion:** `assert_policy` re-checks the whole body against the policy and fails with **E-POLICY** if sanitizing would change anything (template bugs become errors instead of being patched silently); duplicate IDs are rejected. *Amended by DEC-26 (2026-12-17):* `assert_policy` checks the body's contents as a `<body>` fragment, not the page with its head. It names the first change sanitizing would make, with its line, and also refuses markup whose tree changes when written out and read back. `sanitize` keeps the first of duplicate ids; `assert_policy` refuses them.
8. **Check plan entry:** per page, the effective checks (ids from 02 §4.3), page-wide waivers `{check, module, reason}` and scoped exemptions `{check, selector, module, reason}`. Exemptions live **only in the plan**; no attribute marks exempt elements (05 B13). Also recorded: `requires-js`.

*Amended by DEC-34 (2026-12-24):*
- **Sections:** on `core.blog` pages, assembly adds section ids, the contents list and the side contents (spec §3.11). This comes before math is pre-rendered, since a heading can hold a formula, and before step 7, which refuses duplicate ids.
- **Light and dark:** every page follows the system setting through `prefers-color-scheme`. A small script from `shared/`, loaded in the head before the page paints, applies a choice the reader made with the switch. The choice is kept in `localStorage`, holds only `light` or `dark`, and is written only when the reader uses the switch. Without scripts or storage (as in the preview and pre-flight frames, whose origin is opaque) the page follows the system and the switch isn't shown.

*Amended by DEC-35 (2026-12-25):*
- **Forward pages:** a new export, `build.forwards()`, returns the pages for the former addresses (§5.1) that no published entry uses, and the host writes each at `<old address>/index.html`. The page has the site's CSP, no script, a canonical link to the entry's page, `<meta http-equiv="refresh" content="0; url=…">` with a page-relative URL, and the sentence "“Title” from Month Year moved to /address". It always names the entry's current page, however often the entry moved. If two published entries list one address, the newer entry (by ID) gets it.
- **Moved-post strip:** a page whose entry has `moved_post` gets the same sentence above its header, while the named entry is published and lists this address in its `aliases`. "from Month Year" is left out when that entry has no date.

**Math pre-rendering (DEC-17).** Pages with math get their `.math` elements rendered with the pinned KaTeX and the 04 M16 options, and KaTeX's CSS in head; no KaTeX script ships. Open, to settle before phase 18: whether KaTeX runs in a JavaScript engine embedded in `camilla` or in the editor's browser, and where the step sits relative to step 7, since KaTeX's output carries inline `style`, MathML and SVG that the policy must account for (04 M7, M16). The preview frame (§1.1) may keep rendering math in the browser.

**Waivers on combined pages (A5), PROPOSAL:** the page module's waivers apply page-wide. Contributions can't waive; they may carry element-scoped exemptions inside their own slot, reported under the contributing module.

*Amended by DEC-25 (2026-12-17); details in ARCHITECTURE_NOTES DEC-25:*
- **Inputs:** `build.assemble-page` takes the module's `output` and the host's table of shared files, by key (`lib:`, `rt:`, `katex:css`, `media:`), with the paths it will publish. It returns the page's folder, the document, its check-plan entry, the shared files it uses and warnings. Publish snapshots only (`E-ASSEMBLY-PROFILE`).
- **Step 1:** the page part is sanitized with the module chain's custom elements. Assembly also checks aux files (§2.6).
- **Step 2:** `config.toml [slots]` takes `hide`, `move` and `order`, keyed `<module-id>/<name>`. An override that names nothing published gives `W-SLOTS-OVERRIDE`. An item that needs JavaScript is left off a page whose module doesn't require it (`W-SLOT-NEEDS-JS`). On a page whose module does, the item's `<li>` gets `data-requires-js`, so the noscript style hides it. An `href` is checked again after expansion (`W-SLOT-HREF`), and `{title}` in an `href` is one percent-encoded segment.
- **Step 3:** canonical and `og:url` are the config's `url` plus the page's path. The CSP comes right after `charset`.
- **Step 4:** on other pages, `data-requires-js` is removed from the module's part. On a requiring page, a part with several roots or bare text is wrapped in a `<div>`.
- **Step 5:** a shared file the page needs but the table lacks is `E-ASSEMBLY-RESOURCE`. An unknown library, or one with `requires-js` on a page that doesn't require JavaScript, is `E-ASSEMBLY-LIBRARY`. Step 6 is the host's, in phase 13.
- **Step 7:** covers the header, the contents of `main` and the footer together. The wrapper tags and the notice come from templates; a script tag's `src` is the page-relative URL of a host path under `shared/`, percent-encoded and escaped; the head's contributions pass the install rules again. The skeleton is structure only until Designs 7 and 22.
- **Size:** the assembled page is `E-BUDGET` over 16 MiB.
- **Step 8:** the entry is `{page, module, requires_js, checks, waivers, exemptions}`. Waivers are checked again (`E-ASSEMBLY-WAIVER`). Exemptions carried by contributions wait for phase 27.

### 3.3 Transclusion (TR1–TR6)

- **Anchors (TR6):** zero-width start/end markers in the L2 token layer, under the same atom rules as annotation markers (E-MATH, E-CODE, E-ATOM); a block anchor is a range covering the block; IDs unique per entry. The token syntax is part of **spec draft 3 (approved, DEC-15)**; 05 S10 proposes `[]{anchor-start=ID}` … `[]{anchor-end=ID}`. HTML IDs or block attributes can't express ranges across blocks.
- **Addressing:** a `transclusion` field (or the body embed defined by draft 3) holds `entry-id#anchor-id`. Stable IDs survive moves, and only entries can be named, so sources are same-site by construction (TR4).
- **Build (`transclusion.embed`):** render-core renders the anchored range with the **fragment profile** (*DEC-21: it parses like `block`*) (no annotation wrappers, numbers or note links; math passes through; citations become text) and returns `<div class="tx" data-tx-src="../../blog/on-margins/" data-tx-anchor="a1" data-tx-hash="sha256-…">COPY</div>` (TR5), with a page-relative source. A missing source yields the TR2 message plus `W-TX-MISSING`, shown in the editor too. *Amended by DEC-28 (2026-12-17):* `data-tx-hash` is `sha256-` plus the lowercase hex SHA-256 of the copy, and `div.tx` also keeps `data-tx-entry`; `data-tx-hash` comes only with a copy, and `data-tx-src` with a copy or when the anchor alone is missing. Citations become `<cite>` in the short in-text form, keeping CSL's `<i>`; a nested transclusion stays `p.tx-ref` until a design gives its link text; raw HTML in a copy goes through the `module` sanitizer. A missing entry or anchor, a draft, a source with errors or a copy over a citation or sanitizer limit gives the TR2 message, and `W-TX-MISSING` goes to the open call, credited to render-core: a module can't report it. In the publish profile the warning reads alike for a draft and a missing entry (04 T4.7). `content.markdown`, and `content.annotated` without a loaded site, leave the placeholder. Copies are cached for one top-level call; there is no embed cap (§4.3). *Amended by DEC-30 (2026-12-19):* in a copy, a relative `img src` becomes `data-tx-src` followed by the `src`, so it names the file the source page publishes, never one in the embedding entry's folder (04 M12(a)). A picture with neither `width` nor `height` gets the source file's size. URLs, absolute paths and fragment-only `src` stay, and so do links, `srcset`, `video` and `source` (open, phase 28). `data-tx-hash` stays the hash of the copy as `fragments.json` holds it (spec §7.1).
- **Source side:** a page with anchors gets the host output `fragments.json` (`{anchor: {hash, html}}`) in its folder. *Amended by DEC-25 (2026-12-17):* render-core makes it with `build.fragments(id)`, one entry per call (§3.5). Copies drop raw HTML's `id` and `name` and the runtime vocabulary render-core's copies never write (04 T4.5), and each copy passes `assert_policy`, since `tx-refresh.js` inserts copies outside assembly. *Amended by DEC-30 (2026-12-19):* `fragments.json` keeps a copy's pictures relative to the source page. `build.fragments` fails with the entry's errors when its source holds an anchor token and its analysis has errors, so an anchored page is never published without `fragments.json`.
- **Runtime `tx-refresh.js` (TR1, TR3):** resolves `data-tx-src` against `location` and refuses anything that isn't the page's own origin (04 M7, 05 B9); fetches each source's `fragments.json` once, through the HTTP cache; swaps the copy only if the hash differs (TR5); 404 or missing anchor → TR2 message; network error → keep the copy. Space reservation is DEC-12 check 16 (02 §4.3). Without JS the copy is the content. *Amended by DEC-30 (2026-12-19):* it must rebase a relative `img src` in a fetched copy against `data-tx-src`, as the build does (phase 28).
- **Editor:** inbound anchor references in the SiteIndex drive the warning before a used anchor is renamed or deleted (TR6). Every Save rebuilds the whole site (D5), so every copy is fresh at publish; live refresh covers changes between Saves. *Amended by DEC-28 (2026-12-17):* the SiteIndex keeps each entry's `tx:` references, and render-core's `inbound(id, anchor)` scans them when asked, with no inverse map, so it is called once per request. It isn't a WIT function yet (phase 14). *Amended by DEC-31 (2026-12-19):* it is now `editor.inbound(id, anchor: option<string>) -> list<inbound-ref>`, `inbound-ref` being `{path, id?, anchor}`, exported by render-core's world only (§3.5). `move` and `delete` answer 409 with its result (§6.1). *Amended by DEC-35 (2026-12-25):* `inbound` also lists ordinary links: `entry:ID` links (spec §7.9), and addresses on this site that lead to the entry, former ones included. Each result says whether it is a link or an embed, and drafts are included. Only `delete` and `unpublish` ask about them (§6.1); a move breaks neither.

### 3.4 Asset pipeline (R6, R7)

- **Entry media:** resolved relative to the entry's source directory (missing = error) and copied into `site/<entry>/` for each published entry that uses it (R6). Output-name collisions are errors. render-core has no file access on either side: it emits a copy plan, and the host executes it within `SafePath` rules (04 M8). *Amended by DEC-21 (2026-12-13):* a destination loses its query and fragment and is percent-decoded, then checked again; a scheme, a leading `/` or `\`, or `..` above the entry's own directory is refused, while subfolders are allowed (R6). The publish view (§3.1) and the copy plan use the same resolution, so what is committed and what is copied agree. *Amended by DEC-30 (2026-12-19):* only media are copied, by extension, case-insensitively: images (`png jpg jpeg gif webp avif svg heic heif`), video (`mp4 webm`), audio (`mp3 m4a ogg wav`) and `pdf`. This covers Markdown images, the header `image`, excerpt `copy` files and module assets. Anything else is `E-MEDIA-TYPE`, so none of the names the build writes can be a copy. Two sources on one destination, case-folded, are `E-MEDIA-COLLISION`. The host checks each copy again (`E-MEDIA-COPY`), and the commit also carries every `_source/` file a copy published.
- **Module assets:** `module:<path>`, child first then ancestors (M5) → `site/shared/m/<id>/<version>/…`. Libraries, runtime, KaTeX → `site/shared/…`, content-hashed, deduplicated. *Amended by DEC-30 (2026-12-19):* a module asset keeps its package path under `shared/m/<id>/<version>/`, and an `.xml` one is refused (`E-MEDIA-TYPE`). Library files are `shared/lib/<module-id>/<name>.<hash12>.<ext>`, where `<hash12>` is the first 12 hex digits of the file's SHA-256. The site's default image is published once, as `shared/media/<name>.<hash12>.<ext>`.
- **Confirmed (DEC-15; adopts R7's suggestions):** `width`/`height` from image headers (`imagesize`, pure Rust; the browser reads them from the snapshot), `loading="lazy"` except on the first image in `main`, a warning on files over 1 MB (confirmed, DEC-15). Video needs an author-supplied aspect ratio in v1. No resizing (R7). *Amended by DEC-30 (2026-12-19):* built as §3.2 step 6 says; `W-VIDEO-SIZE` flags a `<video>` without `width` and `height`. An SVG's size is its root's `width` and `height` in plain numbers or `px`, else its `viewBox`; a raster image's size is turned by EXIF orientation 5–8 or a HEIF quarter turn. The large-file warning is `W-MEDIA-LARGE`, for an image in `site/` over 1 MiB (02 §2.6).
- **Location and camera metadata (DEC-14 D10, R7 as amended).** The service (not render-core: this is I/O) scans images at upload and again at pre-flight for EXIF GPS, XMP/IPTC location, owner names and camera or lens serial numbers. It warns, and offers **"Strip location and camera data"**: a lossless rewrite that removes those metadata fields and leaves pixels and orientation untouched, applied to the source file in the workspace. Nothing is stripped without the author's choice.
  - *Amended by DEC-19 (2026-12-13), spike S12:* works losslessly in pure Rust for JPEG, PNG, WebP and HEIC. The rewrite is field-level: only the sensitive EXIF entries, XMP properties and IPTC datasets go, at the same length; for HEIC the Exif and XMP item payloads are overwritten in place, so no `iloc` offset moves. Pixels and coded image data stay byte-identical; orientation (EXIF, and HEIF `irot`/`imir`) is kept. Owner names are `CameraOwnerName` and the XMP owner properties. Author credit (`Artist`, `Copyright`, `dc:creator`, `dc:rights`, IPTC By-line) is listed in the warning but kept unless the author ticks it. The strip also removes the EXIF MakerNote (vendor blobs can hold serials) and any data after a JPEG's end marker (MPF images, motion-photo video, which can carry their own GPS). The scanner and rewriter are custom: no crate reads XMP or IPTC location or writes losslessly. *Amended by DEC-30 (2026-12-19):* built as the `media-meta` crate: bytes in, findings or stripped bytes out, every container bounded. The build warns `W-MEDIA-METADATA` for each carried image with findings and reports them per file. `engine::strip_metadata` rewrites one workspace image only when called, and only if the file is unchanged since it was read; the service's API is phase 14's.
- **Uploaded SVG** is sanitized with the `svg` profile on upload and again at render; captured SVG is refused (§3.1). *Amended by DEC-26 (2026-12-17):* the `svg` profile reads the file as XML and writes XML; a file it can't read is `E-SVG`. Neither pass is wired yet: phase 13 applies `svg` at render and adds the WIT function for uploads, which phase 14 applies. *Amended by DEC-30 (2026-12-19):* the WIT function is `editor.sanitize-svg`. The build passes every `.svg` it publishes through it, entry media and module assets alike. *Amended by DEC-31 (2026-12-19):* the upload pass is wired: `POST /entries/{id}/assets` runs `editor.sanitize-svg` and stores the sanitized text; a file it can't read is refused with its `E-SVG` diagnostics. Every upload also reports the location, owner and camera findings, with author credit as its own kind, by field name, never by value; `…/strip-metadata` runs the lossless strip on one file.

### 3.5 One artifact, two hosts (DEC-14 D1)

| | Server (wasmtime) | Browser (preview worker) |
|---|---|---|
| render-core | `render-core.wasm`, embedded in the binary, precompiled to `.cwasm` at first start | the same bytes, through `js-component-bindgen` glue (sync) |
| Module imports | `module-host` links each import to a forwarding function that calls the matching export of the render-core instance, which lives in its own Store (**spike**, shared with §4.4 rule 2) | glue wires imports **directly** to render-core exports; no hand-written adapters |
| Site data | `snapshot.load` of the snapshot `engine` serializes from the Store (Publish profile for builds; Editor profile for listings and diagnostics) | `snapshot.load` of `/preview/snapshot` (Editor profile), then deltas |
| Limits | epoch deadline and `StoreLimits` on module **and** render-core Stores | watchdog with the same budget (§4.3) |
| Asset URLs | page-relative output paths | capability URLs (§6.4) |

`render-core.wasm` exports (a) the host interfaces the modules import; (b) `editor`: `parse-entry`, `serialize-entry`, `render-preview` (DEC-8); (c) `snapshot`: `load`, `apply-delta`, `enter-call`/`exit-call`; (d) `build`: `publish-view`, `assemble-page`, `site-outputs`. The `enter-call`/`exit-call` pair stands in for per-call host state on both sides: the host brackets each module call with the caller's identity, for asset scoping and diagnostic attribution. **Names:** these are the editor-API names 05 B8 settled on; spec draft 3 (approved, DEC-15) renames spec §4.6's `parse`/`serialize`/`render` to match and drops `page()`, since pages are built by the module's `render` plus §3.2 assembly. *Amended by DEC-21 (2026-12-13):* `enter-call` takes `caller {module-id, instance?}` and `exit-call` returns the diagnostics reported during the call; `load` and `apply-delta` take the snapshot or delta bytes; `publish-view` returns `{carry, local-only}`. A function a later phase builds returns `E-UNIMPLEMENTED` naming that phase. `cargo xtask check-imports` proves the artifact imports nothing, and `cargo xtask build-wasm` produces the same bytes wherever the checkout lives. *Amended by DEC-23 (2026-12-14):* `render-preview(id)` renders the snapshot's entry as render-core's article and N-META head and calls no module (an unknown id is `E-SNAPSHOT`); `parse-entry` and `serialize-entry` refuse with `E-MODEL` what can't round-trip (spec §2, §4.6). `content.markdown`, `content.annotated` and `content.plain-text` are built; until phase 10, `render-preview`, `content.markdown` and `content.annotated` give `E-UNIMPLEMENTED` for an entry with citation or excerpt atoms. The `.case` files run against render-core natively for tests and on render-core.wasm, with the same results (spec §5.8). *Amended by DEC-25 (2026-12-17):* `build` is `publish-view`, `assemble-page(id, out, resources: list<shared-file>) -> result<assembled, list<diagnostic>>` and `fragments(id) -> result<option<json>, list<diagnostic>>`. `fragments` replaces `site-outputs`, which made every entry's `fragments.json` in one call, so the call's cost is bounded by one entry, not by the site. Both refuse outside a publish snapshot (`E-ASSEMBLY-PROFILE`). The package stays `site:module@0.1.0`, since only render-core's world exports `build`. *Amended by DEC-30 (2026-12-19):* `build` also has `entries()`, the published entries `{id, file, module, version}` sorted by file, which fails closed (04 M12(a)); `instance(id)`, the instance a module renders; and `copy-plan(id) -> result<list<media-copy>, list<diagnostic>>`, where `media-copy {source, dest}` gives a `_source/…` path or `module:<id>@<version>/<path>` and a path from the site root. `assembled` gains `index: option<json>` (§3.1). `editor` gains `sanitize-svg(svg) -> result<string, list<diagnostic>>` (§3.4). The package stays `site:module@0.1.0`, and every function has a host fixture. *Amended by DEC-31 (2026-12-19):* `editor` also exports `inbound(id, anchor: option<string>) -> list<inbound-ref>` (§3.3). The package stays `site:module@0.1.0`, since no module sees `editor`; its host fixtures are in `tests/host/editor/inbound/` (DEC-10). *Amended by DEC-32 (2026-12-19):* `assemble-page` and `instance` also answer in a `preview` snapshot, drafts included: a third profile that carries the capability prefix, which only the preview worker makes, from the editor snapshot. `entries`, `copy-plan` and `fragments` stay publish-only. The glue is `js-component-bindgen` 2.11.0 (sync, no WASI shim), and its string decoders keep a leading U+FEFF and refuse invalid UTF-8, as wasmtime does (§7.5). *Amended by DEC-35 (2026-12-25):* `editor` gains `suggest-address(title, id)` and `check-address(path, id)`, which answers `free`, `in-use`, `forwards`, `remembered` or `refused`, with the entry concerned. The browser calls them while the author types, and the service calls them again before it moves or publishes anything. `build` gains `forwards()` (§3.2).

Engine keeps only I/O: reading the Store into a snapshot, executing the copy plan, composing the git tree, and EXIF scanning. There is one way to build a SiteIndex (05 S1).

### 3.6 Golden and determinism tests

1. **Spec conformance:** the 56 `.case` files plus the draft-3 cases (anchors, citation atoms, new parts) and real Markdown constructs (lists, block quotes, tables), added to the checker first (spec §5.8, D3), run against `render-core.wasm` in wasmtime.
2. **Host-function fixtures:** `tests/host/<interface>/<function>/<case>.{in,out}.json`, run in wasmtime; a meta-test enumerates the WIT and fails if any function lacks one (DEC-10).
3. **Site fixtures:** `tests/sites/<name>/_source/…` must produce the expected `site/` tree byte for byte, built with the built-in modules in wasmtime.
4. **Determinism test (kept by D1):** (a) each site fixture is built twice in fresh instances and must give identical tree ids; (b) the same on Linux x86-64, macOS aarch64 and Windows; (c) a smoke subset runs through the preview worker (jco) in Chromium, Firefox and WebKit and must match wasmtime byte for byte after URL-profile normalization. Identical bytes can still differ across engines only through NaN bit patterns or relaxed SIMD. Browsers can't canonicalize NaN, so parity with the preview rests on render-core keeping floats and relaxed SIMD out of output paths; CI fails if `render-core.wasm` contains a relaxed-SIMD instruction. wasmtime's NaN canonicalization and deterministic relaxed SIMD keep server builds identical across CPUs (4b), not equal to the browser (DEC-16, S05). The S05 harness (loopback server, Playwright, in-page hash checked against the host's) is the model for the 4c job. *Amended by DEC-22 (2026-12-14):* item 4 starts as a corpus of render-core calls in `tests/determinism/` (snapshot loads and deltas, site queries, headers and config, the publish view, drafts, diagnostics, Unicode, a generated 500-entry site). Each case runs twice in fresh engines (4a), and its output hash must match `tests/determinism/expected.json` on all three OSes, each with its own build of `render-core.wasm` (4b, CI job `determinism`). Site fixtures join it when sites are built. Tests that need `render-core.wasm` or the test modules fail with the build instruction and never skip. *Amended by DEC-30 (2026-12-19):* items 3, 4a and 4b run for sites, with the test modules until the built-in modules exist: `tests/sites/{basic,shared-libs,contrib}` are built twice from fresh hosts, and each site tree id must equal `tests/sites/expected.json` on all three OSes (job `determinism`). The fixtures' locks pin the test packages built on macOS aarch64; tests elsewhere pin the packages they build. *Amended by DEC-32 (2026-12-19):* `entry-summary.part`, the WIT's only float, crosses as one canonical NaN (`0x7ff8000000000000`), since Firefox and WebKit drop a NaN's sign. With that and the glue's decoders (§7.5), the 4c smoke matches wasmtime in all 11 cases in the three engines (CI job `preview-e2e`).
5. `UPDATE_GOLDEN=1` regenerates; changes are reviewed as diffs.

The native-vs-WASM comparison and the dev-build parity sentinel are gone: there is no second build to drift (D1).

---

## 4. Host API exposed to modules

### 4.1 WIT sketch

```wit
package site:module@0.1.0;

interface types {
  type entry-id = string;
  type json = string;      // nested values cross as JSON: WIT has no recursive types
  type html = string;      // module HTML is sanitized by the host (`module` profile)
  enum severity { error, warning, info }
  record diagnostic { severity: severity, code: string, message: string,
                      entry: option<entry-id>, part: option<string>,  // part: DEC-20 D2
                      field: option<string>,
                      range: option<tuple<u32, u32>> }     // bytes in the part's stored source
  record instance { id: entry-id, path: string,
                    header: json,                            // whole dictionary (A7)
                    sections: list<tuple<string, string>> }  // part name -> source
  record head-meta { title: string, description: option<string>, image: option<string>,
                     image-alt: option<string>, published: option<string>,
                     modified: option<string> }
  record query { modules: list<string>, path-prefix: option<string>,
                 tags-all: list<string>, series: option<string>,
                 where-eq: list<tuple<string, json>>, order-by: list<string>,
                 limit: option<u32> }
  record page { main: html, head: head-meta,
                libraries: list<string>,                     // M1b names
                search-index: option<query> }                // host writes index.json (A3, §2.6)
  record output { page: option<page>,                        // M3: at most one page
                  aux-files: list<tuple<string, list<u8>>> } // non-HTML, non-reserved names (§2.6)
}

interface content {        // Markdown, annotations, citations (DEC-7, DEC-8, B4-B6)
  use types.{html, json, diagnostic};
  enum profile { inline, block, note, fragment }
  markdown: func(src: string, p: profile, refs: option<json>) -> result<html, list<diagnostic>>;
  record annotated-entry { header: html, body: html, notes: html, citations: option<html>,
                           bibliography: option<html>, numbers: json,
                           plain-title: string, plain-summary: string }
  annotated: func(parts: list<tuple<string, string>>, refs: option<json>)
             -> result<annotated-entry, list<diagnostic>>;
  bibliography: func(refs: json) -> result<html, list<diagnostic>>;
  plain-text: func(src: string, p: profile) -> string;
}

interface site {           // read-only site data (A2, A6, A7); drafts absent when publishing (D9)
  use types.{entry-id, json, query};
  record entry-summary { id: entry-id, path: string, url: string, module: string,
                         title: string, subtitle: option<string>, date: option<string>,
                         tags: list<string>, series: option<string>, part: option<f64> }
  get: func(id: entry-id) -> option<entry-summary>;
  find: func(q: query) -> list<entry-summary>;
  header: func(id: entry-id) -> option<json>;
  config: func() -> json;
}

interface assets {         // R6, R7, M5
  use types.{diagnostic};
  record asset { url: string, mime: string, bytes: u64,
                 width: option<u32>, height: option<u32> }
  resolve: func(reference: string) -> result<asset, diagnostic>; // "fig.png", "module:rss.svg"
}

interface transclusion {   // TR1-TR6: returns the placeholder with the fallback copy
  use types.{entry-id, html, diagnostic};
  embed: func(source: entry-id, anchor: string) -> result<html, diagnostic>;
}

interface diagnostics { use types.{diagnostic}; report: func(d: diagnostic); }

interface renderer {       // exported by every module
  use types.{instance, output, json, diagnostic};
  describe: func() -> json;
  validate: func(inst: instance) -> list<diagnostic>;
  render: func(inst: instance) -> result<output, list<diagnostic>>;
}

interface parent {         // imported; host routes it to the parent's renderer (DEC-9)
  // same three functions as `renderer`: describe, validate, render
}

world content-module {
  import content; import site; import assets; import transclusion;
  import diagnostics; import parent;
  export renderer;
}
```

This is the only module world in iteration 1: contributions are manifest data (§2.1), and the composite additions (`site.member-main`, `org-write`, `organizer`, `composite-module`) wait for iteration 2 (§10). All functions are synchronous and WASI-free, as research/wasm-modules.md §6 requires for jco. `render-core.wasm` itself has its own world, with no imports, that exports the five host interfaces plus `editor`, `snapshot` and `build` (§3.5). *Amended by DEC-21 (2026-12-13):* that is `world render-core` in `wit/site-module.wit`; it exports `types` as well, because an exported interface that uses `types` would otherwise import it.

*Amended by DEC-27 (2026-12-17):* `refs` is a JSON array of CSL-JSON items, each with an `id` in RefKey syntax, checked like the `references` part. `annotated` adds them to the entry's references (a key in both is `E-REF-SYNTAX`). `markdown` renders `cite:` atoms in the inline, block and note profiles without W-REF-UNUSED, and they are `E-REF-MISSING` without `refs`. `bibliography` returns the bibliography in the site's style. A `refs` value over 1 MiB is `E-BUDGET`. *Amended by DEC-28 (2026-12-17):* `embed` returns the TR2 markup for a missing source and records `W-TX-MISSING` in the open call, so its signature is unchanged; without a snapshot it is `E-SNAPSHOT`. `markdown`'s fragment profile renders citations as `<cite>`.

### 4.2 Imports as the capability model

| Import | Grants | Limits |
|---|---|---|
| `content` | Markdown, annotations, citations | pure; input caps |
| `site` | read-only summaries, headers, config | no raw sections of other entries; drafts invisible when publishing (D9) |
| `assets` | resolve media and module assets; records usage | entry's directory + module chain |
| `transclusion` | same-site fragment with fallback copy | entry IDs only (TR4) |
| `diagnostics` | report | capped per call |
| `parent` | delegate to the parent | an error stub when no parent |

The host links only the interfaces in `capabilities.imports`, so a component importing anything else fails to instantiate. No WASI is linked. In v1 the author approves the list at install (SEC5); it is the hook for SEC1 policy later.

*Amended by DEC-22 (2026-12-14):* `site:module/types` is always allowed, since it carries only types. render-core's own `snapshot`, `editor` and `build`, WASI, and another WIT version are never allowed. A component or parent compiled on another engine is refused at load.

### 4.3 Limits and containment (SEC5): one budget, both hosts

One budget comes from the effective manifest and is enforced the same way on both sides, so a render that passes in the preview can't fail at publish for budget reasons (05 B27).

| Concern | Rule | Server (wasmtime) | Browser (worker) |
|---|---|---|---|
| Runaway CPU | deadline per top-level call: `limits.deadline-ms` (default 2 s, at most 10 s) | epoch deadline on the module's Store **and** on render-core's Store, so render-core's own loops are interrupted too (D1); both deadlines are reset at the start of each top-level call, and epoch ticks come from a monotonic clock so the budget matches the worker's watchdog (DEC-16, S04) | the watchdog terminates the worker at the same deadline and respawns it (§7.3) |
| Memory | 256 MiB per linear memory | `StoreLimits`, through a limiter that records "memory limit hit", so the host reports `E-BUDGET-MEMORY` instead of a generic trap (DEC-16, S04) | linear memory size checked after each call; over the limit → `E-BUDGET-MEMORY`; a real OOM kills the worker |
| Host-side inputs | source ≤ 1 MiB (DEC-24), ≤ 5,000 query results, `main` and aux files ≤ 16 MiB each, nesting depth and annotations per entry capped (04 M9) | same render-core code | same |
| Crash | trap → `Err`; Store dropped; diagnostic names module + instance. The build fails, and any E- diagnostic blocks the push (§8); there is no "last good page" | a trap inside render-core poisons render-core's Store and the calling module's Store (every later call fails with `CannotEnterComponent`), so the host drops **both** and rebuilds render-core's Store and reloads the snapshot before the next call (DEC-16, S04) | `onTrap` discards the instance; error panel |
| Ambient authority | no WASI; only linked imports | — | glue receives only render-core exports |
| Bad output / content | `module` sanitizer profile, URL policy, ID uniqueness, reserved names, asset checks; no write import during `render`; the host writes all output | same | same |
| Determinism | no clock or random imports; no floats or relaxed SIMD in output paths (§3.6) | NaN canonicalization, deterministic relaxed SIMD (identical builds across CPUs) | determinism smoke test (§3.6) |

*Amended by DEC-22 (2026-12-14):* on the server (04 M9):

- **Per call:** at most 32 instances, 2 memories and 8 tables per Store; 64 MiB of data returned to a module across its imports (`E-BUDGET-RETURN`); 100 diagnostics reported and 100 returned per module call, the rest counted in one `E-MODULE-DIAGNOSTIC`. `enter-call` and `exit-call` around a module frame get their own 100 ms deadline, so a module that uses its whole budget doesn't make render-core trap.
- **Per build:** 300 s (`E-BUDGET-BUILD`), including time a call waits for another on the same host.
- **Crash:** the snapshot and later deltas are replayed under one deadline. If the replay fails, every call fails with `E-MODULE-TRAP` until a load succeeds, so a build never runs against an empty site.
- **Not yet enforced:** the 16 MiB cap on `main` and each aux file comes with page assembly (phase 12), and a cap on the deltas kept between full loads with phase 08. *Amended by the DEC-24 follow-up (2026-12-14):* render-core already enforces the `main` cap on an entry's article as it writes it: `render-preview`'s `main`, and `content.annotated`'s parts together, are `E-BUDGET` past 16 MiB. Page assembly (phase 12) applies the cap to the assembled page and each aux file. *Amended by DEC-25 (2026-12-17):* enforced: page assembly refuses an assembled page or an aux file over 16 MiB (`E-BUDGET`), and the page part keeps the sanitizer's 16 MiB cap. No tighter cap was added for slow page parts, and none on the number of slot items. Phase 13 sets the deadline for `build.*` calls, writes an output only after its assembly succeeds, and adds the module host's caps on `main`, each aux file and their count at the render boundary. *Amended by DEC-30 (2026-12-19):* done. At the render boundary, `main` and each aux file are at most 16 MiB, and an output has at most 64 aux files and 64 MiB in all; each cap passed is an `E-BUDGET` naming the module and the instance, and render-core never sees the output. Each `build.*` and `editor.sanitize-svg` call a build makes gets 10 s, or what is left of the build's 300 s if less: past the 10 s, `E-BUDGET-DEADLINE` names the call and the entry; past the 300 s, `E-BUDGET-BUILD`. A 15.5 MiB text-heavy page part, or an entry with about 15 anchors over 1 MiB of raw HTML, fails this way. The build never reads a `_source/` file of 100 MiB or more.

*Amended by DEC-23 (2026-12-14)* (04 M9):

- **Entry caps** ("nesting depth and annotations per entry capped" above): an entry source over 1 MiB, more than 1,000 annotations or 1,000 anchors, or block or inline nesting deeper than 32 is `E-BUDGET` (spec §2). *Amended by DEC-24 (2026-12-14):* the source cap is 1 MiB, down from 4. In render-core.wasm, pulldown-cmark's first pass (which builds its tree before render-core sees an element) and the analysis's per-line structures need up to 709 MiB to load one 4 MiB entry of dense markup, against a 256 MiB budget, so no cap on elements could keep one such entry from stopping the site's load. At 1 MiB every dense pattern of the budget corpus fits every editor call (at most 179 MiB at `snapshot.load`), Save included once models are read without buffering, and there is no element cap. A model's JSON may still be at most 16 MiB, and `parse-entry` refuses (`E-MODEL`) an entry whose model is larger. The publish view fails closed on `E-BUDGET` of an entry that isn't a draft (04 M12(a)). Annotations overlapping dense markup can still exhaust memory in one editor call, a contained trap (DEC-24, known limit). *Closed by the DEC-24 follow-up (2026-12-14):* model items share their lists of annotation IDs, `parse-entry` stops writing a model at 16 MiB (`E-MODEL`), and an article over the 16 MiB `main` cap is `E-BUDGET` (Not yet enforced, above), so every such call ends in a result. *Amended by the DEC-24 follow-up (2026-12-15):* a body whose tables could hold more than 262,144 (2^18) cells is also `E-BUDGET`, counted by a linear pre-scan before it is parsed (in `snapshot.load`, the editor calls, `content.annotated`, `content.markdown` and `content.plain-text`, and Save). Padded tables cost cells, not bytes: six of 49 KiB exhausted memory at `snapshot.load`. A table of 2^18 cells followed by dense Markdown to the source cap fits every editor call.
- **Kept deltas:** render-core's host keeps at most 256 deltas or 32 MiB of them since the last full load; past that, `apply-delta` is refused with `E-SNAPSHOT` and nothing changes. The cap is sized so that a replay of dense deltas at the cap measured 3.7 s of its 10 s deadline (release build on Apple silicon, an ignored timing test); a replay that misses its deadline fails closed (Crash, above).
- **Call pool:** every top-level module call (`render`, `validate`, `describe`, and `describe()` at install) runs on the pool. A full queue refuses at once; at install that is `E-HOST-BUSY` (origin host), not `E-MODULE-TRAP`. A pool worker never waits for a busy host: its call is refused at once, so the pool can't deadlock.

*Amended by DEC-26, DEC-27 and DEC-28 (2026-12-17)* (04 M9):

- **Sanitizer:** at most 16 MiB in and 16 MiB out, nesting 128, 500,000 nodes with each attribute counted, 1,000 attributes per tag, attribute names of 256 bytes and 256 `xmlns` per SVG file (`E-BUDGET`). A linear pre-scan counts tags and attributes before parsing; it can only overcount. Measured worst cases peak at 114 MiB and take up to 4.1 s in wasm32.
- **Citations:** at most 250 references per entry, `refs` value or bibliography, 500 citations per entry body or `content.markdown` call and 100 per group, and 1 MiB per `refs` value (`E-BUDGET`), checked before the CSL engine runs. 250 references take 0.9 s in render-core.wasm.
- **Transclusion:** copies are cached for one top-level call (at most 16 MiB), and a page's body embeds analyse each source once per call while the cache has room. `fragments.json` is `E-BUDGET` past 16 MiB. There is no embed cap: the page's 16 MiB bounds the work, and a page of 16 anchors over whole 1 MiB sources of dense raw HTML takes 3.4 s, so it fails closed at the default deadline.

*Amended by DEC-32 (2026-12-19):* in the worker (§7.3), a snapshot load and each delta replayed after a respawn get 10 s, a live delta 2 s, and compiling everything 60 s; a render gets its module's deadline. The client keeps the same 256 deltas or 32 MiB for a respawn as the server. A respawn waits 250 ms, doubling to 8 s, and a successful render resets the wait.

Module **editor** JavaScript runs in the host UI realm in v1, so a buggy editor can misuse the session API. The remedy is `isolation = "frame"` (module-editor-ui.md §5); see 04 T2.1 and M5.

### 4.4 Reentrancy rules (DEC-9)

1. Host imports return data; none calls back into its caller.
2. `parent.*` runs in a **different instance**: the parent's own Store, held in the child's host state; the same mechanism forwards module imports to render-core on the server (§3.5). Confirmed with wasmtime 51 (DEC-16, S04). The parent's imports reach only its own ancestor.
3. A render never triggers another module's render.
4. Depth is bounded by the chain (≤ 8). The host keeps a call stack and returns an error rather than trapping. **That call stack is the only guard against re-entry:** wasmtime 51 does not trap when a host function calls back into its caller's instance. `Trap::CannotEnterComponent` only means a Store was poisoned by an earlier trap, which §4.3 "Crash" handles (DEC-16, S04).
5. Each top-level call gets a fresh module instance; no state carries across calls.

*Amended by DEC-22 (2026-12-14):* phase 07's tests confirm rule 2 on wasmtime 48.0.11 (LTS), then 48.0.12 (DEC-31). Depth and re-entry refusals are recorded by the host (origin `host`) and returned to the guest as data. A root's `parent.*` gets `E-MODULE-NO-PARENT` as data, not recorded, so it can fall back on its own output. The re-entry guard can't be reached through the WIT, since no interface lets a parent call a child; it stays as defence. Every frame, `parent.*` frames included, gets a fresh instance. In a frame's diagnostics, `E-MODULE-DIAGNOSTIC` is render-core's (its cap notice and its refusals); a module that reports that code itself is shown as render-core's, accepted under SEC5.

Iteration 2 adds the rules for composite members and `organize` (§10).

---

## 5. Data model

### 5.1 Entities

| Entity | Key fields | Stored in | Traces |
|---|---|---|---|
| Site | config (`url`, title, `lang`, citation style, default image, slot overrides; `url` replaces `domain`, DEC-20 D10), module lock | `_source/_site/` | G2, B4, A5, D8 |
| Entry | **stable ID** (lowercase ULID), path (from file location), header, sections, ETag | `_source/<path>.md` | R4, A6a |
| Header | well-known typed nullable fields + free-form keys + module-namespaced keys | TOML front matter | A7 |
| Section | name, raw source | `::: name` part | spec §1.3 |
| Module instance | entry ID, resolved module (id, version, chain), validated fields, diagnostics | derived | M3 |
| Page | URL, HTML, head metadata, libraries, assets, aux files, check-plan entry | `site/<path>/index.html` | R6, P5 |
| Asset | source path, sha256, MIME, size, width/height, metadata findings (D10), users | next to the entry | R6, R7 |
| Anchor | entry ID, anchor ID, part, gap range, inbound references *(DEC-28: found by a scan of the entries' `tx:` references when asked, not stored)* | markers in the entry (draft 3) | TR6 |
| Reference | CSL-JSON item | the entry's `references` part (§5.2) | B1, B4 |
| Excerpt capture (**iteration 2**; iteration 1 only parses and validates the part; *DEC-27: and renders stored captures, spec §7.5*) | ID, source URL, selectors (text quote + prefix/suffix, text position, structural range), document metadata (title, canonical, DOI/citation tags), sanitized HTML copy, per-item media choices, `captured-at` | `excerpts` part; copied media next to the entry. Check status (`last-checked`, `status`) lives in local `state/excerpts/`, so re-checks never change the source (05 B14) | EX2–EX6 |
| Discarded save | job ID, PR number, pre-discard versions of the entries the save covered, discarded-at | local git ref `refs/camilla/discarded/<job>`; never pushed; pruned after 30 days | DEC-13, D13 |
| Deleted entry (*DEC-35*) | the entry's file (its `aliases` keep its address), the media only it used, deleted-at | `state/deleted/<id>/`; never in git; hidden after 30 days; removed once the editor has found it overdue on 7 more days | D13, DEC-35 |

- *Amended by DEC-20 D10 (2026-12-13), with the phase 05 PR's proposals:* the config's `url` is the site's full base URL: lowercase `https://`, without user info, IPv6 literals or markup characters. Setup writes it, and it changes when a custom domain goes live. `title` and `citation-style` are required; setup writes the defaults (phase 21). `default-image` is a raster image (`.jpg`, `.jpeg`, `.png`, `.webp`, `.gif`, `.avif`) under `_source/` and counts as a use, so it is committed. `lang` is a BCP 47 tag.

There is no separate draft store: the `workspace/` namespace is DEC-13's server-side draft store (05 S7, B15). Autosave writes it atomically, and it maps to S3 later (E4).

**Well-known header fields** (A7): `id`, `module` (required), `format`, `date`, `updated`, `draft`, `tags`, `series` (string or null), `part` (number or null), `description`, `image`, `image_alt`, `lang`. Free-form keys are allowed. Module keys live in TOML tables named for the namespace (`[recipe]`). A wrongly typed key is a validation error.

- *Amended by DEC-20 D1, D7 and D8 (2026-12-13):* a module's keys live in the table named for its id's `<name>` (`me.recipe` → `[recipe]`), never a well-known field name. A wrongly typed module key is E-HEADER-TYPE; an undeclared key in the namespace is a warning. Front matter is TOML 1.1, and the entry keeps it as written: the typed header is a parsed view. `id` is optional in the model; minting an id for a file without one, and duplicates, are decided in phase 08 or 14. *Amended by DEC-31 (2026-12-19):* the API mints an id, a lowercase ULID, only for a new entry (`POST /entries`) or on request (`POST /entries/adopt {path, module}`). A file without one is listed with `id: null` until the author adopts it and chooses its module, which the API never guesses. With two files of one id, render-core reports `E-ENTRY-ID-DUP` and the API acts on the first in path order.

**`draft = true` (DEC-14 D9, R3 as amended, 05 B5).** A draft entry is not published and never leaves the machine. It is absent from the **publish view**: the Publish-profile SiteIndex (so aggregator lists, `index.json` and `feed.xml` never see it), `site/`, and the commit's `_source/`. Media under `_source/` are committed only when a published entry uses them, so media used only by draft entries stay local (confirmed, DEC-15). Marking a live entry as draft takes it offline at the next save; the Save dialog says so (03 Design 10). The preview (Editor profile) shows drafts. *Amended by DEC-35 (2026-12-25):* **Unpublish** makes a live entry a draft and takes it offline with a publish of its own (02 J3.9), not with the next one.

**Entry states in the UI (05 B6):** *unsaved* (typing not yet autosaved), *changed since live* (the workspace differs from `main`), *in review* (part of an open save PR), *draft* (`draft = true`). "Unpublished" is not used. *Amended by DEC-35 (2026-12-25):* the interface shows two groups. A **post** is on the site or part of the open publish; it is marked only when *changed since live*, *checking* or *leaving the site*. Everything else is a **draft**. A file added by hand without `draft = true` counts as a post that waits to be published.

**Entry path.** Logical path `blog/on-margins` is the file `_source/blog/on-margins.md` and renders to `site/blog/on-margins/index.html`; the root entry is `_source/index.md`. **Decided (DEC-15, R4):** entry files are `_source/path/to/entry.md`; the suffix question (05 B34) is closed. The spec's `slug` key becomes derived (last path segment) and isn't stored; spec draft 3 aligns its example (`id`, `module`, no `slug`).

- *Amended by DEC-20 D3 (2026-12-13):* path segments use lowercase letters (any script), digits, `-` and `_` only, and the path doesn't start with `_`. `index` is refused at any depth, so `_source/blog/index.md` is not an entry file, and `shared` is refused at the top level. Paths are unique on their case-folded NFC form; Windows rules apply per segment; a path is at most 200 bytes.
- *Amended by DEC-35 (2026-12-25):*
  - **Drafts have no path.** A draft is `_source/_drafts/<id>/entry.md`, with its media beside it, so names can't clash between drafts. No address starts with `_`, so the folder can't clash with an entry. When a draft is published, the file and its media move to the chosen path. A reference such as `fig.png` stays as written. A file at an ordinary path with `draft = true`, made by hand, is a draft too, and its path counts as its remembered address.
  - **Media move with their entry**, at the first publish, at a change of address and at Unpublish. A file that another entry uses is copied instead. If the new folder has a different file with that name, the moved one gets a number, and the entry's references to it are rewritten.
  - **Former addresses:** `aliases` in the header (spec §7.6). An address is added when the entry leaves it, only if the entry was live there, and is removed when the entry returns to it. For a draft, the last alias is the **remembered address**.
  - **An address someone wants** is one of these: used by a post, in the workspace or live, unless that post has moved in the workspace (refused); a former address of a post (allowed, with a note); remembered by a draft (allowed, with a note); or free. A deleted entry's address is free.
  - **Labels** are `tags`. No other list of them is stored: the browser counts them from the snapshot.
  - **`date`:** a draft has none until the author sets one, and shows the day it was started. The first publish fills in that day's date.

```toml
+++
id = "01jfz3k2q8m4v7x9b2c5d8e1f0"
module = "core.blog@1"
format = "blog-entry/1"
date = 2026-12-09
tags = ["wasm", "rust"]
series = "rust-wasm"
part = 3
+++
::: title
…
```

### 5.2 Field binding and references

A schema field binds to a header key (scalars, entry or media references, organization) or a section (Markdown, annotated parts, `references`, `excerpts`). The blog keeps the spec's parts plus `references` and `excerpts`, which the approved spec draft 3 adds (D3, DEC-15). Excerpt handling beyond parsing and validation is iteration 2. The SPA stores `hero`, `layout` (JSON) and `footer` as parts.

**References (05 B30, resolved with D3).** Each entry's `references` part holds the CSL-JSON items it cites, so an entry renders from its own file plus the snapshot. The references manager (03 Design 18) is a **site-wide view** over all entries' items: it groups duplicates (DOI, else URL, else title + year), counts uses from the SiteIndex, and inserts an existing item into another entry by copying it. Editing an item that several entries use asks "all entries" or "this entry only". DOI and URL imports go through the safe fetcher (`POST /references/import`, 04 M18). Decided (DEC-15): references stay per entry, with a site-wide library possible later.

### 5.3 Storage abstraction (E4)

```rust
#[async_trait]
pub trait Store: Send + Sync {
    async fn get(&self, key: &Key) -> Result<Option<Object>>;      // bytes + ETag
    async fn head(&self, key: &Key) -> Result<Option<Meta>>;
    async fn put(&self, key: &Key, body: Bytes, pre: Precondition) -> Result<ETag>;
    async fn delete(&self, key: &Key, pre: Precondition) -> Result<()>;
    async fn list(&self, prefix: &Key) -> Result<Vec<Meta>>;
    fn watch(&self, prefix: &Key) -> BoxStream<'static, Change>;   // LocalFs: notify
}
pub enum Precondition { None, IfMatch(ETag), IfNoneMatch }
```

Namespaces: `workspace/` (the repo working tree, drafts included; the DEC-13 draft store), `modules/`, `cache/`, `state/` (setup, jobs, excerpt check status). Keys are validated logical paths (`SafePath`, 04 M8), never OS paths. `LocalFs` writes atomically (temp + rename) with sha256 ETags; concurrency is optimistic (`If-Match`), covering several tabs and external edits. Publish receives a `Tree` (key → bytes), not a `.git` path: local mode writes objects and commits with **git2** in the local clone (05 B1, S13); discarded saves are local refs in the same clone. A hosted mode could use the Git Data API (not designed).

- *Amended by DEC-20 D4–D6 (2026-12-13), with the phase 05 PR's proposals:*
  - **Data folder (D5):** one site per data folder, claimed by a `.camilla-data` marker file at first open. `open` refuses a non-empty folder without the marker and changes nothing there (a lone `.DS_Store` doesn't count). Outside the four namespaces it holds `tmp/` (the store's temp files) and `git/`, the git directory, whose working tree is `workspace/`; a data-folder resolver hands git2 its OS path, never `Store`. `SafePath` refuses `.git` in any spelling (`.GIT`, `.git.`, `git~1`).
  - **Contract (D6):** `ETag` is opaque (`LocalFs`: sha256). `Meta` = `{key, size, etag?}`: `list` is recursive under a folder prefix and returns no ETags; `head` and `get` do. `watch` has a `Rescan` change and also reports what a newly appearing folder holds. `IfNoneMatch` creation is atomic (a hard link); `IfMatch` is atomic within the process and best effort against outside editors. A write goes temp file in `<data>/tmp/`, fsync, rename, fsync the folder; `open` removes only the store's own temp files.
  - **Confinement (D4, 04 M8):** every path component is checked for links on all six operations, and the last is opened with `O_NOFOLLOW`; the root is resolved once at open. Names match by exact bytes, and a case or file-system alias of an existing name is a collision. `list` reports refused on-disk names with a reason. Keys must be NFC; the API normalizes input.
  - *Amended by DEC-31 (2026-12-19):* `state/` also holds the audit records (04 T1.5): one create-only object per event, `state/audit/<ulid>.json`, written with `IfNoneMatch` and never changed or deleted, since `Store` has no append. Outside the namespaces the data folder also holds `run/` (the instance lock, the owner-only socket and boot files) and `logs/` (`editor.log`). Both are owner-only, and on Windows so is the data folder itself.

---

## 6. Editor service API

### 6.1 Resources (`/api/v1`, JSON)

| Endpoint | Purpose |
|---|---|
| `POST /boot` | swap the one-time token for the session cookie + session header token |
| `GET /status` · `GET /changes?since=&wait=` | service/auth/repo/job state · long-poll change feed (§6.3) |
| `GET, PUT /site/config` | site configuration |
| `GET, PUT /preferences` | *DEC-34:* the editor's own settings on this computer: light/dark choice, Markdown pane open or closed, and (*DEC-35*) single-key shortcuts on or off. Kept by the service, because its port changes at every start and the browser would forget them |
| `GET /entries?q=` · `POST /entries` | list summaries · create `{module}`: a draft without a path (mints the stable ID; *DEC-35*) |
| `GET, PUT /entries/{id}` | source + ETag + diagnostics · autosave to the workspace (`If-Match`) |
| `POST /entries/{id}/move` | change a post's path (ID kept); its media go along (*DEC-35*) |
| `POST /entries/{id}/unpublish` · `DELETE /entries/{id}` | *DEC-35:* back to the drafts · delete, kept for 30 days; both return 409 with the dependents unless `force`, and start a publish when the entry is live |
| `GET /deleted` · `POST /deleted/{id}/restore` | *DEC-35:* entries deleted in the last 30 days · restore one as a draft, with its ID |
| `POST /entries/{id}/assets` · `POST /entries/{id}/assets/{name}/strip-metadata` | upload media; returns metadata, size warning (R7) and location/camera findings · lossless strip (D10) |
| `POST /references/import` | DOI or URL → CSL-JSON, through the safe fetcher (05 B30, 04 M18) |
| `GET /modules` · `POST /modules/install` · `POST /modules/link` · `DELETE /modules/{id}/{ver}` | module registry (M2) |
| `GET /preview/bundle` · `GET /preview/snapshot` | preview code and data (§7) |
| `POST /publish` · `POST /publish/{job}/local-results` | Save (P2): start a job (build + pre-flight) for the entries it names (*DEC-35*) · the UI's local check results and the author's choice to push or stop (§7.6, D11) |
| `POST /publish/{job}/run-again` · `POST /publish/{job}/discard` · `POST /publish/{job}/undo` | fresh commit with the same tree (05 B35) · DEC-13 discard, with D13's local revert · *DEC-35:* Undo within 8 seconds of an Unpublish or Delete |
| `GET /discarded` · `POST /discarded/{job}/restore` | discarded saves of the last 30 days · restore their entries as unsaved changes (D13) |
| `GET, POST /setup/*` · `GET /oauth/callback` | onboarding steps · loopback OAuth redirect (`state` + PKCE) |
| `GET /github/permissions` | current vs needed permissions; drives the step-down and re-request flows (D14, 02 J7) |
| `POST /excerpts/fetch` · `POST /excerpts/recheck` | **Iteration 2 (DEC-15):** EX2 server fetch · EX3 "check sources" |
| `POST /captures` | **Iteration 2 or later (DEC-15):** EX5 extension (paired token) |
| `POST /auth/logout` | revoke the token, delete it from the keyring, zeroize, end sessions |
| `GET /p/{cap}/…` (outside `/api`) | preview resources and pre-flight build pages (§6.4) |

*Amended by DEC-31 (2026-12-19):* errors are `{"error": {"code", "message", …}}`. `GET /entries?q=` lists an older file without an `id` with `id: null`, and `POST /entries/adopt {path, module}` gives it a new `id` and the module the author chose (409 `has-id`; 409 `module` when its header names another module; 400 `invalid-entry` with diagnostics). `PUT /entries/{id}` is 428 without `If-Match`, 412 with the current ETag, 413 over 1 MiB (DEC-24), and 409 `id-changed` when the text's header names another id or none; a text whose header doesn't read is saved as it is. `move` carries only the `.md` file and answers 409 `dependents` with `{inbound, media, children}`; `DELETE` answers 409 with `{inbound}` and checks `If-Match` when it is sent. `POST /entries/{id}/assets?name=` and `POST /modules/install` take raw `application/octet-stream` bodies (§6.4); an upload of 100 MiB or more is 413, and a case-fold twin of an existing file is 409 `exists`. `PUT /site/config` takes `If-Match` like an entry, and a missing config is 404 until setup writes one. `POST /auth/logout` ends every session; revoking the GitHub token comes with sign-in. `POST /modules/link` and the endpoints of later phases answer 501 `not-implemented` naming the phase: publish and discarded saves (phase 24), setup, the OAuth callback and GitHub permissions (phase 23), reference import (phase 20), excerpts and captures (iteration 2).

*Amended by DEC-35 (2026-12-25):* `POST /publish` takes `{entries: [{id, path?, over?, moved_post?}]}` or `{all: true}`. `path` is the address of a draft. When `check-address` answers `forwards` or `remembered`, `over` must name the entry concerned; otherwise the answer is 409 `address` with the state and the entry. So the service never takes an address the author wasn't told about, even when something changed since the window opened. `move` takes `path` and `over` in the same way, and no longer answers 409 `dependents`. The dependents of `unpublish` and `DELETE` are `{inbound}`, links included (§3.3). The home page can't be moved, unpublished or deleted (400). `GET /entries` adds each entry's group, its mark, and a draft's remembered address. The entries page searches the snapshot in the browser, with a linear matcher for `*` and `?`, never a regular expression made from the query.

**Setup** (R1, R2, R5, DEC-2, DEC-3, D14) is a resumable, idempotent state machine (`state/setup.json`): register the GitHub App (manifest flow) → authorize (web flow + PKCE) → verify → choose or create the repo → install the app on it → automation (commit A with the workflows and `actions.lock`, repo and Actions settings, security, Pages source, ruleset) → first Save of the seed site → custom domain (optional) → drop the setup-only permissions. The order and GitHub details are in 02 J1 and J7.

### 6.2 Preview delivery (DEC-10, D6)

`GET /preview/bundle` lists the URLs of render-core's glue and core wasm; each module's glue, core wasm, editor script and libraries; the page runtime; the pinned KaTeX; the snapshot `rev`; and the session's capability prefix. `GET /preview/snapshot` returns the serialized SiteIndex in the Editor profile (drafts included): every entry's header and sections, anchors, references, asset metadata, config and manifests (compressed; a few MB for a personal site). **Media bytes are not in the snapshot** (DEC-14 D6): the frame loads them through immutable, cached capability URLs (§7.4). *Amended by DEC-31 (2026-12-19):* `/preview/snapshot` returns gzip-compressed JSON `{rev, snapshot}`, where `rev` is the change feed's position taken with it. In phase 14 `/preview/bundle` gave the capability prefix, the `rev` and render-core's wasm; phase 15 adds the glue and the modules (DEC-32). The bundle is where the editor gets its capability, and it needs the cookie and the header token (§6.4). Media file items carry their sha256, which names them under `/p/{cap}/media/<sha256>` (phase 14 decision 2, built in phase 15). *Amended by DEC-32 (2026-12-19):* the bundle gives the prefix, `rev`, render-core's wasm and glue, and each module the lock resolves with its parent, imports, deadline, glue (`null` without a renderer of its own) and the libraries the capability route serves. A locked module the editor can't resolve is left out, and an entry that uses one renders as `E-MODULE-LOCK`. Editor scripts, the page runtime and KaTeX are added in phases 17 and 18. Media load from `/p/{cap}/media/<sha256>`.

### 6.3 Status: long-polling (decided in the resolution pass)

`GET /api/v1/changes?since=<rev>&wait=25` returns `{rev, events}` from one versioned in-memory log, or waits up to 25 s for the next event. Events: `snapshot.delta {rev, origin, ops}`, `diagnostics {entry, list}`, `module.changed`, `job {id, state}`, `auth`, `setup`, `permissions`. A `since` older than the log's window returns `{reset: true}`, and the client reloads the snapshot. *Amended by DEC-31 (2026-12-19):* the log keeps the last 1,000 events, and `wait` is capped at 25 s. `rev` is an opaque string, `<epoch>-<n>`, with a random epoch per process start, so a `since` from before a restart gets `{reset: true}`, as does one past the window, malformed or ahead of the log. Without `since`, the answer is the current `rev` at once. API writes update the server's view at once and send `snapshot.delta` with the client's change id as `origin`; outside edits reach it through the store watcher; a change the ops can't express (the lock, a removed config, a rescan) reloads the view and resets the feed.

**Why long-polling, not SSE (05 S9):** one request type for every GET, so the session header works everywhere (EventSource can't send headers, 05 B23); no `Last-Event-ID` replay protocol; a better fit for E4's serverless model. The cost is one idle request per 25 s. Local edits never use this channel (DEC-10).

**Job states (one list, 05 B16):**

| State | Meaning |
|---|---|
| `waiting {until}` | *DEC-35:* the 8 seconds of Undo before an Unpublish or Delete of a live post; nothing is built yet. Undo ends the job as `undone` |
| `build` | full build (D5), validation, policy, location/camera scan (excerpt re-check: iteration 2) |
| `local-checks` | waiting for the UI's in-browser probes on pages whose output changed (§7.6) |
| `stopped-locally` | terminal: the author chose Keep editing after local findings; nothing left the machine |
| `commit`, `push`, `pr` | fresh commit on `origin/main`, force-push with lease, find or create the PR (02 §2.4) |
| `checks {engine, shard, done, total}` | `site-checks` running, per engine and shard |
| `merged`, `deployed`, `live` | squash-merged; `site-deploy` done; every changed page serves the built bytes (`live` is terminal) |
| `failed {findings, run_url, screenshots}` | terminal for this commit: checks failed (DEC-13); Keep editing or Discard |
| `couldnt-complete {reason}` | terminal: cancelled, timed out, no `site-checks` run started, or deploy/live not reached in time (02 §2.5); Run again |
| `discarded`, `superseded` | terminal: Discard ran; or a newer Save replaced this commit on the same PR |

### 6.4 Session and auth (research/localhost-security.md)

- **Bootstrap:** bind `127.0.0.1:0`; a one-time token (60 s) in a 0600 HTML file redirects to `/boot#t=…`, which swaps it for a `sid` cookie (`HttpOnly; SameSite=Strict`) and a session header token. Always: `Host` allowlist (exact `host:port`), `Sec-Fetch-Site` not `cross-site`, no CORS headers. *Amended by DEC-31 (2026-12-19):* `Host` must be exactly `127.0.0.1:<port>` on every route, with no `localhost`. `Sec-Fetch-Site` is stricter: `/api` takes `same-origin` or no header, so `same-site` (another port of 127.0.0.1) is refused too; UI documents also take `none`; `GET /boot` takes any value, since the boot file opens it from `file://`; `/p/` is exempt. `OPTIONS` is refused outside `/p/`. The boot file is `<data>/run/boot-<16 hex>.html`, deleted when its token is used or expires. `POST /api/v1/boot` needs the exact `Origin` and JSON, and is the only response that carries the header token. Tokens, cookie values and capabilities are 256 bits, held as `SecretString` and compared in constant time. At most 8 sessions are kept (the oldest is dropped), and they end at logout or when the process exits.
- **Every `/api` request, GETs included, needs the cookie and the `X-Camilla-Token` header** (05 B23, 04 T1.4). Long-polling is an ordinary `fetch`, so there is no EventSource exception. No GET returns the token.
- **Mutations** also need the exact `Origin` (with port) and a JSON body. *Amended by DEC-31 (2026-12-19):* except the two upload routes, `POST /entries/{id}/assets` and `POST /modules/install`, which take raw `application/octet-stream`, a third smaller than base64 and held once in memory. That type isn't CORS-safelisted, so a cross-site page still needs a preflight, which is refused, and both routes still need the exact `Origin`, the cookie and the header token.
- **`/p/{cap}/…` (PROPOSAL, see 04 T3.2–T3.3 and M4):** a 256-bit per-session capability, GET only, serving only immutable resources: preview code (glue, wasm, libraries, runtime, KaTeX), media by hash (D6), and the pages of a pre-flight build under `/p/{cap}/build/<build-id>/…` (§7.6). Never sources or API data. It sends `Access-Control-Allow-Origin: *` without credentials (the opaque-origin frame loads module scripts and fonts in CORS mode) and is exempt from the `Sec-Fetch-Site` rule (opaque-origin requests count as cross-site). The Host allowlist still applies. *Amended by DEC-31 (2026-12-19):* built with render-core's wasm under its own hash and workspace media by content hash, on the media allowlist; never `.md` files, `_source/_…` paths or API data. GET and HEAD only, `Cache-Control: public, max-age=31536000, immutable`. Every response, errors included, gets 04 M4's headers, and a handler's own CSP must start with `sandbox` and may add only `allow-scripts`. An unknown or ended capability, a wrong hash and a missing file are the same 404. Logout ends every capability.
- **`/captures`:** pairing token plus the paired extension's `Origin` (EX5).
- **CSP** for the UI: `script-src 'self' 'wasm-unsafe-eval'`, `connect-src 'self'`, `frame-src` = capability prefix. *Amended by DEC-31 (2026-12-19):* `frame-src` is the preview route `<origin>/p/`, never the capability prefix (user decision, 2026-12-18). `GET /` needs only the cookie, and a server on another local port can receive the cookie and replay the request, so no response that needs only the cookie may carry the capability; the editor gets it from `/preview/bundle` (§6.2). In local mode the capability is the preview's only access control; a hosted mode would replace it with server-side access control and revisit this. *Amended by DEC-32 (2026-12-19):* `'wasm-unsafe-eval'` is only in the CSP of the worker's script, `/ui/worker/preview.js`; the UI's `script-src` is `<origin>/ui/` and `<origin>/modules/`, and its `worker-src` is that script.
- **GitHub tokens** never leave the server (keychain refresh token, in-memory access token; DEC-2).

---

## 7. Preview architecture (E5, DEC-10)

### 7.1 At editor start

1. The UI shell loads (embedded, cached) and calls `/preview/bundle`.
2. The worker compiles render-core and every module's core wasm in parallel (`WebAssembly.compileStreaming`) and instantiates render-core. *Amended by DEC-32 (2026-12-19):* each worker compiles its own modules, at start and after every respawn (§7.3).
3. The worker loads `/preview/snapshot`; the main thread starts the long-poll from `rev`.
4. The open entry renders. From here on, **no render waits on the server**.

### 7.2 Keeping the snapshot current

- **Local edits:** `module-change` → host UI store → worker `apply-delta` → re-render, debounced (~100 ms) and generation-numbered so stale results are dropped. Autosave (`PUT`, `If-Match`) runs independently; the server's echoed delta carries the client's change ID and is ignored.
- **Markdown pane (*DEC-34*):** a visual edit runs `serialize-entry` and updates the pane; typing in the pane runs `parse-entry` after a pause of about 0.3 s. A source with errors is autosaved as it stands but not loaded into the visual editor (spec RT4), and publishing stays blocked until it is valid.
- **External changes** (file watcher, uploads, module install or link, git pull) arrive as change-feed deltas; module changes reload code in the worker.
- **A gap** in `rev`, or `{reset: true}`, reloads the full snapshot.

### 7.3 Worker

- One long-lived render-core instance holds the snapshot. Module instances are created **fresh per top-level call** from cached `WebAssembly.Module`s, matching the server's fresh Store.
- Generated glue wires `parent` imports to parent instances and brackets calls with `enter-call`/`exit-call`. Sync instantiation fits the synchronous API (no JSPI).
- **Watchdog:** a render that exceeds the manifest's deadline (§4.3) gets the worker terminated and respawned with the cached modules (structured-cloneable) and the snapshot. *Amended by DEC-32 (2026-12-19):* the respawned worker compiles the modules itself, about 60–80 ms more; no compiled module goes to the page, since Firefox applies the page's CSP, which allows no wasm, to a `WebAssembly.Module` the page receives. A memory over its limit, or a message from the worker that can't be read, respawns it the same way.
- Output `{html, diagnostics, numbers}`; `numbers` feed the blog editor's margin UI (spec §4.2).

### 7.4 Frame

- `<iframe sandbox="allow-scripts">` loads a bootstrap page from `/p/{cap}/frame.html` with its own CSP. Its origin is opaque, so its scripts can't call the API.
- The host posts the HTML; the bootstrap writes it into its document, so libraries, KaTeX and `ann-focus.js` run as on the published site. Resource URLs use the capability route; new media show as blob URLs until uploaded.
- **Media (DEC-14 D6):** bytes load from the local server through immutable, cached capability URLs. Rendering never waits on them; while the server is down, images that aren't cached don't appear (accepted).
- P6 presets resize the frame width (no DPR emulation). *DEC-34 (2026-12-24):* the preview takes the editor's place instead of sitting beside it, and offers three sizes: Phone, Tablet, Laptop (03 Design 14). Click-to-edit: the preview profile adds `data-field` paths, the frame posts `focus-field`, and the host checks `event.source`. 04 M4 replaces the `"*"` post with a MessageChannel. *Amended by DEC-32 (2026-12-19):* the frame never navigates: a link to another page of the site opens it in the editor, a link off the site opens in a `noopener` tab, and any other scheme is cancelled. The frame puts the page's `<base>` in before it adopts the page, since Firefox and WebKit fetch an image as it is adopted. Its CSP also allows `style-src-attr 'unsafe-inline'` and `media-src {prefix} blob:` (04 M4).

### 7.5 Parity with the server build

The module `.wasm` bytes and the `render-core.wasm` bytes are identical on both sides (D1). Input decoding is a second source of difference: the browser's `TextDecoder` drops a leading BOM and Rust keeps it, so render-core strips a single leading BOM itself and both hosts pass the raw text (DEC-16, S05). Otherwise, differences are confined to render-core's **output profile**: URL rewriting (capability URLs instead of page-relative ones), `data-field` attributes, `tx-refresh.js` off (the copy is already fresh), and drafts visible. The determinism test (§3.6) covers engine differences on identical bytes. *Amended by DEC-32 (2026-12-19):* the glue's own decoders keep a leading U+FEFF in strings that cross it, and fail a render on invalid UTF-8 where wasmtime traps. The output profile is render-core's `preview` snapshot profile.

### 7.6 Local pre-flight runner (DEC-14 D11)

Before anything is pushed, the host UI runs the responsive probes on the pages whose output changed in this build:

- A hidden `sandbox="allow-scripts"` frame loads each page from `/p/{cap}/build/<build-id>/<path>/` (page-relative URLs make the built tree work under any prefix) at each P6 width. The route injects the probe bundle as the first script; CI injects the same bundle with `addInitScript` (02 §4.1).
- *Amended by DEC-19 (2026-12-13), spike S08:* "hidden" means laid out in the viewport under an opaque panel; off-screen and `visibility: hidden` frames get no animation frames in Firefox and Chrome. The route also adds `crossorigin="anonymous"` to the page's `<script src>` tags, so errors and rejections aren't muted in the opaque-origin frame (the route already sends `Access-Control-Allow-Origin: *`), and adds the capability origin next to `'self'` in the page's meta CSP, which WebKit otherwise doesn't match inside a sandboxed frame. Only this route rewrites the page; the response's own CSP (04 M4) still applies. The runner pauses while the tab is hidden, reruns pages that overlapped a hidden period and asks the author to keep the tab in front. Pages for 1 and 11 run one frame at a time, and Chromium's native layout shift counts only when the approximation agrees (frames side by side produce spurious entries).
- It runs the baseline probes plus the page's module probes, as listed in the check plan, and posts findings over a MessageChannel.
- **Coverage:** the author's own browser engine only, widths without DPR or touch emulation. Criteria 3–10, 12 and module checks count; 1 (layout shift) and 11 (jank) are advisory locally, since they depend on the machine; 2 (blank screen) needs screenshots and runs only in CI (02 §2.6, §4.3). *Confirmed by DEC-19 (2026-12-13), spike S08, in Chromium, Firefox and WebKit and in the user's Chrome, Firefox and Safari; 6 relies on the meta-viewport lint and 12 on the route changes above plus the off-origin lint (02 §4.3).*
- **Result:** no findings → the job continues to `commit`. Findings → the UI shows them (03 Design 10) with **Keep editing** (the job ends `stopped-locally`) or **Push anyway**, which needs a confirmation step (DEC-15; CI's result is authoritative).

---

## 8. Interfaces to the sibling docs

- **Publish:** `engine::build(&Store, Profile::Publish) -> BuildOutput { tree, report, check_plan }`, a full build every time (D5). Any E- diagnostic blocks before any push. `publish::save(build) -> JobId` drives the job states of §6.3; `/publish/{job}/discard` and `/discarded/*` implement DEC-13 with D13. *Amended by DEC-30 (2026-12-19):* built as `engine::gather`, which does all the I/O, and `engine::build(&Inputs, &Registry, &ModuleHost, &BuildBudget) -> Result<Built, Vec<Diagnostic>>`. `Built` holds the tree (`site/**`, `.site/build.json`, `.site/check-plan.json`), the carried and local-only `_source/` lists, the photo-metadata findings and the warnings; a failed build returns every diagnostic.
- **CI and checks:** the build writes `.site/check-plan.json` (per page: checks by id, waivers with module and reason, scoped exemptions, `requires-js`) to a repo path outside `site/`. Exemptions exist only in the plan. Criterion ids and numbers are in 02 §4.3. Viewports (P6) and criteria (DEC-12) belong to 02.
- **Threat model:** this design's trust boundaries are the loopback API (session), the capability route, module wasm (no WASI; the import list), render-core.wasm (no imports), module editor JS (in-realm in v1), the preview and pre-flight frames (opaque origin), extension pairing, and GitHub tokens (server only).

## 9. Decisions taken and remaining questions

The six questions of the first draft were answered by DEC-14:

| Former question | Decision |
|---|---|
| Host UI framework | Vue 3 (D2) |
| Composites | deferred to iteration 2 (D4); design kept in §10 |
| Spec amendment | spec draft 3 approved (D3, DEC-15) |
| E5 strictness | media through cached URLs (D6) |
| Default SPA without JavaScript | works without JavaScript, enhanced when available (D7) |
| Module packages | lockfile in the repo (D8) |

Decided since (DEC-15): the `.md` suffix (§5.1) and per-entry references (§5.2). The spikes named in §2.2, §3.5 and §4.4 are settled by DEC-16 (S04, S15), which also picks the Markdown parser (S13) and confirms Hayagriva (S14).

---

## 10. Iteration 2: composite modules (deferred by DEC-14 D4)

Kept so iteration 2 starts from a reviewed design. Nothing here ships in iteration 1. It arrives as a minor host-API version (`site:module@0.2`).

**Built-ins.**

| Module | Reqs | Parent | requires-js | Output | Notes |
|---|---|---|---|---|---|
| `core.multipart` | A6, A7, M3 | `core.blog` | yes (inherited) | one page | intro via `parent.render`; members by query (`series`, ordered by `part`) or explicit list; reorder via `organize` |
| `core.minibook` | A6, A7, M3 | none | no (own chrome) | one page | explicit contents tree (A6c); keys like `minibook.chapter` |

**Build.** Two phases: leaf instances render first; composites render second, reading each member's rendered `main` through `site.member-main`. In the first version a composite can't contain a composite (diagnostic). In the worker, members render first, memoized per snapshot `rev`.

**IDs (05 B32).** Annotation IDs are unique per entry (spec §1.4), so two stitched entries can collide. Either the editor mints site-unique IDs (it holds the snapshot) or assembly prefixes DOM IDs per member; page assembly rejects duplicate DOM IDs in any case. Decide when iteration 2 starts.

**JavaScript (M7).** Per member: render-core marks each embedded part from a requiring module with `data-requires-js`, so a minibook hides only its embedded blog chapters when JavaScript is off.

**WIT additions.**

```wit
// in interface site:
member-main: func(id: entry-id) -> result<html, diagnostic>;   // composites, phase 2

interface org-write {      // A7: callable only while organize() runs
  use types.{entry-id, json, diagnostic};
  set: func(entry: entry-id, key: string, value: option<json>) -> result<_, diagnostic>;
}
interface organizer {
  use types.{instance, json, diagnostic};
  organize: func(inst: instance, action: json) -> result<_, list<diagnostic>>;
}
world composite-module { include content-module; import org-write; export organizer; }
```

**Capabilities.** `site.member-main` for composites only. `org-write` sets `series`, `part`, `tags` and own-namespace keys; only during `organize`; only on entries of modules listed in the manifest's `organizes`; never sections, `id`, `module` or path. Its writes form a changeset that the UI applies as one undo step and the server re-validates (`PATCH /api/v1/org`). Threat: 04 §5.5 (T4.10).

**Reentrancy.** Members are rendered before the composite (phase 1, or memoized first in the worker) and read via `member-main`, so a render still never triggers another render synchronously. `organize` is a top-level call, never nested in `render`.

**Lifecycle row.** `organize`: composite editor action → optional export → organizational changeset (A7).

**UI.** 03 Designs 23–24.

---

## Sources

- Inputs: REQUIREMENTS.md, ARCHITECTURE_NOTES.md (DEC-1 to DEC-14), design/annotation-syntax.md (draft 3, approved), design/05-simplifications.md, design/06-fact-check.md, research/wasm-modules.md, research/module-editor-ui.md, research/localhost-security.md, research/failed-saves-and-viewports.md, research/rich-text-editors.md.
- Hayagriva README (CSL styles, bundled archive): https://docs.rs/crate/hayagriva/latest/source/README.md
- citationberg crate docs: https://docs.rs/citationberg/latest/citationberg/
- jco transpiling (`--instantiation sync|async`, imports object, `--map`): https://bytecodealliance.github.io/jco/transpiling.html
- js-component-bindgen (`transpile`, `TranspileOpts`, `InstantiationMode`): https://docs.rs/js-component-bindgen/2.20.2/js_component_bindgen/all.html
- wasmtime `Config` (epoch interruption, NaN canonicalization, deterministic relaxed SIMD): https://docs.rs/wasmtime/latest/wasmtime/struct.Config.html
- dist (cargo-dist) installers: https://axodotdev.github.io/cargo-dist/book/installers/
- MDN, `Origin` header (omitted on same-origin GET; `null` from sandboxed documents): https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Origin

## Revision 2026-12-11: fact-check corrections

- Sources: `js-component-bindgen` docs link updated from 2.0.3 to 2.20.2 (`transpile`/`TranspileOpts` exist; `InstantiationMode` variants not seen in the docs; sync mode is documented via jco's `--instantiation sync|async`).
- §2.2 install: noted that the unsafe-deserialization claim for `Component::serialize` is unverified (confirm in spike).

## Revision 2026-12-11 (resolution pass)

Applies DEC-14 and 05 Part B.

- **D1:** `render-core` ships only as `render-core.wasm`; the server runs it in wasmtime and forwards module imports to it (§1.2, §3.5). Native build, native-vs-WASM golden runners and the parity sentinel removed; a determinism test added (§3.6). One SiteIndex path (`snapshot.load`).
- **D2:** Vue 3 decided (§1.1). **D3:** anchors, citation markers, embeds and the new parts now point to spec draft 3 (approved, DEC-15); the CONFLICT on anchors is withdrawn. Editor API names follow 05 B8 (`parse-entry`, `serialize-entry`, `render-preview`; `page()` dropped).
- **D4:** composites, `member-main`, `org-write`, `organizer`, `PATCH /org`, two-phase builds and site-unique IDs moved to §10 (Iteration 2). **D5:** no incremental graph in `engine`; no "last good page" (§4.3).
- **D6:** media through cached capability URLs (§6.2, §7.4). **D7:** `core.spa` does not require JavaScript (§2.7). **D8:** lockfile decided; built-in rows per 05 B20 (§2.2).
- **D9:** `draft = true` defined as "absent from the publish view" (§3.1, §5.1). **D10:** location/camera metadata scan and lossless strip (§3.4, §6.1). **D11:** local pre-flight runner and `local-checks`/`stopped-locally` states (§6.3, §7.6). **D13:** discarded saves as local refs, restore endpoints (§5.1, §6.1). **D14:** permissions endpoint and the setup order ending in step-down (§6.1).
- Technical choices: git2 only (05 B1); page-relative URLs and same-origin `tx-refresh.js` (B9); contributions declared in the manifest, `contributor` interface and world removed (S3); one sanitizer with profiles at ingestion and a validating final pass (S6, B10); long-polling replaces SSE, header token on every GET (S9, B23).
- Other 05 Part B fixes: B6 entry states; B13 exemptions only in the plan; B14 excerpt status in `state/`; B15/S7 no `Draft` entity or `drafts/` namespace; B16 one job-state list; B20 built-in semver; B21 `ui/site-checks`; B22 installers; B24 standard slots listed once; B25 `requires-js`; B26 reserved host output names; B27 one budget in both hosts; B28 read-only waivers; B30 references (resolved with D3, PROPOSAL); B31 "Citations" label; B32 moved to §10; B34 left open.
- Also fixed while rewriting: `render` now returns an `output` (page optional, aux files always), so `core.feed` can emit `feed.xml` without a page; `index.json` is requested through `page.search-index` instead of being a module aux file.

## Revision 2026-12-11 (DEC-15)

- External excerpts (EX1–EX6) deferred to iteration 2: fetch, selectors, re-check, `/excerpts/*`, `/captures` and the extension are marked; iteration 1 still parses and validates the `excerpts` part per the approved spec.
- Spec draft 3 approved (image citation form, per-entry references, merged adjacent APA citations); `.md` suffix decided; draft-only media stay local and a live entry marked draft goes offline at the next save; image width/height, lazy loading and large-file warnings confirmed; Push anyway needs confirmation.

## Revision 2026-12-12 (DEC-16)

Applies the accepted phase 01 spike results (S04, S05, S13, S14, S15; reports in `planning/spikes/`).

- §2.2: the `.cwasm` deserialization claim is confirmed; cache key, version strategy and atomic writes added (S15).
- §3.1: Markdown parser decided (pulldown-cmark, two-pass math mask, profile rules, `\[^` escaping, BOM) (S13, S05); Hayagriva rules added (S14).
- §3.6 item 4: NaN canonicalization keeps server builds identical across CPUs; preview parity relies on keeping floats and relaxed SIMD out of output, checked in CI (S05).
- §4.3: deadline reset and monotonic ticks, the memory-limit limiter, and rebuilding render-core's Store after a trap (S04).
- §4.4: rule 2 confirmed; rule 4 says the host call stack is the only re-entry guard (S04).
- §7.5: one BOM rule for both hosts (S05).

## Revision 2026-12-12 (DEC-17)

Applies the accepted phase 02 spike results (S03, S11; reports in `planning/spikes/`).

- §1.1: the page runtime ships KaTeX's CSS and fonts only; math is pre-rendered at build time.
- §3.1: the KaTeX row adds the formula budget (`E-MATH-BUDGET`) and the build-time pre-render with KaTeX 0.18.10.
- §3.2: a "Math pre-rendering" note, with the open questions on where KaTeX runs and how its output meets the policy assertion.

## Revision 2026-12-13 (DEC-19)

Applies the accepted phase 04 spike results (S08, S12; reports in `planning/spikes/`).

- §3.4: the metadata strip is field-level and lossless in all four formats, HEIC included; owner names vs author credit; MakerNote and JPEG trailers stripped (S12).
- §7.6: the frame is laid out under an opaque panel; the pre-flight route adds `crossorigin` and the capability origin in the page's CSP; the runner pauses while the tab is hidden; 1 and 11 run one frame at a time; the blocking set is confirmed (S08).

## Revision 2026-12-13 (DEC-20)

Applies the phase 05 doc review (DEC-20 D1–D10) and the phase 05 PR's proposals, accepted by the user.

- §2.1: contribution `name`s and the `{title}` note in the example; the install-time validation rules (D1, D8).
- §2.2: one site per data folder; dev links refuse `core.*` and block a Save; built-in lock rows keep `sha256` (D5, D8, D9).
- §2.3, §2.4: the `module` value's grammar; header namespaces are inherited and never retyped; "re-enable" deferred (D1, D8).
- §3.1, §4.1: the `Diagnostic` shape; the WIT record gains `part` (D2).
- §3.2: contribution ordering, targets and `{title}`; the canonical URL uses `url` (D8, D10).
- §5.1: site config `url`, entry path rules, the header model (D3, D7, D10).
- §5.3: data folder, store contract and confinement (D4–D6).

## Revision 2026-12-13 (DEC-21)

Applies the phase 06 decisions (DEC-21), accepted by the user.

- §3.1: Markdown follows the reference checker on non-canonical input; the snapshot format and SiteIndex visibility; the publish view fails closed; the formula budget's limits; diagnostic ranges and module attribution.
- §3.3: the fragment profile parses like `block`.
- §3.4: media resolution stays within the entry's own directory; the publish view and the copy plan share it.
- §3.5, §4.1: render-core's own WIT signatures, `E-UNIMPLEMENTED`, `check-imports` and the reproducible build; the world exports `types`.

## Revision 2026-12-14 (DEC-22)

Applies the phase 07 decisions (DEC-22), accepted by the user.

- §1.1: the epoch ticker's lifetime, the call pool's size and worker stacks, and one call at a time per module host.
- §2.1, §2.2, §2.5: strict package reading, the install order, storing the package unchanged and re-hashing it, the start-up scan, lock resolution, uninstall and built-ins.
- §2.4, §4.4: folding in `model`, the renderer owner's parent, schema folding left open; how depth, re-entry and missing-parent refusals reach the guest; diagnostic attribution.
- §2.6, §2.8: the aux-name check at the host boundary; module-sdk's codes.
- §3.6: the determinism corpus and the CI job on three OSes.
- §4.2, §4.3: always-allowed `types`, refused render-core interfaces and foreign engines; the per-call, per-build and crash limits; the output and delta caps deferred to phases 12 and 08.

## Revision 2026-12-14 (DEC-23)

Applies the phase 08 decisions (DEC-23), accepted by the user.

- §3.5: `render-preview(id)`, `E-MODEL`, the `content.*` functions, and the conformance cases in both builds.
- §4.3: the entry caps (`E-BUDGET`), the kept-delta cap, the call pool and `E-HOST-BUSY`; the inline-element cap left for a follow-up.

## Revision 2026-12-14 (DEC-24)

Applies the phase 08 follow-up on entry budgets (DEC-24), accepted by the user.

- §4.3: the entry source cap is 1 MiB, down from 4 MiB; the inline-element cap left open by DEC-23 is dropped, since no cap on elements could close the gap. The model cap stays 16 MiB, and `parse-entry` refuses a larger model; the publish view fails closed on `E-BUDGET` of a published entry.

## Revision 2026-12-14 (DEC-24 follow-up)

Closes DEC-24's known limit, as the user chose.

- §4.3: render-core enforces the 16 MiB `main` cap on an entry's article (`render-preview`; `content.annotated`'s parts together) ahead of page assembly; annotations overlapping dense markup no longer exhaust memory in one editor call.

## Revision 2026-12-15 (DEC-24 follow-up)

The table-cell cap, accepted by the user.

- §4.3: the entry caps add 262,144 table cells per body (`E-BUDGET`), counted before the body is parsed.

## Revision 2026-12-17 (DEC-25)

Applies the phase 12 decisions (DEC-25), accepted by the user.

- §2.6: page assembly checks aux files again, and refuses `.xml` aux files a browser could run script from (`E-AUX-CONTENT`).
- §3.2: assembly's inputs and outputs, `[slots]` overrides, items that need JavaScript, the head order and canonical path, shared files, step 7's coverage, the check-plan entry.
- §3.3: `fragments.json` from `build.fragments(id)`; copies lose ids and runtime vocabulary and pass `assert_policy`.
- §3.5: the `build` signatures; `fragments(id)` replaces `site-outputs`.
- §4.3: the 16 MiB cap on pages and aux files is enforced; no new cap on page parts or slot items.

## Revision 2026-12-17 (DEC-26 to DEC-28)

Applies the phase 09, 10 and 11 decisions (DEC-26, DEC-27 and DEC-28), accepted by the user and folded after DEC-25.

- §3.1: the sanitizer's parsers (html5ever, roxmltree) and policy, `E-SVG` (DEC-26); Hayagriva's features, the APA repairs and `E-CITE-ENGINE` (DEC-27); iteration 1 renders stored excerpts, and the publish view carries their copied media (DEC-27).
- §3.2: step 7's fragment contract and duplicate ids (DEC-26).
- §3.3: the hash, the `div.tx` attributes, what counts as missing, citations and nested transclusions in copies, `inbound` (DEC-28).
- §3.4: uploaded SVG is read as XML (DEC-26).
- §4.1: `refs` and the `content` functions (DEC-27); `embed` for a missing source (DEC-28).
- §4.3: the sanitizer, citation and transclusion budgets.
- §5.1: anchors' inbound references and stored excerpts.

## Revision 2026-12-17 (DEC-29)

The binary and its names are `camilla`, not `site-editor` (DEC-29, asked by the user).

- §1.1, §1.2, §1.4: the `camilla` binary and crate; `camilla open` from the app icon.
- §2.2, §2.8: the data folder `…/camilla`; `camilla module new`.
- §3 (math pre-rendering): the open question names `camilla`.
- §5.1, §5.3: `refs/camilla/discarded/<job>`; the marker file `.camilla-data` (DEC-20 D5).
- §6.4: the session header `X-Camilla-Token`.

## Revision 2026-12-19 (DEC-30)

Applies the phase 13 decisions (DEC-30), accepted by the user.

- §1.2: `engine` gathers the build's inputs first and computes git ids; the new `media-meta` crate.
- §2.6: output caps; aux files and `index.json` written after assembly; no byte order mark on `.xml` aux files.
- §3.1: `index.json` comes from `assembled.index`.
- §3.2: step 6, split between assembly's picture pass and the host's copy plan.
- §3.3: pictures in copies point at the source page's files; `build.fragments` fails closed on an anchored entry with errors; `tx-refresh.js` rebases pictures.
- §3.4: the media allowlist, `E-MEDIA-TYPE`, `E-MEDIA-COLLISION` and the host's copy check; module asset, library and default image paths; picture sizes; `media-meta` and `strip_metadata`; `svg` applied by the build.
- §3.5: `build.entries`, `build.instance`, `build.copy-plan`, `assembled.index`, `editor.sanitize-svg`.
- §3.6: site fixtures and their tree ids on three OSes.
- §4.3: output caps at the render boundary; 10 s per build call; unread large files.
- §8: `engine::gather` and `engine::build` as built.

## Revision 2026-12-19 (DEC-31)

Applies the phase 14 decisions (DEC-31), accepted by the user, and the wasmtime patch upgrade.

- §1.1: one instance per data folder in `<data>/run/`; `open` and `serve` in the foreground, stopped by Ctrl-C or SIGTERM.
- §1.3: the UI is embedded in every build; how its files are cached.
- §3.3, §3.5: `editor.inbound` in render-core's world.
- §3.4: uploads pass `editor.sanitize-svg` and report metadata findings by field.
- §4.4: wasmtime 48.0.12.
- §5.1: ids for files without one (`adopt`); duplicate ids.
- §5.3: audit records in `state/audit/`; `run/` and `logs/` in the data folder.
- §6.1: the entry, media, config and module endpoints as built, `adopt`, the error shape and the 501 stubs.
- §6.2: the snapshot as built; the bundle completed in phase 15 (DEC-32).
- §6.3: the `rev` format, restarts, the window and the wait cap.
- §6.4: exact Host, `Sec-Fetch-Site` per route, sessions, octet-stream uploads, the capability route, `frame-src` = `<origin>/p/`.

## Revision 2026-12-19 (DEC-32)

Applies the phase 15 decisions (DEC-32), accepted by the user.

- §2.2: transpiling at install and `E-MODULE-TRANSPILE`; the glue is made in memory.
- §3.5: the `preview` snapshot profile; the glue's version and decoders.
- §3.6: one canonical NaN for `entry-summary.part`; the 4c smoke matches.
- §4.3: the worker's deadlines, kept deltas and respawn backoff.
- §6.2: what the bundle holds.
- §6.4: `'wasm-unsafe-eval'` only on the worker's script.
- §7.1, §7.3: each worker compiles its own modules; what respawns it.
- §7.4: links, the page's `<base>` and the frame CSP.
- §7.5: the glue's decoders; the output profile.

## Revision 2026-12-24 (DEC-34)

- §1.1: an entries page instead of an entry tree.
- §3.2: section ids, contents and the light/dark script on published pages.
- §6: `GET, PUT /preferences`.
- §7.2: the Markdown pane. §7.4: the preview replaces the editor.

## Revision 2026-12-25 (DEC-35)

- §3.1: files under `_source/_drafts/` are drafts and are never carried.
- §3.2: forward pages and the moved-post strip.
- §3.3: `inbound` lists ordinary links too.
- §3.5: `suggest-address`, `check-address` and `build.forwards`.
- §5.1: drafts without a path, media that move with their entry, former and remembered addresses, deleted entries, labels, dates, the two groups.
- §5.1, after the security review: when a deleted entry is hidden, and when it is removed.
- §6.1, §6.3: publishing named entries, Unpublish, Undo, deleted entries, the 409 `address`, the `waiting` state.

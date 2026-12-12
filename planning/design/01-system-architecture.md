# 01 · Core system architecture

Status: design draft for review, 2026-12-11. Covers components and packaging, the module system, `render-core`, the host API (WIT), the data model, the editor service API and the preview. The publish pipeline, CI/responsive checks and threat model are covered in sibling docs; here they appear only at their interfaces (§8). **PROPOSAL** marks my own ideas. **CONFLICT** marks a tension with a requirement, a decision or the approved annotation spec.

## 0. Shape in one paragraph

One Rust binary on the author's desktop, loopback only, serves an embedded Vue UI, hosts modules as WASM components in wasmtime, builds `site/` and publishes through GitHub. A module is a package (manifest, renderer `.wasm`, TS/CSS libraries, editor custom element) that reaches shared services only through the host imports of one WIT world. Those services live in `render-core`, pure Rust built twice: natively for the server, and as a WASM component that the browser's preview worker uses as host for the same module `.wasm` bytes (DEC-1, DEC-10). Storage sits behind a `Store` trait so S3 can replace the file system later (E4).

---

## 1. Components and packaging

### 1.1 Components

| Component | Runs in | Responsibility | Traces |
|---|---|---|---|
| **Editor service** | one native process, `127.0.0.1` only | HTTP API + SSE, session, workspace storage, module registry and wasmtime host, site build, publish jobs, GitHub, excerpt fetch | E1, E6, M2, P2, DEC-1 |
| **Host UI** | browser tab | app shell, entry tree, setup wizard, publish panel; mounts module editors | E1, DEC-4, DEC-5 |
| **Module editors** | host UI realm (a frame shim later) | one custom element per module, using the `editor-api` contract; a generated `<ek-form>` is the default | M1a, DEC-4 |
| **Preview worker** | dedicated Web Worker | runs `render-core.wasm` plus the module components (JS glue made by jco's transpiler) against a site snapshot | E5, DEC-1, DEC-10 |
| **Preview frame** | sandboxed iframe with an opaque origin | shows the rendered page with the real site CSS, libraries and KaTeX | D3, DEC-7 |
| **Page runtime** | published site | `ann-focus.js`, `cite-popup.js`, `tx-refresh.js`, `list-search.js`, KaTeX bootstrap | AN10–AN19, B5–B6, TR3, A3, DEC-7 |
| **GitHub integration** | inside the service | App manifest flow, OAuth + PKCE, tokens, git push, PR/auto-merge, repo automation | R1–R5, DEC-2, DEC-3, DEC-11, DEC-13 |
| **Capture extension** (later) | author's Chrome or Firefox | captures excerpts and posts them to the service after pairing | EX5, EX6 |

```mermaid
flowchart LR
  subgraph Browser
    UI[Host UI - Vue] -->|properties / events| ME[Module editor elements]
    UI <-->|postMessage| W[Preview worker: render-core.wasm + module wasm]
    W -->|HTML| F[Preview frame, opaque origin]
  end
  subgraph Service[Editor service - one binary]
    API[api: REST + SSE + session] --> ENG[engine: index, build]
    ENG --> MH[module-host: wasmtime] --> RC[render-core native]
    ENG --> ST[(Store: LocalFs / S3 later)]
    API --> PUB[publish] --> GH[github]
  end
  UI <-->|REST, SSE| API
  F -->|GET /p/cap/...| API
  EXT[Capture extension] -.->|paired token| API
  GH --> GitHub[(GitHub repo, Actions, Pages)]
```

**PROPOSAL: Vue 3 + Vite + TypeScript for the host UI.** Vue's custom-element interop is first-class; React 19 still needs wrappers for typed events (module-editor-ui.md §1). The heavy editors are custom elements, and one generic `<ModuleEditorHost>` mounts any of them, so the choice is cheap to reverse. The editor kit is written in Lit.

**Process model.** tokio + axum. Wasmtime calls are synchronous, so they run on a bounded blocking pool, with one epoch-ticker thread. One instance runs per OS user, guarded by a lock file plus a local socket (localhost-security.md A.3). `site-editor open` asks a running instance for a fresh boot token, or starts one. An in-process broadcast bus feeds SSE (§6.3).

### 1.2 Rust workspace

| Crate | Responsibility | Targets |
|---|---|---|
| `model` | stable IDs, header, entry, diagnostic and manifest types | native, wasm32 |
| `render-core` | everything in §3; no I/O | native, wasm32 |
| `render-core-wasm` | component wrapper: host interfaces plus editor and snapshot APIs | wasm32 component |
| `module-sdk` | guest crate: bindings, typed fields, native `MockHost` linking the real `render-core` | wasm32, native |
| `module-host` | packages, install, manifests, inheritance, wasmtime linker, limits, precompile cache, browser transpile | native |
| `store` | `Store` trait, `LocalFs`; S3 later | native |
| `engine` | SiteIndex, build phases, incremental graph, check plan, snapshot export | native |
| `excerpts` | EX2/EX3 fetch, selectors, sanitizing, re-checks | native |
| `github` | App manifest flow, OAuth + PKCE, keyring, REST, git (gix) | native |
| `publish` | output → commit (source + site) → branch → PR → auto-merge | native |
| `api` | routes, session, SSE, preview bundle, capability route, embedded UI | native |
| `site-editor` (bin) | CLI: `open`, `serve`, `build`, `module {new,build,pack,test,link}`, `doctor` | native |
| `xtask` | builds UI, wasm and built-in modules; runs golden suites | native |

Outside the crates: `wit/` (the `site:module` package), `modules/<name>/` (built-in modules: Rust crate, `ts/`, `module.toml`) and `ui/`, a pnpm workspace (`host`, `editor-kit`, `preview-worker`, `page-runtime`).

**Layering rule.** `render-core` depends only on `model`: no I/O, clock, randomness, tokio or wasmtime, and only ordered maps or fixed-seed hashing. CI builds it for `wasm32-unknown-unknown` and asserts that the component imports nothing outside our WIT (no WASI). Output is byte-deterministic, so re-saving produces no git diff.

### 1.3 One binary with embedded assets

`cargo xtask dist` builds `ui/` with Vite; builds `render-core.wasm` and transpiles it with `js-component-bindgen` (jco's transpiler core, a Rust crate with `transpile` and `InstantiationMode`) in **sync** mode; and packs the built-in modules (`.sitemod`, §2.1). `rust-embed` embeds all of it in `api`, served `Cache-Control: immutable`. Built-ins are written read-only to the module store on first start, versioned with the editor.

### 1.4 Installer (E6: desktop only)

| OS | Artifact | Launcher |
|---|---|---|
| macOS | universal binary in a signed, notarized `.app` (dmg); Homebrew formula | the app icon runs `site-editor open` |
| Windows | signed MSI | Start-menu shortcut |
| Linux | tarball + shell installer; `.deb`/`.rpm` | `.desktop` file |

`dist` (formerly cargo-dist) covers shell, PowerShell, Homebrew and MSI installers, but has no macOS pkg/dmg, so the `.app`/dmg is a custom CI step (codesign, notarytool). No auto-update in v1. A Tauri shell stays optional and doesn't change the API.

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
assets/          icons and images the renderer references
browser/         added at install: transpiled glue + core wasm (not shipped)
```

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

[[libraries]]                            # M1b
name = "recipe-timer"
script = "lib/recipe-timer.js"
css = ["lib/recipe-timer.css"]
custom-elements = ["recipe-timer"]       # extends the sanitizer allowlist
needs-js = true

[header]                                 # A7: own namespace only
"recipe.serves" = { type = "integer", nullable = true }

[checks]                                 # P5
add = ["recipe-steps-visible"]
[[checks.waive]]
check = "horizontal-overflow"
scope = { selector = ".recipe-gallery" } # narrow exemption (P5d)
reason = "Gallery scrolls sideways by design"

[slots]
provides = ["entry-header"]              # inner slots its pages expose (A5)

[capabilities]                           # import list = permission list (§4.2)
imports = ["content", "site", "assets", "transclusion", "diagnostics", "parent"]
```

**Field schema** (M1c): JSON-Schema-like, with kinds `text`, `markdown`, `annotated-entry`, `media-ref`, `entry-ref`, `transclusion`, `references` (CSL-JSON), `layout`, `list`, `group`. Each field binds to a header key or a section (§5.2).

**Install-time validation:** id and semver syntax; no waiver of `blank-screen` or `broken-resources` (P5e); a reason on every waiver; header keys in the module's own namespace; the component's actual imports ⊆ `capabilities.imports`; `describe()` output equals `schema.json`; supported `host-api` and `editor-api`.

### 2.2 Installation and discovery (M2)

- **Install root:** the per-user data directory (e.g. `$XDG_DATA_HOME/site-editor`), reached only through the `Store` namespace `modules/` so E4 can map it to S3. Layout: `modules/<id>/<version>/…`.
- **Install:** unpack, verify hashes, validate, precompile (`Component::serialize` into `cache/…/<wasmtime-version>.cwasm`, deserialized only from our own cache; unsafe-deserialization claim unverified, confirm in spike), transpile for the browser.
- **Discovery:** at start, scan `modules/*/*/module.toml` into the registry. **Dev links** (`module link <dir>`) point at a build directory that is watched and hot-reloaded into open previews.
- **Site lock (PROPOSAL):** `_source/_site/modules.lock` records id, exact version and sha256 of every module the site uses, parents included; missing or mismatched modules raise an install prompt. `_`-prefixed paths under `_source/` are reserved for system files, so no entry path starts with `_`.

### 2.3 Versioning and compatibility

| Axis | Rule |
|---|---|
| Module | semver; a major bump means the field schema or content format changed incompatibly |
| Entry → module | header `module = "core.blog@1"` (id + major); the lock pins the exact version; an upgrade within a major rebuilds the site |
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
| Checks | inherited; the child may add, waive with a reason, or re-enable |

At run time each module in the chain is a **separate instance in its own Store**. The host wires the child's `parent` import to the parent instance's `renderer` export, and so on up. No interface lets a parent reach a child (M6).

### 2.5 Lifecycle

| Stage | When | Who | Result |
|---|---|---|---|
| install / load | user action / startup | module-host | registry entry, effective manifest, compiled code |
| `describe` | pack (writes `schema.json`), load (verify) | export | schema, default instance |
| `validate` | every edit (worker), every build | export | diagnostics; errors block publish |
| `render` | preview, build | export | `option<page>` |
| `contribute` | once per contributing instance | optional export | targeted contributions (A5) |
| `organize` | composite editor action | optional export | organizational changeset (A7) |
| uninstall | user action | module-host | refused while instances use it |

Every export is a pure function of (instance, read-only site view): no clock, randomness or state between calls.

### 2.6 Instance model (M3)

- **Every instance is an entry**: one source file whose header names the module. The default SPA instance is the root entry `_source/index.md`, created by setup (W1).
- `render` returns `option<page>`: at most one HTML page, at `site/<path>/index.html` (R6).
- **PROPOSAL:** an instance may also emit **auxiliary non-HTML files** into its own output folder (`feed.xml`, `index.json`, `fragments.json`). They aren't pages, so M3 holds; `.html` auxiliary files are rejected.
- Other content comes in only through host imports: queries (A2), transclusion (TR) and composite members.

### 2.7 Built-in modules

| Module | Reqs | Parent | requires-js | Output | Notes |
|---|---|---|---|---|---|
| `core.spa` | S1, D1–D3, W1 | none | **PROPOSAL:** no (progressive enhancement) | root page | WYSIWYG element with hero, layout, footer; libraries `spa-hero`, `spa-layout`, `spa-footer` (D2) |
| `core.blog` | B1–B6, AN1–AN20 | none | yes (AN20) | page per entry | element wraps Tiptap (DEC-6), loads/saves through `render-core.wasm` (DEC-8); `render` calls `content.annotated` |
| `core.aggregator` | A1–A3 | none | no | page + `index.json` | full list in the HTML; `list-search.js` adds search, filters, "No entries found."; query-based |
| `core.feed` | A4, A5 | none | no | no page; `feed.xml` | contributes a `head-link` (`rel=alternate`) and a header feed link to targeted pages |
| `core.multipart` | A6, A7, M3 | `core.blog` | yes (inherited) | one page | composite; intro via `parent.render`; members by query (`series`, ordered by `part`) or explicit list; reorder via `organize` |
| `core.minibook` | A6, A7, M3 | none | no (own chrome) | one page | composite; explicit contents tree (A6c); keys like `minibook.chapter` |

**Composites (PROPOSAL).** Two build phases: leaf instances render first; composites render second, reading each member's rendered `main` through `site.member-main`. In v1 a composite can't contain a composite (diagnostic). The editor mints annotation IDs **site-unique** (it holds the snapshot) and page assembly rejects duplicate DOM IDs, so stitched entries keep the approved markup. M7 works per element (spec §3.9): render-core adds the noscript treatment whenever the page contains a `data-requires-js` element, so a minibook hides only its embedded blog chapters when JavaScript is off.

### 2.8 Authoring a user module (M4)

`site-editor module new recipe --parent core.blog` scaffolds a Rust `cdylib` on `module-sdk`, a `ts/` directory (editor and libraries; the author brings Node and a bundler) and a `module.toml`.

```rust
use module_sdk::{prelude::*, content, parent};

struct Recipe;
impl Renderer for Recipe {
    fn render(inst: Instance) -> Result<Option<Page>, Vec<Diagnostic>> {
        let f: RecipeFields = inst.fields()?;                 // typed from the schema
        let mut page = parent::render(&inst)?.unwrap_or_default();  // delegate (M6)
        page.main += &content::markdown(&f.method, Profile::Block, None)?;
        page.libraries.push("recipe-timer".into());
        Ok(Some(page))
    }
}
export_module!(Recipe);
```

`module build` runs `cargo build --target wasm32-unknown-unknown`, wraps the result as a component (`wit-component`, in-process), runs `describe` to write `schema.json`, and checks the imports. `module pack` makes the `.sitemod`; `module test` runs golden fixtures in wasmtime with fuel; `cargo test` runs natively against `MockHost`; `module link` gives hot reload.

---

## 3. render-core (DEC-1, DEC-7, DEC-8, DEC-10)

### 3.1 Responsibilities

| Area | What it does | Traces |
|---|---|---|
| Envelope | **PROPOSAL:** every entry format reuses the approved envelope (TOML front matter + named `::: part`s); each format lists its parts | A7, spec §1.3 |
| Markdown | CommonMark + GFM + the §1.8 math tokenizer; profiles inline, block, note, fragment; atoms with byte ranges (spec §1.7). Parser (pulldown-cmark offsets vs comrak sourcepos) chosen by a spike against the cases | B2, AN8 |
| Annotations | the approved spec in full: tokens, positions, validation, numbering, segments, markup, canonical serializer, editor model JSON | AN1–AN20, DEC-8 |
| Citations | CSL via **Hayagriva** (official CSL styles; ~100 bundled, incl. APA and Chicago). References stored as CSL-JSON in the entry's `references` part (name reserved by the spec); the CSL-JSON mapping is a spike item. render-core assigns b-numbers (B5: same source + locator reuses, new locator gets a new number in short form); APA in-text "(Smith, 2020)" (B6). Emits markers with pop-up text, endnotes and bibliography; `cite-popup.js` does hover/tap/focus/Escape; without JS a marker is a link to its endnote | B4–B6 |
| Sanitizer | allowlist (ammonia/html5ever style): standard elements, `data-*`, ARIA, manifest custom elements; never `script`, `style`, `on*`, `iframe`, `javascript:`. Applied to all module output, contributions, excerpts | SEC5, EX4 |
| SiteIndex | entries by stable ID, path, header, tags, typed properties; queries; anchors; reference graph; asset metadata. One code path for server and snapshot | A2, A6, A7 |
| Page assembly, transclusion, assets | §3.2–§3.4 | A5, AN20, M7, TR, R6, R7 |
| KaTeX | TeX passes through in `.math` (spec §3.5); pinned KaTeX added only to pages with math | DEC-7 |
| Search index | `index.json` per aggregator instance `{id, url, title, subtitle, date, tags}`; Pagefind later for full text | A3 |
| Diagnostics | one type: code, severity, location (entry, part, range), origin (`render-core`, `module:<id>`, `host`) | AN6, SEC5 |

**Citation syntax (PROPOSAL):** Pandoc-style `[@ref-id, p. 45]` as one indivisible inline atom (a marker inside is E-ATOM), to be fixed in the Markdown-profile spec DEC-6 leaves open.

### 3.2 Page assembly

1. **Sanitize the module's `page`.** Inner slots in `main` are `<site-slot name="…">` placeholders declared in `slots.provides`.
2. **Fill slots:** standard `head-links`, `header`, `after-entry`, `footer`, plus inner slots. Contributions are filtered by target; a `needs-js` contribution on a page without JS-requiring content is dropped with a warning (A5, M7). Order: the author's override (`config.toml [slots]`, which can also hide or move), then declared `order`, then module id. v1 items are structured (`head-link`, `link`) and rendered by render-core templates; no raw HTML (A5).
3. **Head (AN20, N-META):** title, description, Open Graph, canonical URL (domain + path), `lang`, alternate links.
4. **Noscript (M7):** if any element carries `data-requires-js`, add the head `<style>` and body notice (spec §3.9).
5. **Scripts:** library names resolve to hashed `/shared/…` URLs, deduplicated across the chain; runtime scripts and KaTeX only when used.
6. **Assets:** rewrite references, emit the copy plan, add `width`/`height` (§3.4).
7. **Final pass:** sanitize the whole body; reject duplicate IDs.
8. **Check plan:** per page, effective checks, waivers (reason, module) and scoped exemptions, also marked `data-check-exempt="…"` on the element (P5).

**Waivers on combined pages (A5), PROPOSAL:** the page module's waivers apply page-wide. Contributions can't waive; they may carry element-scoped exemptions inside their own slot, reported under the contributing module.

### 3.3 Transclusion (TR1–TR6)

- **Anchors (TR6):** zero-width markers `[]{anchor-start=ID}` … `[]{anchor-end=ID}` in the L2 token layer, under the same atom rules (E-MATH, E-CODE, E-ATOM); a block anchor is a range covering the block; IDs unique per entry. **CONFLICT (approved spec):** draft 2 makes any other `[]{` token E-LEX, so anchors need a draft-3 amendment with checker cases. HTML IDs or block attributes can't express ranges across blocks.
- **Addressing:** a `transclusion` field holds `entry-id#anchor-id`. Stable IDs survive moves, and only entries can be named, so sources are same-site by construction (TR4).
- **Build (`transclusion.embed`):** render-core renders the anchored range with the **fragment profile** (no annotation wrappers, numbers or note links; math passes through; citations become text), sanitizes it, and returns `<div class="tx" data-tx-src="/blog/on-margins/" data-tx-anchor="a1" data-tx-hash="sha256-…">COPY</div>` (TR5). A missing source yields the TR2 message plus `W-TX-MISSING`, shown in the editor too. Each call records a page → (entry, anchor) dependency.
- **Source side:** a page with anchors gets `fragments.json` (`{anchor: {hash, html}}`) in its folder.
- **Runtime `tx-refresh.js` (TR1, TR3):** fetches each source's `fragments.json` once, through the HTTP cache; swaps the copy only if the hash differs (TR5); 404 or missing anchor → TR2 message; network error → keep the copy. Space reservation is DEC-12 check 16 (CI doc). Without JS the copy is the content.
- **Editor:** inbound anchor references in the SiteIndex drive the warning before a used anchor is renamed or deleted (TR6). Incremental builds re-render dependents, so copies are fresh at every publish; live refresh covers pages not rebuilt.

### 3.4 Asset pipeline (R6, R7)

- **Entry media:** resolved relative to the entry's source directory (missing = error) and copied into `site/<entry>/` for each entry that uses it (R6). Output-name collisions are errors.
- **Module assets:** `module:<path>`, child first then ancestors (M5) → `site/shared/m/<id>/<version>/…`. Libraries, runtime, KaTeX → `site/shared/…`, content-hashed, deduplicated.
- **PROPOSAL (adopts R7's unconfirmed suggestions):** `width`/`height` from image headers (`imagesize`, pure Rust; the browser reads them from the snapshot), `loading="lazy"` except on the first image in `main`, a warning on uploads over 1 MB. Video needs an author-supplied aspect ratio in v1. No resizing (R7).

### 3.5 Native and WASM builds

| | Native | WASM |
|---|---|---|
| Built as | rlib | `wasm32-unknown-unknown` + wit-bindgen → `wit-component` → `js-component-bindgen` (sync) |
| Used by | `module-host` (implements the imports in wasmtime) and `engine` (assembly) | preview worker: host for the modules, plus the editor API for Tiptap load/save (DEC-8) |
| Site data | SiteIndex built by `engine` | the same SiteIndex, loaded from the snapshot plus deltas |
| Asset URLs | relative output paths | capability URLs (§6.4) |

`render-core-wasm` exports (a) the same host interfaces the modules import, so in the browser module imports wire **directly** to render-core exports, with no hand-written JS adapters (closing the drift risk in wasm-modules.md §3); (b) `editor`: `parse-entry`, `serialize-entry`, `render-preview` (spec §4.6); (c) `snapshot`: `load`, `apply-delta`, `enter-call`/`exit-call`. The last pair stands in for wasmtime store data: glue brackets each module call with the caller's identity, for asset scoping, dependency recording and attribution.

### 3.6 Golden tests

1. **Spec conformance:** the 56 `.case` files plus new cases (lists, block quotes, tables, anchors, citations), added to the checker first (spec §5.8).
2. **Host-function fixtures:** `tests/host/<interface>/<function>/<case>.{in,out}.json`; a meta-test enumerates the WIT and fails if any function lacks one (DEC-10).
3. **Site fixtures:** `tests/sites/<name>/_source/…` must produce the expected `site/` tree byte for byte, built with the built-in modules in wasmtime (with fuel).
4. **Runners:** the same fixtures run natively, as WASM in Node, and as WASM in a Playwright worker on Chromium, Firefox and WebKit, compared byte for byte. `UPDATE_GOLDEN=1` regenerates; changes are reviewed as diffs.
5. **Parity sentinel (PROPOSAL):** in dev builds, publish compares each changed page's server output hash with the worker's last preview (URL profile normalized) and logs drift.

---

## 4. Host API exposed to modules

### 4.1 WIT sketch

```wit
package site:module@0.1.0;

interface types {
  type entry-id = string;
  type json = string;      // nested values cross as JSON: WIT has no recursive types
  type html = string;      // module HTML is always re-sanitized by the host
  enum severity { error, warning, info }
  record diagnostic { severity: severity, code: string, message: string,
                      entry: option<entry-id>, field: option<string>,
                      range: option<tuple<u32, u32>> }
  record instance { id: entry-id, path: string,
                    header: json,                            // whole dictionary (A7)
                    sections: list<tuple<string, string>> }  // part name -> source
  record head-meta { title: string, description: option<string>, image: option<string>,
                     image-alt: option<string>, published: option<string>,
                     modified: option<string> }
  record page { main: html, head: head-meta,
                libraries: list<string>,                     // M1b names
                aux-files: list<tuple<string, list<u8>>> }   // non-HTML outputs (§2.6)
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

interface site {           // read-only site data (A2, A6, A7)
  use types.{entry-id, json, html, diagnostic};
  record entry-summary { id: entry-id, path: string, url: string, module: string,
                         title: string, subtitle: option<string>, date: option<string>,
                         tags: list<string>, series: option<string>, part: option<f64> }
  record query { modules: list<string>, path-prefix: option<string>,
                 tags-all: list<string>, series: option<string>,
                 where-eq: list<tuple<string, json>>, order-by: list<string>,
                 limit: option<u32> }
  get: func(id: entry-id) -> option<entry-summary>;
  find: func(q: query) -> list<entry-summary>;
  header: func(id: entry-id) -> option<json>;
  member-main: func(id: entry-id) -> result<html, diagnostic>;   // composites, phase 2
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
  use types.{instance, page, json, diagnostic};
  describe: func() -> json;
  validate: func(inst: instance) -> list<diagnostic>;
  render: func(inst: instance) -> result<option<page>, list<diagnostic>>;   // M3
}

interface parent {         // imported; host routes it to the parent's renderer (DEC-9)
  // same three functions as `renderer`: describe, validate, render
}

interface contributor {    // A5
  use types.{instance};
  record link-item { rel: option<string>, mime: option<string>, href: string,
                     label: string, icon: option<string> }
  variant item { head-link(link-item), link(link-item) }
  record target { modules: list<string>, path-prefix: option<string> }
  record contribution { slot: string, target: target, item: item,
                        order: s32, needs-js: bool }
  contribute: func(inst: instance) -> list<contribution>;
}

interface org-write {      // A7: callable only while organize() runs
  use types.{entry-id, json, diagnostic};
  set: func(entry: entry-id, key: string, value: option<json>) -> result<_, diagnostic>;
}

interface organizer {
  use types.{instance, json, diagnostic};
  organize: func(inst: instance, action: json) -> result<_, list<diagnostic>>;
}

world content-module {
  import content; import site; import assets; import transclusion;
  import diagnostics; import parent;
  export renderer;
}
world contributing-module { include content-module; export contributor; }
world composite-module    { include content-module; import org-write; export organizer; }
```

A module that both contributes and composes uses a world that includes both. All functions are synchronous and WASI-free, as research/wasm-modules.md §6 requires for jco.

### 4.2 Imports as the capability model

| Import | Grants | Limits |
|---|---|---|
| `content` | Markdown, annotations, citations | pure; input caps |
| `site` | read-only summaries, headers, config | no raw sections of other entries; `member-main` for composites only |
| `assets` | resolve media and module assets; records usage | entry's directory + module chain |
| `transclusion` | same-site fragment with fallback copy; records the dependency | entry IDs only (TR4) |
| `diagnostics` | report | capped per call |
| `parent` | delegate to the parent | an error stub when no parent |
| `org-write` | set `series`, `part`, `tags`, own-namespace keys | only during `organize`; only entries of modules in manifest `organizes`; never sections, `id`, `module`, path; writes form a changeset the UI applies as one undo step and the server re-validates (`PATCH /org`) |

The host links only the interfaces in `capabilities.imports`, so a component importing anything else fails to instantiate. No WASI is linked. In v1 the author approves the list at install (SEC5); it is the hook for SEC1 policy later.

### 4.3 Limits and containment (SEC5)

| Concern | Server (wasmtime) | Browser (worker) |
|---|---|---|
| Runaway CPU | epoch deadline per call: 2 s (manifest may raise to 10 s) | watchdog terminates the worker after 5 s and respawns it (§7.3) |
| Memory | `StoreLimits`: 256 MiB linear memory | OOM kills the worker; respawn |
| Host-side inputs | source ≤ 4 MiB, ≤ 5,000 query results, `main` and aux files ≤ 16 MiB each | same `render-core` code |
| Crash | trap → `Err`; Store dropped; diagnostic names module + instance; build cache keeps the last good page | `onTrap` discards the instance; error panel |
| Ambient authority | no WASI; only linked imports | glue receives only render-core exports |
| Bad output / content | sanitizer, URL policy, ID uniqueness, asset checks; no write import during `render`; the host writes all output | same |
| Determinism | no clock or random imports; fuel in golden tests | same |

Module **editor** JavaScript runs in the host UI realm in v1, so a buggy editor can misuse the session API. The remedy is `isolation = "frame"` (module-editor-ui.md §5); flagged for the threat-model doc.

### 4.4 Reentrancy rules (DEC-9)

1. Host imports return data; none calls back into its caller.
2. `parent.*` runs in a **different instance**: the parent's own Store, held in the child's host state (spike: confirm with wasmtime). The parent's imports reach only its own ancestor.
3. A render never triggers another module's render synchronously. Composite members are rendered beforehand (build phase 1, or memoized first in the worker) and read via `member-main`.
4. `contribute` and `organize` are top-level calls, never nested in `render`.
5. Depth is bounded by the chain (≤ 8). The host keeps a call stack and returns an error rather than trapping, so `Trap::CannotEnterComponent` can't occur by design.
6. Each top-level call gets a fresh instance; no state carries across calls.

---

## 5. Data model

### 5.1 Entities

| Entity | Key fields | Stored in | Traces |
|---|---|---|---|
| Site | config (domain, title, `lang`, citation style, default image, slot overrides), module lock | `_source/_site/` | G2, B4, A5 |
| Entry | **stable ID** (lowercase ULID), path (from file location), header, sections, ETag | `_source/<path>.md` | R4, A6a |
| Header | well-known typed nullable fields + free-form keys + module-namespaced keys | TOML front matter | A7 |
| Section | name, raw source | `::: name` part | spec §1.3 |
| Module instance | entry ID, resolved module (id, version, chain), validated fields, diagnostics | derived | M3 |
| Page | URL, HTML, head metadata, libraries, assets, aux files, dependencies, check-plan entry | `site/<path>/index.html` | R6, P5 |
| Asset | source path, sha256, MIME, size, width/height, users | next to the entry | R6, R7 |
| Anchor | entry ID, anchor ID, part, gap range, inbound references | markers in the entry | TR6 |
| Reference | CSL-JSON item | `references` part | B1, B4 |
| Excerpt capture | ID, source URL, selectors (text quote + prefix/suffix, text position, structural range), document metadata (title, canonical, DOI/citation tags), sanitized HTML copy, per-item media choices, captured-at, last-checked, status | `excerpts` part (JSON lines); copied media next to the entry | EX2–EX6 |
| Draft | entry ID, base ETag, source | Store `drafts/` | DEC-13 |

**Well-known header fields** (A7): `id`, `module` (required), `format`, `date`, `updated`, `draft`, `tags`, `series` (string or null), `part` (number or null), `description`, `image`, `image_alt`, `lang`. Free-form keys are allowed. Module keys live in TOML tables named for the namespace (`[minibook]`). A wrongly typed key is a validation error.

**Entry path.** Logical path `blog/on-margins` is the file `_source/blog/on-margins.md` and renders to `site/blog/on-margins/index.html`; the root entry is `_source/index.md`. **CONFLICT (minor, R4):** R4 stores content "under `_source/path/to/entry`"; the `.md` suffix is my addition (GitHub previews, tooling) and can be dropped. The spec's `slug` key becomes derived (last path segment) and isn't stored.

```toml
+++
id = "01jfz3k2q8m4v7x9b2c5d8e1f0"
module = "core.blog@1"
format = "blog-entry/1"
date = 2026-12-09
tags = ["wasm", "rust"]
series = "rust-wasm"
part = 3
[minibook]
chapter = "c1s3"
+++
::: title
…
```

### 5.2 Field binding

A schema field binds to a header key (scalars, entry or media references, organization) or a section (Markdown, annotated parts, `references`, `excerpts`). The blog keeps the spec's parts plus `references` and `excerpts` (**PROPOSAL**, part of the draft-3 amendment). The SPA stores `hero`, `layout` (JSON) and `footer` as parts.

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

Namespaces: `workspace/` (repo working tree), `drafts/`, `modules/`, `cache/`, `state/`. Keys are validated logical paths, never OS paths. `LocalFs` writes atomically (temp + rename) with sha256 ETags; concurrency is optimistic (`If-Match`), covering several tabs and external edits. Publish receives a `Tree` (key → bytes), not a `.git` path: local mode commits it with gix in the local clone; a hosted mode could use the Git Data API (not designed).

---

## 6. Editor service API

### 6.1 Resources (`/api/v1`, JSON)

| Endpoint | Purpose |
|---|---|
| `POST /boot` | swap the one-time token for the session cookie + CSRF token |
| `GET /status` · `GET /events` | service/auth/repo/job state · SSE stream (§6.3) |
| `GET, PUT /site/config` | site configuration |
| `GET /entries?q=` · `POST /entries` | list summaries · create `{module, path}` (mints the stable ID) |
| `GET, PUT /entries/{id}` | source + ETag + diagnostics · save (`If-Match`) to the draft store and the workspace |
| `POST /entries/{id}/move` · `DELETE /entries/{id}` | change the path (ID kept) · delete; both return 409 with the dependents unless `force` |
| `PATCH /org` | changeset from `organize`, re-validated against org-write scope (A7) |
| `POST /entries/{id}/assets` | upload media; returns asset metadata (R7 size warning) |
| `GET /modules` · `POST /modules/install` · `POST /modules/link` · `DELETE /modules/{id}/{ver}` | module registry (M2) |
| `GET /preview/bundle` · `GET /preview/snapshot` | preview code and data (§7) |
| `POST /publish` · `POST /publish/{job}/discard` | Save (P2): start a job · DEC-13 discard |
| `GET, POST /setup/*` · `GET /oauth/callback` | onboarding steps · loopback OAuth redirect (`state` + PKCE) |
| `POST /excerpts/fetch` · `POST /excerpts/recheck` | EX2 server fetch · EX3 "check sources" |
| `POST /captures` | EX5 extension (paired token) |
| `POST /auth/logout` | revoke the token, delete it from the keyring, zeroize, end sessions |
| `GET /p/{cap}/…` (outside `/api`) | preview resources (§6.4) |

**Setup** (R1, R2, R5, DEC-2, DEC-3) is a resumable, idempotent state machine (`state/setup.json`): register the GitHub App (manifest flow) → authorize (web flow + PKCE) → verify → choose or create the repo → install the app on it → automation (workflows, auto-merge, required checks, Pages source, domain) → seed the site (root SPA entry, config, lock). GitHub details belong to the publish doc.

### 6.2 Preview delivery (DEC-10)

`GET /preview/bundle` lists the URLs of render-core's glue and core wasm; each module's glue, core wasm, editor script and libraries; the page runtime; the pinned KaTeX; the snapshot `rev`; and the session's capability prefix. `GET /preview/snapshot` returns the serialized SiteIndex: every entry's header and sections, anchors, references, asset metadata, config and manifests (compressed; a few MB for a personal site).

### 6.3 Status streaming: SSE

**SSE**, not WebSocket: traffic is one-way (commands use REST), EventSource reconnects with `Last-Event-ID`, and it avoids the WebSocket hijacking path (localhost-security.md A.1). Events: `snapshot.delta {rev, origin, ops}`, `diagnostics {entry, list}`, `module.changed`, `job.progress {job, stage}` (build → push → pr → checks → merged → deployed, or `failed{viewports, criteria, run_url}` per DEC-13), `auth.state`, `setup.state`. A gap beyond the replay buffer yields `resync`.

### 6.4 Session and auth (research/localhost-security.md)

- **Bootstrap:** bind `127.0.0.1:0`; a one-time token (60 s) in a 0600 HTML file redirects to `/boot#t=…`, which swaps it for a `sid` cookie (`HttpOnly; SameSite=Strict`) and a CSRF token. Always: `Host` allowlist, `Sec-Fetch-Site` not `cross-site`, no CORS headers.
- **GET and SSE:** cookie only. Browsers omit `Origin` on same-origin GET and EventSource can't add headers; GETs have no side effects.
- **Mutations:** cookie + exact `Origin` (with port) + `X-CSRF-Token`.
- **`/p/{cap}/…` (PROPOSAL, flagged for the threat-model doc):** a 256-bit per-session capability, GET only, serving only immutable preview resources (glue, wasm, libraries, runtime, KaTeX, media by hash), never sources or API data. It sends `Access-Control-Allow-Origin: *` without credentials (the opaque-origin frame loads module scripts and fonts in CORS mode) and is exempt from the `Sec-Fetch-Site` rule (opaque-origin requests count as cross-site). The Host allowlist still applies.
- **`/captures`:** pairing token plus the paired extension's `Origin` (EX5).
- **CSP** for the UI: `script-src 'self' 'wasm-unsafe-eval'`, `connect-src 'self'`, `frame-src` = capability prefix.
- **GitHub tokens** never leave the server (keychain refresh token, in-memory access token; DEC-2).

---

## 7. Preview architecture (E5, DEC-10)

### 7.1 At editor start

1. The UI shell loads (embedded, cached) and calls `/preview/bundle`.
2. The worker compiles render-core and every module's core wasm in parallel (`WebAssembly.compileStreaming`) and instantiates render-core.
3. The worker loads `/preview/snapshot`; the main thread opens SSE from `rev`.
4. The open entry renders. From here on, **no render waits on the server**.

### 7.2 Keeping the snapshot current

- **Local edits:** `module-change` → host UI store → worker `apply-delta` → re-render, debounced (~100 ms) and generation-numbered so stale results are dropped. Autosave (`PUT`, `If-Match`) runs independently; the server's echoed delta carries the client's change ID and is ignored.
- **External changes** (file watcher, uploads, module install or link, git pull) arrive as SSE deltas; module changes reload code in the worker.
- **A gap** in `rev`, or `resync`, reloads the full snapshot.

### 7.3 Worker

- One long-lived render-core instance holds the snapshot. Module instances are created **fresh per top-level call** from cached `WebAssembly.Module`s, matching the server's fresh Store.
- Generated glue wires `parent` imports to parent instances and brackets calls with `enter-call`/`exit-call`. Sync instantiation fits the synchronous API (no JSPI).
- Composite members render first, memoized per `rev` (§4.4 rule 3).
- **Watchdog:** a render over 5 s gets the worker terminated and respawned with the cached modules (structured-cloneable) and the snapshot.
- Output `{html, diagnostics, numbers, deps}`; `numbers` feed the blog editor's margin UI (spec §4.2).

### 7.4 Frame

- `<iframe sandbox="allow-scripts">` loads a bootstrap page from `/p/{cap}/frame.html` with its own CSP. Its origin is opaque, so its scripts can't call the API.
- The host posts the HTML; the bootstrap writes it into its document, so libraries, KaTeX and `ann-focus.js` run as on the published site. Resource URLs use the capability route; new media show as blob URLs until uploaded.
- P6 presets resize the frame width (no DPR emulation). Click-to-edit: the preview profile adds `data-field` paths, the frame posts `focus-field`, and the host checks `event.source`.

### 7.5 Parity with the server build

The module `.wasm` bytes are identical on both sides (DEC-1); render-core is one source in two builds held equal by §3.6. Differences are confined to render-core's **output profile**: URL rewriting, `data-field` attributes, and `tx-refresh.js` off in preview (the copy is already fresh). **Media (PROPOSAL):** bytes load through immutable, cached capability URLs; rendering never waits on them, but images vanish while the server is down (open question 4).

---

## 8. Interfaces to the sibling docs

- **Publish:** `engine::build(&Store, Profile::Publish) -> BuildOutput { tree, report, check_plan }`. Any E- diagnostic blocks before any push. `publish::save(tree, message) -> JobId` emits `job.progress`. The DEC-13 states map to SSE events and `/publish/{job}/discard`.
- **CI and checks:** the build writes `check-plan.json` (per page: checks, waivers with module and reason, scoped exemptions, requires-js) to a repo path outside `site/` (e.g. `.site/check-plan.json`). Scoped exemptions are also marked with `data-check-exempt`. Viewports (P6) and criteria (DEC-12) belong to the CI doc.
- **Threat model:** this design's trust boundaries are the loopback API (session), the capability route, module wasm (no WASI; the import list), module editor JS (in-realm in v1), the preview frame (opaque origin), extension pairing, and GitHub tokens (server only).

## 9. Open questions for the user

1. **Host UI framework:** Vue 3 as proposed (§1.1), or React?
2. **Composites:** two build phases, composites read their members' rendered content, and a composite can't contain a composite in v1 (§2.7). Acceptable?
3. **Spec amendment (draft 3):** add anchor markers to the token layer (TR6), Pandoc-style `[@id]` citation atoms, and `references`/`excerpts` parts. May I proceed?
4. **E5 strictness:** may the preview frame load media bytes from the local server through cached URLs (rendering itself never waits), or must media travel inside the snapshot?
5. **Default SPA:** should it render usable pages without JavaScript (progressive enhancement, as proposed), or declare that it requires JavaScript?
6. **Module packages:** a per-user install root plus a lockfile in the repo (as proposed), or vendor the packages into the repo so another machine (or E3) can build without reinstalling?

## Sources

- Inputs: REQUIREMENTS.md, ARCHITECTURE_NOTES.md (DEC-1 to DEC-13), design/annotation-syntax.md (draft 2), research/wasm-modules.md, research/module-editor-ui.md, research/localhost-security.md, research/failed-saves-and-viewports.md, research/rich-text-editors.md.
- Hayagriva README (CSL styles, bundled archive): https://docs.rs/crate/hayagriva/latest/source/README.md
- citationberg crate docs: https://docs.rs/citationberg/latest/citationberg/
- jco transpiling (`--instantiation sync|async`, imports object, `--map`): https://bytecodealliance.github.io/jco/transpiling.html
- js-component-bindgen (`transpile`, `TranspileOpts`, `InstantiationMode`): https://docs.rs/js-component-bindgen/2.20.2/js_component_bindgen/all.html
- dist (cargo-dist) installers: https://axodotdev.github.io/cargo-dist/book/installers/
- MDN, `Origin` header (omitted on same-origin GET; `null` from sandboxed documents): https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Origin

## Revision 2026-12-11: fact-check corrections

- Sources: `js-component-bindgen` docs link updated from 2.0.3 to 2.20.2 (`transpile`/`TranspileOpts` exist; `InstantiationMode` variants not seen in the docs; sync mode is documented via jco's `--instantiation sync|async`).
- §2.2 install: noted that the unsafe-deserialization claim for `Component::serialize` is unverified (confirm in spike).

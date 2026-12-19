# Module system

Status: in progress · Since: Unreleased (iteration 1, phase 07) · Designs: none yet (editor UI for modules: phase 26)

## What it does

Modules add content types to your site, such as a blog or a feed. Each module is a `.sitemod` package. The editor checks a package when you install it, stores it unchanged, and runs it with fixed limits. A module can build on one parent module, and it can use only the capabilities it declared. In this phase the module host exists as a library and is tested. There is no editor screen or command yet to install a module (see Limitations).

## How to use it

Not yet available to the site's author. The install, uninstall and module-list screens come in phase 26, and the `module` CLI commands later. The rest of this page describes what the module host does today, for the people who will build on it.

For module authors, the `module-sdk` crate gives you the `Renderer` trait, the `export_module!` macro and a native `MockHost` for fast `cargo test` feedback. `MockHost` runs no render-core, enforces no limit and checks no capability. The authoritative test is `module test` in wasmtime against the real `render-core.wasm`. That command is not built yet. See `docs/dev/crates.md`.

### Package format

A `.sitemod` is a zip file with these parts:

| Part | Meaning |
|---|---|
| `module.toml` | The manifest. |
| `renderer.wasm` | The renderer component. |
| `schema.json` | The module's field schema. |
| `editor/`, `lib/`, `checks/`, `assets/` | The only folders allowed at the top level. |

A `browser/` folder is refused: the editor generates it at install and a package never ships it.

Unpacking is strict (04 M8):

- Every path is checked. Paths that escape the package, `.git` or device names, and names that differ only in case or Unicode form (including folders) are refused.
- Symbolic links and other special files are refused.
- At most 4,096 files, 32 MiB per file and 128 MiB in total. The host counts bytes while it reads, so a package can't claim a small size and then expand.

The editor stores the package unchanged at `modules/<id>/<version>/package.sitemod` and checks its sha256 again every time it loads the module (04 M11). A mismatch gives `E-MODULE-HASH`, and the module isn't used.

Other rules:

- `core.*` ids are reserved for built-in modules. A package that claims one is refused. A built-in must have a `core.*` id (04 M11).
- Several versions of one id can be installed side by side.
- Installing the same bytes again changes nothing. Different bytes under an installed id and version give `E-MODULE-HASH`.
- Uninstall is refused with `E-MODULE-IN-USE` while entries use the module, and for built-ins. The message names up to five of the entries.

### Install-time validation

Install stops at the first step that refuses:

1. The package is read: paths, layout, caps, manifest syntax, the files the manifest names, and `[renderer] sha256`. Problems give `E-PACKAGE`.
2. The parent chain resolves (`E-MODULE-CHAIN`) and the manifest passes its checks.
3. The renderer compiles. Its actual imports must be a subset of `capabilities.imports` (`E-MODULE-IMPORTS`). `site:module/types` is always allowed. render-core's own interfaces `snapshot`, `editor` and `build` are never allowed, and neither is WASI or an import from another WIT version.
4. The module's `describe()` result must equal `schema.json`, compared as JSON (`E-MODULE-SCHEMA`). If the call pool is too busy to run `describe()`, install stops with `E-HOST-BUSY` and nothing is stored; try again.
5. The renderer must also run in the browser preview: the editor turns it into browser code, as the preview will, and discards the result. A renderer it can't turn into browser code without changing its WebAssembly gives `E-MODULE-TRANSPILE`.
6. The package is stored and registered.

### Capabilities

The import list is the permission list (SEC5, 01 §4.2). The host links only the interfaces in `capabilities.imports`. No WASI is linked, so a module has no files, network, clock or random numbers. A component that imports anything undeclared fails to install and can't be instantiated.

| Import | Grants | Limits |
|---|---|---|
| `content` | Markdown, annotations, citations | Pure; input caps. |
| `site` | Read-only summaries, headers, config | No raw sections of other entries. Drafts are invisible when publishing. |
| `assets` | Resolve media and module assets; records usage | The entry's folder and the module chain. |
| `transclusion` | Same-site fragment with fallback copy | Entry IDs only. |
| `diagnostics` | Report | Capped per call. |
| `parent` | Delegate to the parent | An error stub when there is no parent. |

### Limits

One budget applies to every top-level call (SEC5, 04 M9, M14).

| Limit | Value | Diagnostic |
|---|---|---|
| Time per call | `limits.deadline-ms`: default 2,000, at most 10,000. Applied to the module's Store and to render-core's, so render-core's own loops are interrupted too. | `E-BUDGET-DEADLINE` |
| Memory | 256 MiB per linear memory | `E-BUDGET-MEMORY` |
| Data returned to a module | 64 MiB across all its imports in one call | `E-BUDGET-RETURN` |
| Diagnostics | 100 reported and 100 returned per module call; the rest become one summary | `E-MODULE-DIAGNOSTIC` |
| One build | 300 s | `E-BUDGET-BUILD` |
| Trap or crash | Any trap in the module or in render-core | `E-MODULE-TRAP` |

A trap fails the call with a diagnostic that names the module and the entry. There is no "last good page". Every call gets a fresh instance, so one call can't leave state for the next.

When a module uses up its time, render-core is not affected: the host's own bookkeeping after the call has a short deadline of its own. If render-core itself traps, the host starts it again and restores the site data. If that restore fails, every later call fails with `E-MODULE-TRAP` until the site data is loaded again. A build never runs against an empty site.

Calls on one site run one at a time, so their limits and diagnostics never mix. Time a call spends waiting for another counts against the build's 300 s. Every module call runs on one of at most 4 worker threads whose stack fits a full chain of 8 modules, so a deep chain stops with a diagnostic instead of crashing the editor; when 64 calls already wait for a worker, a new one is refused at once with "the call pool is busy; try again" (04 M9, DEC-22). At install that refusal has its own code, `E-HOST-BUSY`, because nothing ran or trapped.

### Inheritance

A module has at most one parent. A chain holds at most 8 modules, the module included. A longer chain at install gives `E-MODULE-CHAIN`. A call that would go deeper gives `E-MODULE-DEPTH`. Missing parents, unmet version ranges and cycles also give `E-MODULE-CHAIN`.

- `parent.*` runs the parent's renderer in its own Store.
- A root module gets `E-MODULE-NO-PARENT` back as data and can fall back on its own output.
- The effective manifest follows the rules in 01 §2.4: renderer and editor section from the nearest module that has one; libraries, slots and contributions as a union, ancestors first; `module:` assets looked up in the module and then its ancestors; checks inherited; header namespaces joined; limits own or inherited. Folding of field schemas waits for a schema format.

Each diagnostic names who reported it:

- `module:<id>` for what a module reports or returns.
- `render-core` for its notices about a module's reports: a call went past 100 reports (the rest become one summary on the caller's entry), or a report was dropped because its code's prefix doesn't match its severity. A module that reports the code `E-MODULE-DIAGNOSTIC` itself is shown as `render-core` too.
- `host` for refusals by the host, including the notice that a module returned more than 100 diagnostics.

### Site lock

`_source/_site/modules.lock` records each module a site uses, with its version, sha256 and source (package or built-in). Built-in rows also record the editor version. The lock covers a module and its parents. If an installed module doesn't match a row, the host reports `E-MODULE-LOCK`. The message gives the id, version, source and full sha256 the lock asks for, so you know which package to install.

### Determinism

`render-core.wasm` must give byte-identical output for the same site data on every computer (01 §3.6). A corpus of 10 cases checks this: snapshot loads and changes, site queries, headers and config, the publish view, drafts, diagnostics, Unicode text and a generated site of 500 entries. Each case runs twice in fresh instances, and its output hash must match the one recorded in the repository. CI runs the corpus on Linux x86-64, macOS aarch64 and Windows x86-64, each with the `render-core.wasm` it built itself. `cargo xtask check-imports` also fails if the component holds a relaxed-SIMD instruction, whose results can differ between CPUs (DEC-16, S05).

### Aux files

A module can return extra files for its own output folder, such as `feed.xml`. A name must be one segment ending in `.xml`, `.json` or `.txt`. The names `index.html`, `index.json` and `fragments.json` are reserved, in any letter case. Anything else gives `E-AUX-NAME` (04 M8).

A browser can run script from an `.xml` file, so page assembly reads each one as XML and refuses it with `E-AUX-CONTENT` if it has any of these (04 M7, T4.3):

- a declaration of the XHTML, SVG or MathML namespace, used or not, such as Atom content with `type="xhtml"` or a sitemap's `xhtml:link` alternates;
- a prefix bound to an empty namespace (`xmlns:p=""`);
- a processing instruction whose name starts with `xml`, such as `xml-stylesheet`;
- a DOCTYPE;
- an encoding other than UTF-8, or more than one byte order mark;
- anything that isn't well-formed XML.

More than 32 namespace declarations in one file give `E-BUDGET`. HTML inside a feed must be escaped text, as Atom's `type="html"` content is, either with entities or in a CDATA section. `.json` and `.txt` files aren't read this way.

## Configuration

| Setting | Where | Default | Meaning |
|---|---|---|---|
| `limits.deadline-ms` | `module.toml` | `2000` | Time allowed per top-level call, at most `10000`. A module without one inherits its parent's. |
| `capabilities.imports` | `module.toml` | none | The interfaces the module may import. |
| `modules.lock` | `_source/_site/` | written when a site uses a module | The modules, versions and hashes the site needs. |

## Limitations

- No editor screen yet: install, uninstall and the module list come in phase 26.
- Dev links, `module build`, `module pack` and `module test` are not built yet.
- Field-schema folding for inheritance waits for a schema format.
- Package caps: 4,096 files, 32 MiB per file, 128 MiB in total.
- Built-in modules (`core.*`) are not shipped yet; the host can register them.
- Module HTML is not sanitized yet. The sanitizer comes in phase 09, before any output is written.
- render-core caps an entry's article at 16 MiB, the cap on `main`: past it, `render-preview` and `content.annotated` fail with `E-BUDGET`. The cap on the assembled page and on each aux file comes with page assembly (phase 12), before anything is written to `site/`.
- The host keeps at most 256 site changes (deltas), and 32 MiB of them, since the last full load of the site data, so it can restore them after a crash. One more is refused with `E-SNAPSHOT` and changes nothing; the editor must load the site data again (04 M9, DEC-22).

## Requirement IDs

M2, M5, M6, SEC5, S2 (partly), DEC-4, DEC-9, DEC-14 D8, DEC-16, DEC-20; 01 §2.1 to §2.8, §3.6, §4.2 to §4.4; 04 M8, M9, M11, M14.

## Security notes

- Modules are written by you, so the module threat model is bugs, not malice (SEC5). The limits above contain runaway loops, memory use and crashes.
- You approve a module's import list at install. It is the permission list.
- 04 M8: package paths, link and special-file refusals, size and file caps, aux names.
- 04 M9: per-call deadline, memory, return-size, diagnostic and build limits. Each Store also holds at most 32 instances, 2 memories and 8 tables, so the memory limit bounds the whole Store.
- 04 M11: packages are stored unchanged, hashed at every load, and recorded in the site lock. `core.*` is reserved.
- 04 M14: wasmtime configuration and no WASI. A test checks every disabled proposal.
- 04 M6: render-core's `module` sanitizer profile defines what a module's HTML may contain. It allows:
  - standard HTML, form controls and inline SVG;
  - the manifest's `custom-elements` and `<site-slot>`;
  - `data-*` attributes and, in iteration 1, render-core's reserved vocabulary.

  It removes scripts, styles, event handlers, embedded documents and MathML. The host doesn't apply it to module output yet; page assembly does from phase 12. Details: [the sanitizer](../dev/sanitizer.md).

## Changelog

| Date | Version | Change | PR |
|---|---|---|---|
| 2026-12-14 | Unreleased | In progress: module host with packages, install checks, capabilities, limits, inheritance, site lock, and the determinism corpus. | — |
| 2026-12-15 | Unreleased | The `module` sanitizer profile, not yet applied to module output (04 M6). | — |
| 2026-12-17 | Unreleased | Page assembly refuses `.xml` aux files a browser could run script from (`E-AUX-CONTENT`). | [#40](https://github.com/emiliacrustelia/camilla/pull/40) |
| 2026-12-18 | Unreleased | Modules run in the browser preview; install refuses a renderer that can't (`E-MODULE-TRANSPILE`). | — |

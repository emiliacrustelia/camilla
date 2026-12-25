# Crates

The Rust workspace, from 01 §1.2. Each phase that adds or changes a crate updates its row.

| Crate | Responsibility | Targets | Status |
|---|---|---|---|
| `model` | Shared data types: entry IDs and paths, `SafePath`, module ids, the entry header, diagnostics, the module manifest and its pure validation, the site lock and site config. No I/O. | native, wasm32 | phase 05 |
| `store` | The `Store` trait (E4) and `LocalFs`: path confinement (04 M8), atomic writes, sha256 ETags, preconditions, `watch`, the per-user data folder. | native | phase 05 |
| `render-core` | Parsing, the annotation spec, sanitizing, page assembly. No I/O, clock or randomness. Built so far: the envelope (spec L1), Markdown and math atoms (L3), the site index loaded from a snapshot (queries, headers, deltas), module diagnostic attribution, the publish view, (phase 08) the annotation layer, entry rendering, the entry model and the canonical writer, and (phase 09) the sanitizer. | wasm32 (shipped), native for tests | phase 06, 08 (base); 10–13 |
| `render-core-wasm` | Wraps `render-core` as the component `render-core.wasm` (WIT world `site:module/render-core`), which imports nothing. Functions later phases build return `E-UNIMPLEMENTED` naming the phase. | wasm32 component, native for tests | phase 06 |
| `module-sdk` | Guest crate for content modules: bindings for the WIT world `content-module`, the `Renderer` trait and `export_module!`, host-call wrappers, typed fields, and a native `MockHost` for `cargo test`. | wasm32, native (tests) | phase 07 |
| `tests/modules/*` | The test modules `t.echo`, `t.child`, `t.loop`, `t.alloc`, `t.badimport`, `t.rcimport`, `t.badaux` and `t.deep-1` to `t.deep-9`, one `cdylib` crate each (`t-echo` …; `t-deep` serves all nine `t.deep` manifests). Built by `cargo xtask test-modules`. | wasm32 component, native for tests | phase 07 |
| `module-host` | Packages, install, manifests, inheritance, the wasmtime linker, limits, the precompile cache. | native | phase 07 |
| `engine` | Snapshot export, the publish view, full builds, the copy plan, the check plan. | native | phase 13 |
| `api` | HTTP routes, session, change feed, preview bundle, embedded UI. | native | phase 14 |
| `github` | App manifest flow, OAuth, keyring, REST and GraphQL, git through git2. | native | phase 23 |
| `publish` | Publish view to commit, push, PR and auto-merge; discard and recovery. | native | phase 24 |
| `camilla` | The binary: `open`, `serve`, `build`, `module …`, `doctor`. | native | phase 13 |
| `xtask` | Build and check tasks: `ci`, `build-wasm`, `check-imports`, `test-modules`. | native | phase 00, 06, 07 |

`excerpts` (01 §1.2) is iteration 2 and isn't built in iteration 1.

## Layering

- `render-core` depends only on `model`, `pulldown-cmark`, `serde`, `serde_json`, and the sanitizer's parsers `html5ever` and `roxmltree`. `model` and `render-core` have no I/O and must keep building for `wasm32-unknown-unknown`; CI checks this with `cargo build -p model -p render-core --target wasm32-unknown-unknown --locked`.
- Every path that names a file the editor reads or writes is a `model::SafePath`, never an OS path. `store` turns it into an OS path only inside `LocalFs`.
- `store::Key` is a `SafePath` whose first segment is a namespace: `workspace/`, `modules/`, `cache/` or `state/` (01 §5.3).

## render-core so far

Phase 06 builds render-core's base. Hosts reach it only through the WIT functions below; the native crate exists for `cargo test`.

| WIT function | What it does now |
|---|---|
| `snapshot.load`, `snapshot.apply-delta` | Load a versioned JSON snapshot of raw sources (entries, `config.toml`, `modules.lock`, manifests, the `_source/` file list) or apply a delta to it. render-core parses every entry itself, so there is one parser. A delta that fails changes nothing, and a successful one leaves the same state as a full reload. |
| `snapshot.enter-call`, `snapshot.exit-call`, `diagnostics.report` | Bracket a module call; `exit-call` returns the diagnostics the module reported during it, marked as the module's (DEC-20 D2). A diagnostic whose `E-`/`W-` prefix disagrees with its severity, or one reported outside a call, becomes `E-MODULE-DIAGNOSTIC`. |
| `site.get`, `site.find`, `site.header`, `site.config` | Entry summaries, queries (at most 5,000 results), the header and config as JSON. Dates are RFC 3339 strings; a non-finite `part` is `"nan"`, `"inf"` or `"-inf"`. In the publish profile, drafts and entries with envelope or header-type errors are absent. |
| `build.publish-view` | The `_source/` files a save commit may carry (published entries, `_source/_site/**`, media that published entries use from their own folder (R6), the config's `default-image`) and those that stay local. Fails closed: any `E-ENV` or `E-HEADER-TYPE` returns the errors and no list (D9, 04 M12). |
| `build.assemble-page` | The whole page of an entry from its module's output and the host's table of shared files: head, slots, noscript treatment and meta CSP, the page's check-plan entry and the shared files it uses (01 §3.2; phase 12). Publish snapshots only. |
| `build.fragments` | One entry's `fragments.json` (spec §7.2, TR5), or none for an entry without anchors; one call per entry (phase 12). Publish snapshots only. |
| `assets.resolve` | `E-UNIMPLEMENTED`, naming phase 13. |

Where the spec, spike S13 and the reference checker `annref.py` disagree about input the canonical serializer never writes, render-core follows `annref.py` (decision of 2026-12-13, recorded in `planning/prompts/PROGRESS.md`). The `$` rules use Python's `isdigit`/`isspace` classes, from tables generated by `crates/render-core/scripts/gen-unicode-tables.py`.

Formula budget (DEC-17, S11): when a snapshot loads, a formula whose TeX source is longer than 8,192 bytes, or nests deeper than 64 levels, is reported as `E-MATH-BUDGET` with the formula's range. Nesting counts `{…}` groups, `\left`…`\right` and `\begin`…`\end`; escaped braces and `%` comments don't count. The publish view doesn't fail on it, because it doesn't affect whether an entry is a draft.

## render-core in phase 08

Phase 08 adds the annotation layer. Feature doc: `docs/features/annotations.md`; the entry model: `docs/dev/entry-model.md`.

| Module | What it does |
|---|---|
| `annotate` | `lex` finds the `[]{…}` tokens (L2); `analyse` maps them to gaps between atoms, applies every rule of spec §2, numbers annotations (N-ORDER, N-TIE) and builds cover sets; `segments` cuts the text into segments. It follows the reference checker `annref.py`. |
| `entry` | The entry model JSON and its conversion to and from an analysed document. |
| `entry_de` | Reads the model's inline items and blocks from JSON without buffering, so Save fits the memory budget at the source cap (04 M9, DEC-24). |
| `write` | The canonical writer: model to source. |
| `render` | Article markup, the notes list and the page head values. |
| `editor` | `editor.parse-entry`, `editor.serialize-entry` and `editor.render-preview`, and the `content.markdown`, `content.annotated` and `content.plain-text` functions. |
| `selfcheck` (feature `selfcheck`) | One check for any input: no panic, and for a valid entry, AN12, RT2 and RT3. Used by render-core's own proptest and by the fuzz target; never in `render-core.wasm`. |

- Entry budgets (04 M9): source 1 MiB (DEC-24), 1,000 annotations, 1,000 anchors, block and inline nesting 32 each, all `E-BUDGET`.
- `fuzz/` is a separate crate outside the workspace, with its own `Cargo.lock`. Its target `entry` runs `selfcheck::check`; `sanitize_module`, `sanitize_excerpt` and `sanitize_svg` (phase 09) check the sanitizer's fixed point. CI only builds it. See `fuzz/README.md`.
- The module host caps the deltas kept between snapshot loads at 256 or 32 MiB (`E-SNAPSHOT`), and runs every top-level module call on the call pool (DEC-22).

## render-core in phase 09

Phase 09 adds `sanitize`: one HTML sanitizer with the `module`, `excerpt` and `svg` profiles, and `assert_policy` for render-core's own output (04 M6, M9). Stored excerpts use `excerpt` since phase 10 (spec §7.5); page assembly (phase 12), uploaded SVG files (phases 13 and 14) and excerpt capture (phase 41) use the rest. See [the sanitizer](sanitizer.md).

## Entries and their places (DEC-35)

Feature doc: `docs/features/entries-and-drafts.md`.

| Where | What it does |
|---|---|
| `model::EntryLocation` | An entry file's place: `_source/<path>.md`, or `_source/_drafts/<id>/entry.md`. Its key is the path or `_drafts/<id>`; only the first is an address. `in_drafts_folder` compares without case. |
| `model::Header::site_fields` | The typed `aliases` and `moved_post`, with `E-HEADER-TYPE`. They aren't well-known fields, so the reference checker's list stays as it is. |
| `model::header_edit` | Sets or removes one header key in place, finds the files a header can name (`image` and the modules' own keys) and gives them new names; reads the result back. |
| `model::media_ref` | What a picture's address names. render-core and the engine's moves share it. |
| `model::excerpt_files` | The files of stored excerpts' `copy` items, and renaming them in place. |
| `render-core` `links` | `entry:` links and hand-written addresses (spec §7.9). |
| `render-core` `address` | Which entry has a claim to an address, for `editor.suggest-address`, `editor.check-address` and `editor.inbound`. |
| `engine::relocate` | Plans and runs the move of an entry with its files over a `Store`: copy, write the entry, delete the old entry with `If-Match`, delete the old files. It can move an entry to an address, to its draft folder and to the kept deleted entries, and back. After a store error it looks for the old entry before it undoes anything: the copy stays when the old entry is gone, or when the store can't say. The first publish (phase 24) uses the same code. |
| `api` `live` | The addresses that are on the site now. Empty until phase 24 fills it, so no address is added to `aliases`. |
| `api` `deleted` | `state/deleted/<id>/<time>/` with `files/` and `record.json`. The record is written when the copy is complete; a folder without one is a leftover and is removed. An entry older than 30 days isn't listed or restored. `prune`, at the service's start and when the list is read, notes in `overdue.json` on how many days it found one overdue, and removes the folder on the seventh day after the first. A look counts when a day or more has passed by the clock, and a jump counts as one day. When the clock was ahead and is right again, the note goes and the entry is listed as before (04 M8). A clock that was wrong at the delete isn't noticed. |

The API (01 §6.1). `path` is an entry's address, null for a draft in its folder; `file` is its `_source/…` file.

| Request | Answer |
|---|---|
| `GET /entries?q=` | `[{id, path, file, module, group, mark, remembered, errors, title?, draft?}]`. `group` is `draft`, `post` or `page` (the home page). `mark` is null until phase 24. |
| `POST /entries {module}` | 201 `{id, path: null, file, etag, source}`. A `path` is 400. |
| `POST /entries/adopt {path or file, module}` | 200 `{id, path, file, etag, source}` |
| `POST /entries/{id}/move {path, over?}` | 200 `{id, path, file, etag}`. 409 `address` with `{state, entry}`, `state` being `in-use`, `forwards` or `remembered`; the last two go ahead when `over` is that entry's ID. A draft made by hand at the address then goes to its own folder; it is the entry named or, when the address also forwards to a post, `gives-way: {id, path, title}`. 409 `draft` for a draft. |
| `POST /entries/{id}/unpublish {force?}` | 200 `{id, path: null, file, etag, remembered}`. 409 `dependents` with `{inbound: [{path, id, title, kind, anchor}]}` unless `force`. |
| `DELETE /entries/{id}?force=` | 200 `{id, path, deleted-at, days-left}`. 409 `dependents` as above; `If-Match` is checked when sent. |
| `GET /deleted` | `[{id, title, module, deleted-at, days-left}]`, the latest first; `deleted-at` is in milliseconds since 1970. |
| `POST /deleted/{id}/restore` | 200 as for `unpublish`. 409 `exists` when the site has an entry with the ID. |

- Move, Unpublish and Delete answer 400 `home` for the home page. Other refusals: 409 `exists` (a file or entry is in the way), 409 `changed` (try again), 409 `media` (a file is too large or has no free name), 409 `id` (the ID can't be a folder's name, such as `con`), 400 `invalid-entry` (errors in the entry stop a change to its text).
- Each takes a `change` ID, which the change feed's `snapshot.delta` carries as `origin`. The client can't work out which files moved, so it applies these events instead of skipping them as its own.
- Moves run one at a time, and no other write to an entry's folder runs during one (`Workspace::relocate`, `Workspace::stay`). Each runs to its end, also when the client goes away; a service that stops waits up to 5 seconds for it.
- Before a move the service reads the entries near the moving one again, so a picture one of them started to show a moment ago stays. While one of them or the config can't be read, every file is copied and none is moved.

## WIT and render-core.wasm

`wit/site-module.wit` is the package `site:module@0.1.0` (01 §4.1). It has two worlds:

| World | Imports | Exports | Built by |
|---|---|---|---|
| `content-module` | `content`, `site`, `assets`, `transclusion`, `diagnostics`, `parent` | `renderer` | each content module (phase 07) |
| `render-core` | nothing | `types`, `content`, `site`, `assets`, `transclusion`, `diagnostics`, `editor`, `snapshot`, `build` | `render-core-wasm` |

The `render-core` world exports `types` as well. Without that, an exported interface that uses `types` would pull it in as an import.

Build and check the component:

```bash
cargo xtask build-wasm
```

```bash
cargo xtask check-imports
```

- `build-wasm` builds `render-core-wasm` for `wasm32-unknown-unknown` with the `wasm` profile, makes the component in-process with `wit-component`, and writes `target/render-core.wasm` with its sha256.
- It remaps every absolute path rustc could embed (workspace, target folder, cargo home, Rust sysroot) to a fixed prefix, then fails if the component still contains the workspace, target or home folder path. The bytes don't depend on where the machine keeps things.
- `target/` here and below means the target folder: `CARGO_TARGET_DIR`, read from the workspace root when it is relative, else `<workspace>/target`. Cargo reads a relative value from the folder it runs in, so run cargo at the root when you set one. `crates/camilla/build.rs` (which embeds `render-core.wasm`) and the tests that read the artifacts run in their own crate folders, so they read it from the root too. The rule lives in `xtask/src/target_dir.rs`, and each of those readers includes that file, so they can't drift apart. `--target-dir` and `build.target-dir` aren't followed.
- Don't share one `CARGO_TARGET_DIR` between checkouts or worktrees. xtask's outputs have fixed names (`render-core.wasm`, `test-modules/`, `wasm-repro/`), so one checkout's `camilla` and tests would read another's, and parallel runs would delete each other's.
- The path scan skips a folder whose path is its own remap destination, such as a container's `/target` or `/camilla`: remapping changes nothing there, and every remapped path would match it.
- `build-wasm --verify-reproducible` builds twice in fresh folders under `target/wasm-repro/` and fails unless the bytes are identical. CI runs it in the `test` job.
- `check-imports` prints `imports: <n>` and fails unless it is 0. It counts the component's own imports, those of every core module inside it, and any top-level export of an uninstantiated module or component (a host could instantiate one with imports of its choosing). Imports of the small nested components wit-component makes for each export are met from inside the component, so they don't count.
- The `export!` glue wit-bindgen generates needs `unsafe`. `render-core-wasm` therefore sets `unsafe_code = "deny"` instead of the workspace `forbid`, and allows it only on the wasm32-only module holding that glue. xtask tests check the crate's copy of the lint table against the workspace's, and that the crate has exactly one `#[allow(unsafe_code)]`, on that module.

## module-sdk and the test modules

A content module is a Rust `cdylib` on `module-sdk` (01 §2.8, requirement M4):

```rust
use module_sdk::{prelude::*, parent};

struct Child;
impl Renderer for Child {
    fn describe() -> Json {
        include_str!("../schema.json").into()
    }
    fn render(inst: Instance) -> Result<Output, Vec<Diagnostic>> {
        let mut out = parent::render(&inst)?;
        let page = out.page.get_or_insert_with(Page::default);
        page.main = format!("<div class=\"child\">{}</div>", page.main);
        Ok(out)
    }
}
export_module!(Child);
```

| Item | What it does |
|---|---|
| `prelude` | The WIT types (`Instance`, `Output`, `Page`, `HeadMeta`, `Diagnostic`, `Severity`, `Query`, `Profile`, `EntrySummary`, `Asset`, `AnnotatedEntry`, `Json`, `Html`, `EntryId`), `Renderer` and `export_module!`. |
| `Renderer` | `describe() -> Json`, `validate(&Instance) -> Vec<Diagnostic>` (default: none) and `render(Instance) -> Result<Output, Vec<Diagnostic>>`, all static as in 01 §2.8. |
| `export_module!(T)` | On wasm32, wit-bindgen's export glue for `renderer`, inside a generated module that allows `unsafe_code`. On native targets it only checks that `T` implements `Renderer`. |
| `content`, `site`, `assets`, `transclusion`, `diagnostics`, `parent` | One wrapper per WIT import. On wasm32 they call the host; on native targets, the thread's `MockHost`. |
| `Instance::fields::<T>()`, `Instance::section(part)` | The header JSON as any `serde` type (one `E-FIELDS` error if it doesn't fit), and a part's source. |
| `MockHost` (native only) | Canned answers per function, by closure (`on_markdown`, `on_parent_render`, …) or map (`entry`, `header`, `asset`); `without_parent()` answers `E-MODULE-NO-PARENT` like the host does for a root module. `install()` or `with_mock(…)` scope it to the current thread; `Recorded` holds every call and every `diagnostics.report`. With no mock installed, wrappers return an `E-MOCK-HOST` error or an empty result, and never panic. |

`MockHost` gives fast feedback only: it runs no render-core, no budget and no capability check. `module test`, which runs the component in wasmtime against the real `render-core.wasm` with the manifest's budget, is the authoritative test.

`module-sdk` and every module crate copy the workspace lint table with `unsafe_code = "deny"`. module-sdk allows it in two generated places: its `bindings` module and the module `export_module!` emits. A module crate allows nothing itself. xtask tests check the lint tables and pin each allowed place.

Build the test modules:

```bash
cargo xtask test-modules --build-only
```

- It builds every `tests/modules/*` crate for `wasm32-unknown-unknown` with the `wasm` profile and the same path remapping as `build-wasm`, and wraps each core module as a component with `wit-component`.
- For each manifest it writes `target/test-modules/<module id>/` with `renderer.wasm`, `module.toml` and `schema.json`. Source manifests hold a placeholder `sha256` of 64 zeros; the task writes the component's hash into the copy.
- It prints each component's sha256, imports and exports, and fails if a component has no `renderer` export or contains a local path.
- Without `--build-only` it also builds `target/render-core.wasm` and runs `cargo test -p module-host --test modules --locked`.

`cargo xtask ci` and the CI `test` job build `render-core.wasm` and the test modules before `cargo test`, because tests that need them fail when they are missing (phase 07 decision G).

| Module | Crate | Capabilities | Imports of the component | What it tests |
|---|---|---|---|---|
| `t.echo` | `t-echo` | `site`, `diagnostics` | `types`, `site`, `diagnostics` | `site.get` and a `W-ECHO` report; `main` holds the path, the title and `data-renders`, which is 1 under fresh instances (01 §4.4 rule 5) |
| `t.child` | `t-child` | `parent` | `types`, `parent` | parent `t.echo`; wraps the parent's `main` in `<div class="child">` (requirements M5, M6) |
| `t.loop` | `t-loop` | none | `types` | never returns; `deadline-ms = 500` (04 M9) |
| `t.alloc` | `t-alloc` | none | `types` | holds 320 MiB, past the 256 MiB limit (04 M9) |
| `t.badimport` | `t-badimport` | `diagnostics` | `types`, `site` | imports outside its capabilities (01 §4.2) |
| `t.rcimport` | `t-rcimport` | `diagnostics` | `types`, `snapshot` | imports render-core's `snapshot` (04 T4.7); written with wit-bindgen directly |
| `t.badaux` | `t-badaux` | none | `types` | returns the aux file `../../.github/x.yml` (04 M8) |
| `t.deep-1` … `t.deep-9` | `t-deep` | `parent` | `types`, `parent` | a chain of nine (01 §2.4, §4.4); `t.deep-1` answers `E-MODULE-NO-PARENT` with a base page |

All imports are `site:module/<interface>@0.1.0`. `types` carries only types; the component imports it because the exported `renderer` uses them.

`ModuleHost::new` takes the editor's one `Arc<CallPool>`: `render`, `validate`, `describe` and `describe_package` take the host's gate on the caller's thread, run on a pool worker (inline when the caller is already a worker) and wait, and a full queue returns `HostError::PoolBusy` at once (04 M9, DEC-22 "Process model"). `describe_package` reports that as `E-HOST-BUSY` (origin host), any other failure as `E-MODULE-TRAP` (PR #20 proposal 19).

module-host's test-only constructors (another wasmtime `Config`, a lower memory or return cap, a link without the import check, a spoiled snapshot) exist only with its `test-support` feature. Only module-host's own tests turn it on, through a dev-dependency on itself; an xtask test fails if any other manifest names the feature.

### Determinism corpus

`crates/module-host/tests/determinism.rs` runs the cases in `tests/determinism/cases/*.json` against `target/render-core.wasm` (01 §3.6 items 4a and 4b; phase 07 decision H). The file's header documents the case and output formats.

```bash
cargo xtask build-wasm
cargo test -p module-host --test determinism --locked
```

- Each case runs twice in fresh engines and instances; the outputs must be identical.
- Each case's output sha256 must equal its entry in `tests/determinism/expected.json`. On a mismatch, the outputs go to `target/determinism/<case>.json`.
- `UPDATE_GOLDEN=1` rewrites `expected.json`. Review the diff: a changed hash means render-core's output changed.
- The CI `determinism` job runs it on ubuntu-24.04, macos-15 and windows-2025, each with its own build of `render-core.wasm`, and logs that build's sha256.

## Data folder

One site per data folder (decision D5, 2026-12-13). `store::data_dir()` picks it in this order:

1. `CAMILLA_DATA_DIR`, if set. Use a throwaway folder for every dev run, for example `./.camilla-dev/`.
2. macOS: `~/Library/Application Support/camilla`.
3. Linux and other Unix systems: `$XDG_DATA_HOME/camilla`, or `~/.local/share/camilla`.
4. Windows: `%LOCALAPPDATA%\camilla`, which doesn't roam.

Layout under the data folder:

| Path | What it holds | Who writes it |
|---|---|---|
| `workspace/` | the site's working tree, drafts included | `store` (`LocalFs`) |
| `modules/` | installed module packages | `store` |
| `cache/` | precompiled modules and other caches | `store` |
| `state/` | setup, jobs, excerpt check status, entries deleted in the last 30 days | `store` |
| `.camilla-data` | marker file that claims the folder (D5) | `store`, at first open |
| `tmp/` | temp files for atomic writes; the store's own temp files are removed when it opens | `store` only |
| `git/` | the git directory, outside every namespace (D5) | git2, from phase 23 |
| `run/` | instance lock and socket (later-phase item L7) | phase 14 |

Folders are created with mode 0700 and files with 0600 on Unix (04 T5.5).

`LocalFs::open` claims a missing or empty folder by writing the marker; a lone `.DS_Store` still counts as empty. It refuses a non-empty folder without the marker and changes nothing in it, so a mistaken `CAMILLA_DATA_DIR` such as `$HOME` is left alone.

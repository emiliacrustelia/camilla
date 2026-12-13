# Crates

The Rust workspace, from 01 §1.2. Each phase that adds or changes a crate updates its row.

| Crate | Responsibility | Targets | Status |
|---|---|---|---|
| `model` | Shared data types: entry IDs and paths, `SafePath`, module ids, the entry header, diagnostics, the module manifest and its pure validation, the site lock and site config. No I/O. | native, wasm32 | phase 05 |
| `store` | The `Store` trait (E4) and `LocalFs`: path confinement (04 M8), atomic writes, sha256 ETags, preconditions, `watch`, the per-user data folder. | native | phase 05 |
| `render-core` | Parsing, the annotation spec, sanitizing, page assembly. No I/O, clock or randomness. | wasm32 (shipped), native for tests | phase 06 |
| `render-core-wasm` | Component wrapper that builds `render-core.wasm`. | wasm32 component | phase 06 |
| `module-sdk` | Guest crate for content modules: bindings, typed fields, a native mock host. | wasm32, native | phase 07 |
| `module-host` | Packages, install, manifests, inheritance, the wasmtime linker, limits, the precompile cache. | native | phase 07 |
| `engine` | Snapshot export, the publish view, full builds, the copy plan, the check plan. | native | phase 13 |
| `api` | HTTP routes, session, change feed, preview bundle, embedded UI. | native | phase 14 |
| `github` | App manifest flow, OAuth, keyring, REST and GraphQL, git through git2. | native | phase 23 |
| `publish` | Publish view to commit, push, PR and auto-merge; discard and recovery. | native | phase 24 |
| `site-editor` | The binary: `open`, `serve`, `build`, `module …`, `doctor`. | native | phase 13 |
| `xtask` | Build and check tasks (`cargo xtask ci`). | native | phase 00 |

`excerpts` (01 §1.2) is iteration 2 and isn't built in iteration 1.

## Layering

- `render-core` depends only on `model`. `model` has no I/O and must keep building for `wasm32-unknown-unknown`; CI checks this with `cargo build -p model --target wasm32-unknown-unknown --locked`.
- Every path that names a file the editor reads or writes is a `model::SafePath`, never an OS path. `store` turns it into an OS path only inside `LocalFs`.
- `store::Key` is a `SafePath` whose first segment is a namespace: `workspace/`, `modules/`, `cache/` or `state/` (01 §5.3).

## Data folder

One site per data folder (decision D5, 2026-12-13). `store::data_dir()` picks it in this order:

1. `SITE_EDITOR_DATA_DIR`, if set. Use a throwaway folder for every dev run, for example `./.site-editor-dev/`.
2. macOS: `~/Library/Application Support/site-editor`.
3. Linux and other Unix systems: `$XDG_DATA_HOME/site-editor`, or `~/.local/share/site-editor`.
4. Windows: `%LOCALAPPDATA%\site-editor`, which doesn't roam.

Layout under the data folder:

| Path | What it holds | Who writes it |
|---|---|---|
| `workspace/` | the site's working tree, drafts included | `store` (`LocalFs`) |
| `modules/` | installed module packages | `store` |
| `cache/` | precompiled modules and other caches | `store` |
| `state/` | setup, jobs, excerpt check status | `store` |
| `.site-editor-data` | marker file that claims the folder (04 T5.6) | `store`, at first open |
| `tmp/` | temp files for atomic writes; the store's own temp files are removed when it opens | `store` only |
| `git/` | the git directory, outside every namespace (D5) | git2, from phase 23 |
| `run/` | instance lock and socket (later-phase item L7) | phase 14 |

Folders are created with mode 0700 and files with 0600 on Unix (04 T5.5).

`LocalFs::open` claims a missing or empty folder by writing the marker; a lone `.DS_Store` still counts as empty. It refuses a non-empty folder without the marker and changes nothing in it, so a mistaken `SITE_EDITOR_DATA_DIR` such as `$HOME` is left alone.

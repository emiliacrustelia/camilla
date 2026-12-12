# Phase 05 · Foundation: `model` and `store` crates

**Iteration:** 1 · **Depends on:** 01 · **Branch:** `phase/05-model-store` · **Plan mode:** recommended
**Checkpoints:** none beyond PR review

## Goal

Build the data types every other crate shares (`model`), and the storage abstraction with path confinement (`store`), so the hosted editor can later swap the file system for an object store (E4).

## Read first

- 01 §1.2 (crate table, layering), §2.1 (manifest TOML), §2.2 (site lock), §2.3 (versioning), §5.1 (entities, well-known header fields, `draft`, entry path), §5.3 (`Store` trait, namespaces, `LocalFs`).
- Spec §1.3 (envelope), §7.6 (header field types, E-HEADER-TYPE).
- DEC-14 D8, D9; DEC-15 (`.md` suffix; draft-only media stay local).
- 04 M8, T4.2, T5.3, T5.5.
- 02 §4.3 (criterion id table, needed for manifest validation).

## Preconditions and checkpoints

- 🧪 S13–S15 accepted (phase 01). Nothing here depends on their details, but crate boundaries follow 01 §1.2 as confirmed.
- Ask before adding crates. Expected: `serde`, `toml`, `ulid` (or an equivalent), `semver`, `thiserror`, `sha2`, `unicode-normalization`, `notify`, `tempfile` (dev), `proptest` (dev).

## Tasks

1. **`crates/model`** (no I/O; must build for `wasm32-unknown-unknown`):
   1. `EntryId`: lowercase ULID, validated against spec §7.6's `[a-z0-9][a-z0-9-]{0,63}` (A6a).
   2. `EntryPath`: logical path ↔ file mapping, e.g. `blog/on-margins` ↔ `_source/blog/on-margins.md` (R4, DEC-15), with the root entry `_source/index.md`. Lowercase, no leading `_`, `_`-prefixed paths reserved (01 §2.2).
   3. `Header`: well-known typed nullable fields (`id`, `module`, `format`, `date`, `updated`, `draft`, `tags`, `series`, `part`, `description`, `image`, `image_alt`, `lang`), free-form keys and module-namespaced tables (A7, spec §7.6). A wrongly typed key is E-HEADER-TYPE.
   4. `Diagnostic` (01 §3.1 row "Diagnostics"): code, severity, location (entry, part, byte range), origin (`render-core`, `module:<id>`, `host`).
   5. `Manifest` (01 §2.1, the full TOML): module, editor, renderer, limits, libraries, header, checks (add and waive with scope and reason), slots, contributions, capabilities.
   6. `ModulesLock` (01 §2.2, D8, 05 B20 built-in rows).
   7. `SiteConfig` (01 §5.1: domain, title, `lang`, `citation-style` `apa` or `chicago`, default image, `[slots]` overrides).
2. **Pure manifest validation** (the parts of 01 §2.1 "Install-time validation" that need no wasm):
   - id and semver syntax;
   - `core.*` ids flagged as built-in only (M11);
   - a reason on every waiver;
   - no waiver of `blank-screen` or `broken-resources` (P5e);
   - check ids known (02 §4.3 ids, or a probe under `checks/`);
   - header keys in the module's own namespace;
   - contribution slots known (standard: `head-links`, `header`, `after-entry`, `footer`, or provided by a targeted module) and items well formed;
   - `limits.deadline-ms` ≤ 10,000;
   - supported `host-api` and `editor-api`.
3. **`crates/store`:**
   1. The `Store` trait exactly as in 01 §5.3: `get`, `head`, `put` with `Precondition`, `delete`, `list`, `watch`.
   2. `SafePath`/`Key` (M8): NFC; relative; no `..`, drive letters, UNC paths, `:` streams or reserved names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`9`, `LPT1`–`9`, with any extension); no trailing dots or spaces; case-fold collision detection within a directory.
   3. `LocalFs`:
      - writes are atomic (temp file plus rename, then fsync);
      - ETags are sha256;
      - `If-Match` and `If-None-Match` are honoured;
      - symlinks and junctions are refused when reading (`O_NOFOLLOW`, or a metadata check on Windows);
      - directories are created 0700 (T5.5);
      - leftover temp files are cleaned at start (02 J8.1);
      - `watch` uses `notify`.
   4. Namespaces `workspace/`, `modules/`, `cache/` and `state/` (01 §5.3). The data directory comes from the platform's per-user location, with the override `SITE_EDITOR_DATA_DIR` for development and tests.
4. **Tests:**
   - a traversal corpus (POSIX and Windows-style strings: `..\\`, `C:`, `\\\\server\\share`, `CON.txt`, `a:stream`, NFD forms, case collisions);
   - a symlinked-clone fixture (unix; Windows junctions in CI from phase 30);
   - ETag preconditions;
   - atomicity (interrupted write leaves the old file);
   - header type errors matching case `e46_header_wrong_type`;
   - manifest validation table tests;
   - `proptest` round trips for header TOML.

## Security actions

- **M8** (`SafePath`, symlink refusal): implement and test.
- **T5.5** (0700 directories).
- **M11 (part):** `core.*` reservation in validation.

## Acceptance criteria

- `cargo test -p model -p store --locked` passes.
- `cargo build -p model --target wasm32-unknown-unknown --locked` passes.
- `cargo clippy --workspace --all-targets --locked -- -D warnings` is clean.
- The traversal corpus has at least 40 cases; every one is refused, with a test per class.
- `cargo xtask ci` passes.

## Documentation

- `docs/FEATURES.md`: "Entries, paths, headers and drafts" → `in progress` (no doc yet; internal only).
- CHANGELOG: "Internal: data model and storage layer with path confinement (M8)."
- Add `docs/dev/crates.md`: a short developer note listing the crates and their responsibilities (from 01 §1.2), updated by later phases.

## Subagents

`model` and `store` are independent after the `EntryPath` type is agreed. Write `EntryPath` first, then use two subagents.

## Wrap-up

PROGRESS.md `in review`. Open the PR. Run `security-reviewer` on the `store` diff (it's a security-scoped path). Stop.

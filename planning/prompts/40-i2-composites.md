# Phase 40 · Iteration 2: composite modules (multi-part blog, minibook)

**Iteration:** 2 · **Depends on:** 32 · **Branch:** `phase/40-i2-composites` · **Plan mode:** recommended
**Checkpoints:** ✅ ID strategy (start) · 🎨 Designs 23, 24 (start) · 🔒 at the end (new host capabilities)

## Goal

Ship the composite modules deferred by DEC-14 D4:

- `core.multipart`, a multi-part blog that stitches entries of a series into one page;
- `core.minibook`, which arranges entries into a book with a contents tree.

Add the host-API v0.2 additions (`member-main`, `org-write`, `organizer`), two-phase builds, and the organizing editors that change entries' `series`, `part` and tags (A6, A7).

## Read first

- Requirement M3 (composite examples); A6 (proposals a–d), A7; DEC-9; DEC-14 D4.
- 01 §10 (the whole Iteration 2 section: built-ins, build, IDs, JavaScript, WIT additions, capabilities, reentrancy, lifecycle, UI).
- 04 §5.5 (T4.10), and 01 §10 "IDs" (05 B32).
- 03 Designs **23** and **24**.
- Spec §1.4 and §7 (IDs are unique per entry; composites aren't covered by the spec, A6).

## Preconditions and checkpoints

- ✅ **ID strategy** (01 §10 "IDs", 05 B32): annotation and anchor IDs are unique per entry, so stitched entries can collide. Ask the user to choose:
  - (a) the editor mints **site-unique IDs** for new annotations and anchors, with a migration for existing entries;
  - (b) page assembly **prefixes DOM IDs per member**.

  Either way, duplicate DOM IDs stay rejected. Record the answer.
- 🎨 Run `/figma-checkpoint 23 24`.
- If the choice changes the annotation spec (e.g. (a) adds an ID-scope rule), the spec amendment needs the user's approval and a checker update **first**. Raise it as a CONFLICT, and don't edit `planning/design/`.

## Tasks

1. **WIT `site:module@0.2.0`** (01 §10): `site.member-main`; the interfaces `org-write` and `organizer`; the world `composite-module`. Add adapters so 0.1 modules keep working (01 §2.3).
2. **Capabilities** (01 §10):
   - `member-main` for composites only;
   - `org-write` may set `series`, `part`, `tags` and own-namespace keys, **only while `organize` runs**, only on entries of the modules in the manifest's `organizes`, and never sections, `id`, `module` or the path;
   - its writes form a changeset, applied as one undo step and **re-validated server-side** (`PATCH /api/v1/org`).
3. **Two-phase build** (01 §10):
   - leaf instances render first; composites second, reading members' `main` through `member-main`;
   - a composite can't contain a composite in v1 (a diagnostic);
   - the worker memoizes members per snapshot `rev`;
   - render-core marks embedded parts from JS-requiring modules with `data-requires-js` per member (requirement M7, 01 §10 "JavaScript").
4. **IDs:** implement the strategy chosen at the start.
5. **`core.multipart`** (parent `core.blog`; `requires-js` inherited): the intro via `parent.render`; members by query (`series`, ordered by `part`) or an explicit list; part navigation (Design 23).
6. **`core.minibook`** (no parent; no JS): an explicit contents tree (A6c); keys like `minibook.chapter`; a TOC and chapter pages with previous/next links (Design 23).
7. **Organizing editors** (Design 24): a parts list with drag and keyboard reorder, adding an existing entry as a part, the contents tree editor, the entry's series/part editor, and warnings for gaps and duplicate part numbers.
8. **Tests:**
   - site fixtures for both modules;
   - determinism;
   - `org-write` out of scope refused (T4.10);
   - duplicate-ID handling per the chosen strategy;
   - no-JS behaviour per member;
   - 0.1 modules still load;
   - the responsive harness on the new pages.

## Security actions

T4.10 (re-rate it in `docs/security/mitigations.md`), and the 01 §10 capability rules, each with a test.

## Acceptance criteria

- `cargo test --workspace --locked`, `pnpm -r test` and `cargo xtask conformance` pass.
- The composite fixtures build byte-for-byte and deterministically.
- `design-reviewer` on Designs 23 and 24: no major differences.
- `security-reviewer`: no High findings.

## Documentation

- `docs/features/composites.md` → available.
- `docs/features/module-authoring.md`: writing a composite (WIT 0.2, `organize`).
- `docs/FEATURES.md` row (0.2). CHANGELOG under Unreleased.

## Subagents

1. The WIT and host capabilities.
2. The two modules.
3. The organizing editors.

## Wrap-up

PROGRESS.md `blocked` (🔒). Open the PR. **Stop for 🔒 sign-off.**

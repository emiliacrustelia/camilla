# Phase 44 · Iteration 2: site-wide references library

**Iteration:** 2 · **Depends on:** 32 · **Branch:** `phase/44-i2-references-library` · **Plan mode:** recommended
**Checkpoints:** ✅ spec amendment (start) · 🎨 Design 18 update (start)

## Goal

Move from per-entry `references` parts (DEC-15, iteration 1) to a **site-wide references library** shared by all entries, keeping existing entries valid and their output unchanged.

## Read first

- B1, B4, B5, B6; DEC-15 ("references per entry for now; site-wide library in iteration 2").
- 05 B30 (proposal: `_source/_site/references.json` in CSL-JSON).
- 01 §5.2 (references: the per-entry design and the site-wide view built in phase 20).
- Spec §7.3, §7.4, §2 (E-REF-* rules).
- 03 Design 18.

## Preconditions and checkpoints

- ✅ **Spec amendment.** A site library changes the approved spec (§7.4, E-REF-MISSING resolution, W-REF-UNUSED scope). Draft the amendment as a **PROPOSAL document** in `planning/prompts/notes/44-references-library-proposal.md`, never in `planning/design/`. It covers:
  - the file location and format;
  - lookup order (the entry part, then the library, or the library only);
  - migration (dedupe per 01 §5.2's grouping: DOI, else URL, else title + year);
  - how citations name keys;
  - what happens to per-entry parts (kept as overrides, or migrated away);
  - the new checker cases needed.

  The user approves, then updates the spec and the checker (or asks Claude to, explicitly). Only then does implementation start.
- 🎨 Ask whether Design 18 needs new frames (for example the migration dialog, or library vs entry scope). Run `/figma-checkpoint 18` on the updated design.

## Tasks (after approval)

1. render-core: read the library from the snapshot; resolve keys per the approved lookup order; update validation per the amended spec. The conformance cases (the updated oracle) pass in Rust, both native and wasmtime.
2. Migration: an editor command that builds the library from every entry's `references` part, dedupes it with the author confirming groups, and rewrites the entries (one undoable operation, previewed first). Published output must be **byte-identical** before and after migration (a test on fixtures).
3. Manager UI: switch the phase 20 manager from the "view over parts" model to direct library editing, per the updated Design 18.
4. Imports go into the library (still through the M18 safe fetcher).

## Security actions

None new (M18 is unchanged).

## Acceptance criteria

- The updated oracle passes, and the Rust conformance matches it.
- A migration test on the fixtures shows identical site output and the expected library contents.
- The UI end-to-end tests pass in three engines. `design-reviewer` on the updated Design 18 finds no major differences.

## Documentation

- `docs/features/references-library.md` → available.
- `docs/features/citations.md`: the storage model.
- `docs/FEATURES.md` row. CHANGELOG.

## Subagents

1. The render-core changes.
2. The migration.
3. The UI.

## Wrap-up

PROGRESS.md `in review`. Open the PR. Stop.

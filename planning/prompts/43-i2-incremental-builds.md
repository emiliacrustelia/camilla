# Phase 43 · Iteration 2: incremental builds

**Iteration:** 2 · **Depends on:** 32 · **Branch:** `phase/43-i2-incremental-builds` · **Plan mode:** recommended
**Checkpoints:** ✅ measured need (start)

## Goal

Make Save's build incremental **only if** full rebuilds have been measured as slow (DEC-14 D5), without ever changing the output: incremental must equal full, byte for byte.

## Read first

- DEC-14 D5, D16.
- 02 §2.2 ("Later: incremental builds": dirty set, reverse edges, early cutoff, when a full build still runs, and the incremental == full assertion).
- 01 §3.6 (determinism), §10 (the composite edge, if phase 40 is done).

## Preconditions and checkpoints

- ✅ **Measured need.** Run `site-editor build` with timing on the user's real site (or a synthetic site the user agrees is representative), and report the build time against 02 §2.2's threshold of about 10 s. Ask the user whether to proceed.
  - If the build is under the threshold, record "not needed" and **close the phase without code**.
  - Separately, if CI checks take more than about 15 minutes per Save (02 §4.2), ask whether to adopt the affected-set check plan. It needs the user's sign-off (D16). If they approve, add it as an extra task.

## Tasks (only if approved)

1. **Dirty set:** entries whose blob differs from the base commit, plus media, config and the lock.
2. **Dependency edges** recorded during rendering (02 §2.2): page → own entry; page → (entry, anchor) for transclusion copies; page → query result summaries; page → asset bytes; page → the contributing instance's manifest; instance → the locked module chain; composite → member `main` (if phase 40 is done).
3. **Re-render** everything reachable through reverse edges, with an **early cutoff** when a re-rendered value doesn't change.
4. **Full build** after any version change, a `config.toml` change, or on request.
5. **Guarantee:** framework CI builds every fixture both ways and asserts incremental == full byte for byte. Add property tests that apply random edit sequences.
6. **Preview** stays as it is (it renders one page at a time).

## Security actions

None new. The output must be identical, so the existing controls apply unchanged.

## Acceptance criteria

- Incremental == full on every fixture and on 1,000 random edit sequences. The measured speed-up is reported on the user's site.
- `cargo test --workspace --locked` passes, and the determinism CI stays green.

## Documentation

- `docs/features/incremental-builds.md` (available, or "not needed", with the measurement).
- `docs/features/save-and-publish.md` (build timing).
- CHANGELOG.

## Subagents

1. The edge recording.
2. The equivalence test harness.

## Wrap-up

PROGRESS.md `in review`, or `done` with "not needed". Open the PR if there's code. Stop.

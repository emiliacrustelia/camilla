# Phase 32 · v0.1 release

**Iteration:** 1 · **Depends on:** 31 · **Branch:** `phase/32-release-v0.1` · **Plan mode:** optional
**Checkpoints:** ✅ release approval (the user tags and approves the release environment)

## Goal

Cut v0.1.0: every iteration-1 feature available and documented, a final end-to-end run, and the changelog and known limitations written. The user pushes the tag and approves the release; Claude prepares everything else.

## Read first

- `planning/prompts/PROGRESS.md` (every row from 00 to 31 must be `done`).
- `docs/FEATURES.md`, `CHANGELOG.md`, `docs/security/README.md`.
- 00-overview (decisions); REQUIREMENTS §8 (open questions and deferrals); DEC-15 (what moved to iteration 2).

## Preconditions and checkpoints

- ✅ The user approves the release at the end: the tag, and the `release` environment approval.

## Tasks

1. **Requirements check:** produce `docs/dev/requirements-coverage.md`, a table of every requirement ID in `planning/REQUIREMENTS.md` with its status: done (with feature doc and test references), deferred (with the DEC that deferred it, e.g. EX1–EX6 by DEC-15, M3 composite examples by DEC-14 D4, E2/E4 hosted editor), or not applicable. Anything **not done and not deferred** is a blocker: stop and list it.
2. **Features:** every iteration-1 row in `docs/FEATURES.md` is `available`, with version `0.1.0` and a doc link. Each feature doc's Changelog table gets a "0.1.0" line.
3. **CHANGELOG:** move `[Unreleased]` into `## [0.1.0] - YYYY-MM-DD`, review the wording for users, add a "Known limitations" note pointing to the docs, and leave an empty `[Unreleased]`. Add the comparison links at the bottom.
4. **Known limitations** `docs/limitations.md`:
   - external excerpts and the capture extension (iteration 2, DEC-15);
   - composite modules (iteration 2, D4);
   - the site-wide references library (iteration 2);
   - the hosted editor (E2, E4);
   - third-party modules (SEC1, RR6);
   - Opera and Edge (P8, later);
   - criteria 1 and 11 are approximations in Firefox and WebKit;
   - headless machines (E6);
   - author notifications (TR2).
5. **Final end-to-end** with the user, on the sandbox account (the phase 25 checklist, re-run on the release candidate built by `release.yml` from a pre-release tag): install from the artifact, then J1, J2, J3, J4, J5, J6, J7 and J8.4. Record the results (no secrets).
6. **Versions:** set the workspace version to `0.1.0`. Built-in modules keep their own semver (`core.blog@1.0.0`, …), recorded in the lock with `editor = "0.1.0"` (05 B20). `build.json` reports `editor` and `render_core` `0.1.0`.
7. **Release notes** draft `target/release-notes-0.1.0.md`, for the user to paste or adapt.

## Security actions

Re-run `security-reviewer` on the diff since phase 29's sign-off. Confirm `docs/security/mitigations.md` is current.

## Acceptance criteria

- `docs/dev/requirements-coverage.md` shows no undecided gaps.
- Every CI workflow is green on the release branch. The release candidate's artifacts pass the install smoke tests and `gh attestation verify`.
- The final end-to-end checklist is completed with the user.

## Documentation

`CHANGELOG.md` [0.1.0]; `docs/FEATURES.md` (all iteration-1 rows available, 0.1.0); `docs/limitations.md`; feature-doc changelogs; `README.md` status updated to "0.1.0 released".

## Subagents

Use `docs-writer` for the feature-doc and changelog pass, and a general subagent for the requirements-coverage table.

## Wrap-up

PROGRESS.md: phase 32 `blocked` (✅ release). Open the PR. **Stop.** Tell the user the exact steps: merge the PR, push tag `v0.1.0`, approve the `release` environment run, then check the published release. After they confirm, mark phase 32 `done` and say that iteration 2 starts only when they ask.

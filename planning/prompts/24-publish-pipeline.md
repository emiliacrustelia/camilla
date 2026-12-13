# Phase 24 · Publish pipeline: commit, PR, auto-merge, Discard

**Iteration:** 1 · **Depends on:** 23 · **Branch:** `phase/24-publish-pipeline` · **Plan mode:** recommended
**Checkpoints:** 🔒 at the end (TB6: publishing, refs, auto-merge)

## Goal

Implement the backend of Save (P2, P3):

- a job state machine with a journal;
- a full build of the publish view;
- one fresh commit on `origin/main`, force-pushed with lease to the `save/*` branch;
- PR, auto-merge with `expectedHeadOid`, polling of checks, deploy and live;
- timeouts ending in *couldn't complete*, and Run again;
- Discard with a 30-day local recovery;
- template drift and upgrade PRs.

The UI is phase 25.

## Read first

- P2, P3, R3 (as amended by D9 and DEC-15); DEC-11, DEC-13; DEC-14 D5, D9, D11–D13, D15–D18.
- 02 J5, J6, §2.1–§2.6 (local state, builds, commit composition, branch → PR → auto-merge → deploy → cleanup, idempotency and timeouts, pre-flight vs Actions), §3.2, §4.5 (reading the report), §4.9 (drift and upgrades).
- 01 §5.1 (Discarded save entity), §6.1 (`/publish*`, `/discarded*`), §6.3 (job states), §8.
- `planning/spikes/S06-*.md`, `S07-*.md`.
- 04 M10, M12, T6.3, T6.4, T6.6, T6.9, RR2.

## Preconditions and checkpoints

- 🧪 S06 and S07 applied (re-enabling auto-merge after each push; artifact download with Actions: read).
- DEC-18: git2 is built with `https` and `vendored-openssl` (the user OK'd the crate features; run `cargo deny check` when adding it). A stale `expectedHeadOid` returns GraphQL `UNPROCESSABLE` (handle like a lost lease); a stale merge `sha` returns 409; the artifact redirect is followed without the token and checked against `digest`; GH013 is matched loosely (not tested in the spike).

## Tasks

1. **`crates/publish`, jobs** (01 §6.3):
   - states `build`, `local-checks`, `stopped-locally`, `commit`, `push`, `pr`, `checks {engine, shard, done, total}`, `merged`, `deployed`, `live`, `failed {findings, run_url, screenshots}`, `couldnt-complete {reason}`, `discarded`, `superseded`;
   - the journal `state/jobs/<job>.json` is written at each stage, and jobs resume after a restart (02 J8.3);
   - one publish job per repo (a mutex plus `state/publish.lock`), with Saves coalescing as 02 §2.5 describes.
2. **Build and pre-flight** (02 J5.1, §2.6):
   - `engine::build` on the publish view (drafts and draft-only media excluded: D9, DEC-15);
   - any E- diagnostic blocks;
   - the location/camera rescan (D10);
   - the **pre-push secret scan** (`ghu_`, `ghr_`, `gho_`, `ghp_`, `github_pat_`, private-key headers);
   - the size and path rules.

   Then **pause in `local-checks`** with the build id and the list of changed pages, for the UI's local runner (phase 25). `POST /publish/{job}/local-results` resumes with `push` or `stop`. **The EX3 excerpt re-check is not built** (DEC-15 → phase 41).
3. **Commit composition** (02 §2.3, D12):
   - build the tree with git2 in memory, without touching the index or the working tree;
   - the only parent is a freshly fetched `origin/main`;
   - `_source/` comes from the publish view; `site/` and `.site/` from the build; `.github/**` and `.site/templates.json` from `origin/main` (except in upgrade PRs); anything else from `origin/main`;
   - a tree equal to `main`'s gives "nothing to publish", except for **Run again**;
   - the message is `Save: <n> entries (<paths>)` with the trailers `Site-Editor:`, `Render-Core:`, `Source-Tree:` and `Job:`; the author is the user's noreply identity.
4. **Push** (02 §2.4): `--force-with-lease` to a new `save/<yyyymmdd-hhmmss>-<rand4>`, or to the open save branch (the lease expects the last pushed tip). The push names **exactly one ref**. A rejected lease means fetch, recompose and push again. GH013 stops the job and shows the secret's location.
5. **PR and auto-merge** (M10):
   - find or create the PR (`head=<owner>:<branch>`);
   - enable auto-merge with `SQUASH` and the new `expectedHeadOid` after **every** push;
   - if the PR is already mergeable, use `PUT /pulls/{n}/merge` with a `sha` guard.
6. **Checks and deploy:**
   - conditional polling of `commits/{head}/check-runs` (10 s during checks, 30 s otherwise);
   - per-engine and per-shard progress;
   - parse the `site-checks report` (`site-checks-report/1`);
   - on failure, download the `results-*` artifacts with Actions: read (S07); fall back to the text report and the run link;
   - detect the deploy run on the merge SHA;
   - **live** means every changed page fetched with `?v=<hash>` returns the built bytes.
7. **Timeouts** → `couldnt-complete` (02 §2.5): no `site-checks` run within 10 min of the push; checks not concluded within 60 min; no deploy within 20 min of the merge; pages not live within 10 min of the deploy. **Run again** (the first two) makes a fresh commit with the same tree.
8. **After the merge** (02 §2.4): move local `main` to the squash commit and check out only `site/`, `.site/` and `.github/`. Remote `_source/` edits are merged into the workspace file by file, and conflicts go to the author.
9. **Discard and recover** (DEC-13, D13; 02 J6.4–J6.5):
   - close the PR and delete the branch;
   - revert the covered entries to their live versions, and remove entries that were new in the save;
   - store the pre-discard versions in `refs/site-editor/discarded/<job>` (local only, **never pushed**);
   - `GET /discarded` lists the last 30 days;
   - `POST /discarded/{job}/restore` writes the entries back as *changed since live*, and asks mine, theirs or merge on conflict;
   - prune after 30 days;
   - also prune `save/*` branches whose PRs closed more than 7 days ago (never one with an open PR).
10. **Template drift and upgrades** (02 §4.9):
    - check against `main` at start and before every Save, using phase 22's classifier;
    - *behind* offers an upgrade PR on `site-editor/templates-v<N>` (needs Workflows: write, and Administration: write for settings changes; request them through phase 23's re-request flow, then step down);
    - *modified* offers restore (via PR) or adopt as user-owned (with the warning);
    - *missing* restores via PR.
11. **API:** `POST /publish`, `/publish/{job}/local-results`, `/publish/{job}/run-again`, `/publish/{job}/discard`, `GET /discarded`, `POST /discarded/{job}/restore`. Job events go on the change feed.
12. **Tests (mock GitHub, from phase 23):**
    - the happy path through to `live`;
    - a failed check, then Save again, then a pass;
    - lease rejection and recomposition;
    - a concurrent push, and a same-named fork PR (**M10**: auto-merge refused for a mismatched head);
    - each timeout;
    - Discard, then Restore with a conflict;
    - Run again;
    - superseding and coalescing;
    - **M12:** a draft entry and a draft-only image are absent from the commit, `index.json` and the remote; no `refs/site-editor/*` ever reaches the remote (T6.9);
    - the secret scan blocks a fake `ghu_TESTTEST…` in an entry.

## Security actions

**M10** (verification), **M12** (a–c in the backend; d in phase 25), T6.3, T6.4 (RR2 accepted; the dialog text in phase 25), T6.6, T6.9, the 02 §2.6 pre-push checks.

## Acceptance criteria

- `cargo test -p publish --locked` passes, including the full mock-GitHub suite above.
- A dry run with the mock: `site-editor` publishes `tests/sites/blog` through to `live`, and the journal shows every state.
- A grep of the mock remote's refs shows only `refs/heads/main` and `refs/heads/save/*`.
- `security-reviewer`: no High findings open.

## Documentation

- `docs/features/save-and-publish.md`: create it (status in progress; the UI and end-to-end run come in phase 25). Cover what Save does step by step, what is committed (and what stays local), timeouts, Run again, Discard and 30-day recovery, template upgrades, and the security notes (RR2: public at once).
- `docs/FEATURES.md` row. CHANGELOG: "Added: publish pipeline with one commit per Save, auto-merge after checks, Discard with 30-day recovery, and template upgrades (P2, P3, DEC-13, DEC-14 D11–D13, D17)."

## Subagents

1. Discard and recovery.
2. Template drift and upgrades.
3. Extending the mock GitHub for checks, artifacts and deploy.

You build the job machine, commit composition and push.

## Wrap-up

PROGRESS.md `blocked` (🔒). Run `security-reviewer`. Open the PR. **Stop for 🔒 sign-off.** Next: phase 25 needs **Design 10** and a sandbox end-to-end run with the user (✅).

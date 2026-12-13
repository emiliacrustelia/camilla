# S16 · `required_signatures` with squash auto-merge

Phase: 03 · Date: 2026-12-12 · Verdict: refuted

## Question

02 §4.7, settings table: "`required_signatures` — **PROPOSAL:** on. GitHub signs squash merges; commit A predates the ruleset. **Spike:** do auto-merge commits satisfy the rule?" The phase adds: does the bootstrap commit A, pushed before the ruleset exists, cause any problem?

## Why it matters

- **Phase 23** creates the `site-main` ruleset "with `required_signatures` per S16".
- **Phase 22** writes the templates (S16 accepted).
- **Phase 24's publish loop** (02 §2.3, §2.4) pushes `save/*` commits with git2. Those commits are unsigned.
- **05-simplifications** already suggests dropping the rule as low value, and as "another way to block auto-merge".

## Setup

- **Repo:** sandbox repo `site-spike-pldu`, with settings as in S06.
- **Ruleset:** `site-main` created with `POST /repos/{o}/{r}/rulesets` (201), exactly as 02 §4.7:
  - `deletion`, `non_fast_forward`, `required_linear_history`, `required_signatures`;
  - `pull_request` (squash only, 0 approvals);
  - `required_status_checks` (strict) with `site-checks` and `integration_id` 15368.
- **Commits:**
  - Save commits pushed with git2 0.21.0 are unsigned.
  - One commit was made with GraphQL `createCommitOnBranch`, using the app user token.

## Method

1. Push commit A (unsigned, git2) to `main` before the ruleset exists, then create the ruleset.
2. PR #1 on a `save/*` branch with a git2-pushed head (unsigned). Turn on auto-merge, then wait for `site-checks`.
3. Remove `required_signatures` from the ruleset (`PUT …/rulesets/{id}`) and read the merge state again.
4. Merge PR #1 with `PUT /pulls/1/merge` (squash, `sha` guard; S06), then read the squash commit's `verification`.
5. Create `save/sig-test` at `main` (`POST …/git/refs`). Add a commit with `createCommitOnBranch` (`expectedHeadOid` = the branch head), then read its `signature`.
6. Put `required_signatures` back. Open PR #2 from `save/sig-test`, turn on auto-merge, and poll until it merges. Then read the squash commit's `verification`.

## Results

| Step | Observation |
|---|---|
| 1 | Ruleset active (`id` 29394848). Commit A is unsigned and in `main`'s history. |
| 2 | PR #1's head commit has `signature: null`. `site-checks` passed (app `github-actions`, id 15368). The PR stayed **`mergeStateStatus: BLOCKED`** (`mergeable: MERGEABLE`, `reviewDecision` empty), and auto-merge never fired. |
| 3 | Within about 20 s, **`BLOCKED` → `CLEAN`**. `required_signatures` was the only blocker. |
| 4 | Squash commit `df84741`: committer "GitHub", `verification.verified: true`, `reason: valid`; parent = commit A |
| 5 | Commit `1c9af29`: `signature.isValid: true`, `state: VALID`, **`wasSignedByGitHub: true`, signer `web-flow`**. Author = the user (redacted). |
| 6 | PR #2 (`required_signatures` on): `site-checks` completed 03:35:38Z, **auto-merged** 03:35:41Z. Squash commit `5bb4f10`: `verified: true`, `reason: valid`. The branch was deleted, and `site-deploy` passed. |
| 1, 6 | **Commit A caused no problem.** The rule checks only the commits a PR adds, not existing history. |

## Verdict

**Refuted as written.** GitHub's squash commit, auto-merged or not, is signed (`web-flow`) and would satisfy the rule. But `required_signatures` also checks **the commits on the PR's head branch**. git2 pushes unsigned commits, so every Save PR would stay `BLOCKED` and never auto-merge. That breaks P3 as 02 §2.3–§2.4 design it.

Commits created with `createCommitOnBranch` and the app user token are signed by GitHub, and pass the rule with auto-merge. That route, however, changes how Saves reach GitHub.

## Design impact

The user decides between these options before phases 22 and 23.

| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|
| 02 §4.7, 05-simplifications | **Option (a), recommended:** drop `required_signatures` from `site-main`. `main` still receives only squash commits that GitHub creates and signs. The `pull_request` rule, the empty bypass list and `non_fast_forward` already stop direct pushes. All `main` commits after commit A stay verified; the rule only stops being *enforced*. | PROPOSAL (§4.7 marked the rule as a PROPOSAL pending this spike) | 22, 23 |
| 02 §2.3–§2.4, DEC-14 (git2 for all git work) | **Option (b):** keep the rule, and create Save commits with GraphQL `createCommitOnBranch`, which GitHub signs. This contradicts DEC-14's technical choice and §2.3, which reject the Git Data API for content (a rate limit of about 80 per minute). `createCommitOnBranch` also only *appends* to a branch, guarded by `expectedHeadOid`, so it can't force-push a fresh commit on `origin/main`. D12's "one fresh commit per Save" would need delete-and-recreate of the branch, or a branch update. Its limits on large `site/` trees, which are base64 in one request, are untested. | CONFLICT (with DEC-14 and 02 §2.3), if chosen | 22, 23, 24 |
| 02 §2.3, 04 | **Option (c):** keep the rule, and sign Save commits locally. The editor would generate an SSH signing key, keep it in the keychain, and the user would add it to their GitHub account as a signing key. git2 can write signed commits. This adds a key to protect (04 threat model), a setup step, and key rotation. | PROPOSAL (larger change) | 23, 24, 29 |
| 02 §4.7 | Whichever option: commit A, pushed before the ruleset, is fine. Keep J1.5's order. | none | 23 |

## Fallback (if refuted)

The design names no fallback. Option (a) is the one 05-simplifications already lists, and it was tested: with the rule removed, PR #1 went `CLEAN` at once. Option (b)'s signing and auto-merge were tested on PR #2. Its fit with §2.4's force-push loop was not.

## Follow-ups

- **The user decides:** does `required_signatures` stay in the ruleset? (Option a, b or c.)
- **If option (b) is chosen:** a further spike on payload limits and on rebuilding the branch per Save.

## Sources

- https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/available-rules-for-rulesets#require-signed-commits
- https://docs.github.com/en/authentication/managing-commit-signature-verification/about-commit-signature-verification
- https://docs.github.com/en/graphql/reference/mutations#createcommitonbranch
- `spikes/03-github/research-notes.md` §8
- `planning/design/05-simplifications.md` ("Drop `required_signatures`")

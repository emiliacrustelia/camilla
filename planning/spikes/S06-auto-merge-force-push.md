# S06 · Auto-merge after a writer's force-push

Phase: 03 · Date: 2026-12-12 · Verdict: confirmed

## Question

02 §2.4, each Save, step 4: "Enable auto-merge with `SQUASH` and the new `expectedHeadOid` (re-enabled after every force-push). **Spike:** confirm that auto-merge survives a writer's force-push; re-enabling covers it either way." (00-overview early spike #6.) The phase adds: confirm that a mismatched `expectedHeadOid` is refused (04 M10).

## Why it matters

Phase 24 (publish pipeline) implements this loop. It relies on:
- 02 §2.3 (git2 for all git work);
- 02 §2.5 (the idempotency guards: the lease, `expectedHeadOid`, the `sha` guard on merge);
- DEC-14 D12 (a fresh commit on `origin/main` for every Save).

04 M10 asks for a refused mismatched head.

## Setup

- **Account:** sandbox account `fivebluepetals`. Repo `site-spike-pldu` (public) was bootstrapped with commit A (S09).
- **Repo settings:**
  - squash merges only;
  - `allow_auto_merge`;
  - `delete_branch_on_merge`;
  - squash title and body taken from the PR.
- **Ruleset:** `site-main` as in 02 §4.7, with required check `site-checks` (`integration_id` 15368 from `GET /apps/github-actions`). It included `required_signatures` until step 9 (see S16).
- **Stand-in check:** `site-checks.yml` waits 120 s, then uploads `results-chromium`. Concurrency is per PR, with `cancel-in-progress`.
- **Spike binary** `spikes/03-github/`:
  - git2 0.21.0 (libgit2 1.9.7 vendored, `https` feature);
  - the token goes through the credential callback, never a URL or argv;
  - the lease is enforced in the `push_negotiation` callback, which compares the remote's current tip with the expected one and aborts before any data is sent;
  - GraphQL calls go through ureq.

## Method

1. Compose a commit in memory on the fetched `main`, then push it to `save/20261213-032219-289g` with `--lease new`.
2. `POST /repos/{o}/{r}/pulls`: PR #1.
3. `enablePullRequestAutoMerge(pullRequestId, mergeMethod: SQUASH, expectedHeadOid: <head 1>)`.
4. Compose a second commit with different content, also on `main`. Its parent is `main`, not head 1, so the push is a force-push. Push it with a wrong lease (`1111…`), then with the right lease (head 1).
5. Read the PR's `autoMergeRequest`.
6. Call `enablePullRequestAutoMerge` with the stale head 1, then with the current head 2.
7. Wait for `site-checks` on head 2.
8. (S16 detour) Remove `required_signatures` from the ruleset, then merge PR #1 with `PUT /pulls/1/merge`:
   - first with the stale `sha` (head 1);
   - then with the current `sha` (head 2).
9. PR #2, with a GitHub-signed commit and `required_signatures` back on (S16): enable auto-merge, then poll until it merges.

## Results

| Step | Observation |
|---|---|
| 1 | `remote tip before = 0000…`, push ok, head 1 = `6eb3872` |
| 2 | 201, PR #1, `mergeStateStatus: UNKNOWN` |
| 3 | `autoMergeRequest.enabledAt 2026-12-13T03:22:31Z`, `mergeMethod: SQUASH`, `enabledBy: fivebluepetals`; `mergeStateStatus: BLOCKED` (check pending) |
| 4, wrong lease | `lease failed: remote refs/heads/save/… is at 6eb3872…`. The push stopped in `push_negotiation`, before sending anything. |
| 4, right lease | push ok, head 2 = `19d1c36` (not a descendant of head 1) |
| 5 | **Auto-merge survived the force-push.** `autoMergeRequest` is still set, with the same `enabledAt` (03:22:31Z) and `SQUASH`. |
| 6, stale head | `errors[0].type: UNPROCESSABLE`, message "Failed to add PR #1: expected head oid does not match the current head oid"; `data.enablePullRequestAutoMerge: null` (04 M10) |
| 6, current head | Success, and `enabledAt` unchanged (03:22:31Z): a no-op. |
| 7 | The `site-checks` run for head 1 was **cancelled** by concurrency, and the run for head 2 passed. PR #1 stayed `BLOCKED` because of `required_signatures` (S16). |
| 8 | With the rule removed, `mergeStateStatus` became `CLEAN` within about 20 s. **Auto-merge didn't merge within the next ~65 s**: a ruleset change seems not to re-trigger it (not waited out further). |
| 8, stale `sha` | `PUT /pulls/1/merge {merge_method: squash, sha: 6eb3872…}` returned **409** "Head branch was modified. Review and try the merge again." |
| 8, current `sha` | **200** `merged: true`. The squash commit `df84741` has committer "GitHub", `verification.verified: true`, and parent commit A. |
| 9 | PR #2: auto-merge was enabled while BLOCKED (03:33:35Z). `site-checks` completed at 03:35:38Z; **the PR merged at 03:35:41Z by auto-merge** (`merged_by` = the user who enabled it). The head branch was deleted (`delete_branch_on_merge`), and `site-deploy` on the merge commit passed. |

## Verdict

**Confirmed.** Auto-merge survives a force-push from a writer with push access. Re-enabling with the new head is accepted as a no-op, so the design's "re-enable after every force-push" is a harmless guard.

GitHub refuses a mismatched `expectedHeadOid` with a GraphQL `UNPROCESSABLE` error (04 M10). It refuses a stale `sha` on `PUT /pulls/{n}/merge` with 409.

When the required check concludes, auto-merge merges within seconds. git2's lease works over HTTPS against GitHub when enforced in `push_negotiation`.

## Design impact

| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|
| 02 §2.4 step 4 | Confirmed: drop the "Spike" note and keep re-enabling as an idempotent guard. | PROPOSAL | 24 |
| 02 §2.5, 04 M10 | The mock-GitHub test for a mismatched head can return GitHub's real shape: `errors[].type = "UNPROCESSABLE"`, message "…expected head oid does not match the current head oid". The editor treats it like a lost lease: fetch, recompose, push again. | PROPOSAL (internal detail) | 24 |
| 02 §2.5 auto-merge row | The fallback "PR already mergeable: `PUT /pulls/{n}/merge`, squash, `sha` guard" is confirmed, with 409 on a stale `sha`. It's also needed when a PR is `CLEAN` with auto-merge on but doesn't merge (seen after a ruleset change). Trigger it when the PR is `CLEAN` and the head's checks have concluded `success`. | PROPOSAL | 24 |
| 02 §2.3 | git2 needs its `https` feature. That pulls in `openssl-sys` and `openssl-probe` on every Unix. On macOS, libgit2 uses Secure Transport for TLS, but **the binary still links Homebrew's `libssl.3.dylib` and `libcrypto.3.dylib` dynamically** (`otool -L`). A release build must not depend on Homebrew, so use `vendored-openssl` (static) or another way to drop the dynamic link. This needs a crate-feature decision (04 M21). | PROPOSAL | 24, 31 |
| 02 §2.4 | `save/*` naming, `delete_branch_on_merge` and per-PR check concurrency all behaved as designed. | none | 22, 24 |

## Fallback (if refuted)

Not needed. The design's own guard (re-enable after each push) was confirmed too.

## Follow-ups

- **Phase 24:** the §2.5 timeouts already bound how long the editor waits. The "CLEAN but not merged" case from step 8 is rare, since it needs a settings change mid-PR. The direct-merge fallback handles it.
- **The user decides** how to ship TLS for git2 before phase 31 (installers). Options: `vendored-openssl`, or check whether a feature combination can avoid OpenSSL on macOS and Windows.

## Sources

- https://docs.github.com/en/graphql/reference/mutations#enablepullrequestautomerge
- https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/incorporating-changes-from-a-pull-request/automatically-merging-a-pull-request
- https://docs.github.com/en/rest/pulls/pulls#merge-a-pull-request
- `spikes/03-github/research-notes.md` §5
- Redacted log: `spikes/03-github/out/log.md` (git-ignored), sections `push … save/…`, `graphql …` and `api PUT …/merge`

# Phase 03 · Spikes: GitHub App, repo creation, auto-merge, artifacts, attestation, signatures

**Iteration:** 0 (spikes) · **Depends on:** 00 · **Branch:** `phase/03-spikes-github` · **Plan mode:** recommended
**Checkpoints:** ✅ sandbox account (start) · 🧪 at the end (the results may change 02 J1, J7, §2.4, §4.5–§4.7)

## Goal

Confirm the GitHub behaviours the publish design depends on, against a real sandbox account: S01, S02, S06, S07, S09 (00-overview) and S16 (`required_signatures` with auto-merge). Also check two unverified notes: the GH013 push-protection error, and "no API edits an app registration" (02 J7.4).

## Read first

- 00-overview "Early spikes" #1, #2, #6, #7, #9.
- DEC-2, DEC-3; DEC-14 D12, D14, D15.
- 02 J1 steps 2–5, J7, §2.3–§2.5, §4.5, §4.6 (attestation note), §4.7 (ruleset).
- research/localhost-security.md B.1–B.4.
- 04 T6.2, T6.3, M2, M10.

## Preconditions and checkpoints

- ✅ **Sandbox account.** Ask the user for a GitHub account (or a throwaway area of their own) for experiments: registering a test app, creating and deleting repos. The user does every browser step themselves (registering the app, installing it, approving permissions). Record the answer in PROGRESS.md.
- **Secrets never reach Claude's context.** The spike binary keeps tokens in memory or the OS keychain and prints only redacted values. Claude doesn't read keychain entries, `.env` files or token files (settings deny them). No secrets are committed. The test app's PEM and webhook secret are zeroized (DEC-3).
- Network use (`gh api`, crate installs) needs the user's OK.
- Code goes in `spikes/03-github/` (a small Rust binary using a loopback listener; redaction from the start).

## Tasks

1. **S02: manifest flow with a loopback `redirect_url`** (02 J1.2). Start a loopback listener on a random port, auto-POST the manifest (permissions as in 02 J1.2, inactive webhook), check `state` on return, and convert the code with `POST /app-manifests/{code}/conversions` within the hour. Record whether GitHub accepts `http://127.0.0.1:<port>/…` as `redirect_url`. If not, test the manual-paste fallback.
2. **OAuth web flow + PKCE to loopback** (DEC-2): `state`, `S256`, an 8-hour token, a refresh token, one-shot listener behaviour.
3. **S01: repo creation** (02 J1.4): `POST /user/repos` with the app user token and Repository creation permission on a personal account; whether an installation can start with zero repos; the app's access to the new repo. If refused, document the manual fallback (`github.com/new` link, then add the repo to the installation).
4. **S06: auto-merge after a force-push** (02 §2.4, D12):
   - push a `save/*` branch and open a PR;
   - enable auto-merge (SQUASH, `expectedHeadOid`);
   - force-push with lease from the same writer;
   - observe whether auto-merge stays enabled; re-enable with the new head;
   - confirm a mismatched `expectedHeadOid` is refused (M10).
5. **S07: Actions: read** (02 §4.5, D15): with a token holding only the kept permissions (02 J7 table), list and download a run's artifacts.
6. **S09: Pages artifact attestation** (02 §4.6): in the sandbox repo, run a minimal deploy workflow with `actions/upload-pages-artifact` and `actions/attest` (`subject-path`). Find a reliable subject (the tar path from the action's source, or its `artifact_id` output) and verify with `gh attestation verify`.
7. **S16: `required_signatures`** (02 §4.7): with the ruleset active, does a squash auto-merge commit made by GitHub satisfy it? Does the bootstrap commit A (pushed before the ruleset exists) cause any problem?
8. **Unverified notes:** GH013 (02 §2.5): observe it only if GitHub documents a safe way to trigger push protection with a test pattern; otherwise record "not tested". App registration editing (02 J7.4): confirm from GitHub's docs whether an API exists.
9. **Permission step-down rehearsal** (02 J7, D14): remove the setup-only permissions from the test app and confirm the effect is immediate and needs no approval. Re-add one and observe the installation's approval step.
10. **Clean-up:** the user deletes the test app and repos. Record that it was done.
11. Reports: `S01-…`, `S02-…`, `S06-…`, `S07-…`, `S09-…`, `S16-…` (with the `spike-report` skill); the unverified notes go in an appendix to S02.

## Security actions

Prototype M2's redaction (no token in logs, argv or URLs) in the spike binary. Exercise M10 (`expectedHeadOid`) and M13 (step-down).

## Acceptance criteria

- Six reports with verdicts, each with the API calls used (endpoints, not tokens) and the observed responses (redacted).
- A grep of the spike's logs and outputs for `ghu_`, `ghr_`, `github_pat_` and `-----BEGIN` finds nothing.
- Nothing under `crates/` changed.

## Documentation

`planning/spikes/README.md` rows. No feature docs.

## Subagents

Mostly sequential, because the user does steps in the browser. A subagent can draft the workflows for S09 and S16 while you work on S01, S02 and S06.

## Wrap-up

PROGRESS.md `blocked` (🧪). Open the PR. **Stop.** Call out:

- any fallback that becomes the main path (e.g. a manual repo-creation step in Design 9, or a manual code paste);
- any change to the J1 step order;
- whether `required_signatures` stays in the ruleset.

These need the user's confirmation before phase 23.

# Phase 23 · GitHub onboarding, setup and permission step-down

**Iteration:** 1 · **Depends on:** 22, 21, 03 · **Branch:** `phase/23-github-setup` · **Plan mode:** recommended
**Checkpoints:** 🎨 Designs 9, 27 (start) · 🔒 at the end (tokens, OAuth, repo automation)

## Goal

Implement first-run setup (02 J1) as a resumable, idempotent state machine:

- register a per-user GitHub App through the manifest flow;
- sign in with OAuth + PKCE to loopback;
- choose or create the repo and install the app;
- write the workflow templates and configure the repo (merges, Actions, security, Pages, ruleset);
- set an optional custom domain;
- **drop the setup-only permissions** (D14).

Also build the permission re-request flow (02 J7), logout, and "Connect existing site" (J8.4). Setup step 7 (the first Save) is completed in phase 25.

## Read first

- 03 Designs **9** and **27** (and Design 8's banner).
- R1, R2, R5; G2; DEC-2, DEC-3, DEC-11; DEC-14 D14, D15, D17; DEC-18 (phase 03 spike results).
- 02 J1 (all steps), J7 (permission table, detect, step-down, re-request, script path), J8.4, §2.5 (retries), §4.7 (ruleset JSON and settings), §4.8.
- 01 §6.1 (setup endpoints, `/github/permissions`, `/oauth/callback`, `/auth/logout`), §6.4.
- research/localhost-security.md B, C.
- `planning/spikes/S01-*.md`, `S02-*.md`, `S16-*.md` (and S06 for later).
- 04 M2, M13, M17, T5.1, T5.2, T6.1, T6.2, T8.5.
- `.claude/rules/security-editor-service.md`.

## Preconditions and checkpoints

- 🎨 Run `/figma-checkpoint 9 27`.
- 🧪 S01, S02 and S16 verdicts applied (accepted 2026-12-12, DEC-18): the loopback `redirect_url` works (no manual paste); new repos are created by the user on github.com (manual path); `required_signatures` is dropped.
- Ask before adding crates (`keyring` per localhost-security C.1, `oauth2` or hand-rolled PKCE, a GitHub REST/GraphQL client or `reqwest` plus typed calls, `git2`).
- For end-to-end runs against real GitHub, the user's sandbox account (from phase 03) is used **only by the user**. Claude runs the mock-GitHub tests.

## Tasks

1. **`crates/github`, credentials** (M2):
   - the keychain holds the refresh token, `client_id` and `client_secret`; the access token stays in memory (`secrecy`); rotation persists before dropping;
   - the PEM and webhook secret from the manifest conversion are zeroized at once, and their type can't be persisted (DEC-3, T5.2);
   - the OAuth web flow with `state` and PKCE `S256` to a **one-shot** loopback listener (T6.2);
   - logout: `/credentials/revoke`, delete the keychain entries, zeroize, end sessions.
2. **Client:** REST and GraphQL with the retry policy of 02 §2.5 (backoff with jitter at most 5 times on network errors and 5xx; `retry-after`; 401 → refresh once; 403 with `X-Accepted-GitHub-Permissions` → re-request flow; 422 shown, not retried). Conditional requests. All git work via **git2** with a credential callback (no token in URLs or argv).
3. **Permissions model** (02 J7): each release declares a versioned permission set (kept vs setup-only vs per task). Compare it with the installation's `permissions`. `GET /api/v1/github/permissions` serves the result, and a `permissions` change-feed event announces changes.
4. **Setup state machine** `state/setup.json` (01 §6.1, 02 J1). Each step reads GitHub's current state and applies only what is missing:
   1. register the app (manifest auto-POST, `state`, conversion within 1 h; permissions without Repository creation, DEC-18);
   2. sign in (check `state` and `iss`; store each new refresh token before use; read token-endpoint errors from the body, DEC-18), then `GET /user`;
   3. choose an existing repo (empty, an earlier editor site, or confirmed non-conflicting), or create one on github.com through a prefilled `github.com/new` link (public by default; the private-repo warnings of 02 J1.4), then continue as existing (DEC-18, S01);
   4. install the app on that repo only (polling, without `setup_url`);
   5. **automation**, in the order of 02 J1.5:
      - commit A (templates v1 from phase 22, `actions.lock`, harness, `.gitattributes`, README, `_source/_site/config.toml`) pushed to `main` **before** any ruleset;
      - repo settings (squash only, `allow_auto_merge`, `delete_branch_on_merge`, squash title and body from the PR);
      - Actions settings (GitHub-owned actions only, `sha_pinning_required`, **Require lockfile**, read-only default token, Actions can't approve PRs, fork-PR approval for all external contributors);
      - security (secret scanning, push protection, Dependabot alerts on, **no** `dependabot.yml`);
      - Pages `build_type: workflow`; verify that GitHub limited the `github-pages` environment to `main` (S09);
      - the ruleset `site-main` exactly as 02 §4.7, with `integration_id` looked up via `GET /apps/github-actions`, and without `required_signatures` (S16, DEC-18);
   6. **first Save**: a step that calls the seed (phase 21) and then the publish job. It stays `pending` until phase 25 wires it;
   7. **custom domain** (optional, M17): show the `_github-pages-challenge-<login>` TXT record and **require verification before** `PUT /pages {cname}`; warn about wildcard DNS; poll `GET /pages/health` and `GET /pages` until the certificate is ready, then set `https_enforced`;
   8. **drop setup-only permissions** (D14): guide the user to set Administration, Workflows and Pages to *No access*; poll until the installation shows the reduced set (no token refresh needed, S02).
5. **Re-request flow** (02 J7.3, Design 27c–d): a dialog naming the permission, the task and how long; the two GitHub steps (add on the app settings, approve on the installation); poll; run the task; then step down again. The persistent banner (Design 8, 27b) while extra permissions are granted.
6. **`site-editor doctor --permissions`**: print and verify the steps (02 J7.4). `doctor` also checks the custom domain's DNS and verification (M17), and flags elevated permissions (M13).
7. **Connect existing site** (J8.4): re-register the app (secrets can't be recovered), clone, install the locked modules (with the install prompt showing hash and source), and offer an open `save/*` PR as "continue the unfinished save".
8. **UI:**
   - the onboarding wizard (Design 9: stepper, step cards, status rows, repo picker, permission list with setup-only badges, copyable DNS values, external-link buttons, errors with retry, resume after closing the tab, live region);
   - the permission screens (Design 27: remove, banner, request again, error-driven entry, settings overview).
9. **Tests:**
   - a **mock GitHub server** (local, deterministic) covering every endpoint used, with crash-and-resume at each setup step (idempotency) and 401/403/422/5xx paths;
   - the **canary token test** (M2 full): a fake token through the whole flow, then grep logs, `state/`, `.git/config`, the change feed, argv (`/proc/self/cmdline` in tests) and panic output;
   - a PKCE and `state` mismatch is refused, and the listener is one-shot;
   - after the step-down the reduced permission set allows the publish dry run; the end-to-end version is in phase 25;
   - a manual sandbox run is **optional** here (the user runs it), and mandatory in phase 25.

## Security actions

- **M2** (full), **M13** (step-down, re-request, banner, `doctor` flag), **M17** (domain verification first).
- T6.1, T6.2, T5.1, T5.2, T8.5.
- 02 §4.8 repo settings applied at setup.

## Acceptance criteria

- `cargo test -p github -p api --locked` passes, including the mock-GitHub setup suite, the resume tests and the canary test.
- `pnpm -r test` passes, and the wizard and permission end-to-end tests pass against mock GitHub in three engines.
- `design-reviewer` on Designs 9 and 27: no major differences.
- `security-reviewer`: no High findings open.

## Documentation

- `docs/features/github-setup.md`: create it (status in progress, since the first Save comes in phase 25). Cover each step in plain words, why each permission is needed, removing setup permissions, re-granting them, the custom domain, logout, and connecting from a new machine (with drafts staying on the old one).
- `docs/features/site-settings.md`: the custom domain.
- `docs/FEATURES.md` rows. CHANGELOG (Added, Security): "GitHub onboarding with a per-user GitHub App, OAuth with PKCE, repository automation, and removal of setup-only permissions after setup (R1, R2, R5, DEC-2, DEC-3, DEC-14 D14)."

## Subagents

1. The mock GitHub server (it can start first, from the endpoint list in 02).
2. The credentials and OAuth module.
3. The UI wizard (Design 9) and the permission screens (Design 27).

You build the setup state machine and repo automation.

## Wrap-up

PROGRESS.md `blocked` (🔒). Run `security-reviewer`. Open the PR. **Stop for 🔒 sign-off.**

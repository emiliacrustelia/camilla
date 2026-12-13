# S01 · Repo creation with a GitHub App user token

Phase: 03 · Date: 2026-12-12 · Verdict: confirmed with changes

## Question

02 J1.4, *New*: "Install the app, then `POST /user/repos` with the app user token; GitHub states that an app gets access to repos it creates only for the **Repository creation** permission (`repository_creation:write`). **Spike, test early (unconfirmed):** can an app user token create a repo on a personal account, and can an installation start with zero repos? Manual fallback: the user creates the repo on github.com (a prefilled `github.com/new` link) and adds it to the installation, then continue as *Existing*." (00-overview early spike #1.)

## Why it matters

- Phase 23 (GitHub setup) implements J1.4. 03 Design 9 shows the setup steps in J1's order.
- The J7 permission table lists Repository creation as a setup-only permission. If the editor never creates repos, the permission can go.
- 04 M13 (least privilege, step-down) depends on how much access the app holds during setup.

## Setup

- Sandbox personal account `fivebluepetals`; approval recorded in PROGRESS.md on 2026-12-12. The user did every browser step.
- Test app registered from a manifest (S02) with Repository creation: write, plus the other 02 J1.2 permissions.
- Spike binary `spikes/03-github/` (Rust 1.100.1, ureq 3.6.0). Calls use the app user token from the keychain; logs are redacted (04 M2).
- macOS 26.7.3.

## Method

1. Before installing the app, call `POST /user/repos` with the app user token.
2. The user installs the app. The installation came out as "All repositories". The user then tries to switch it to "Only select repositories" with no repo selected.
3. With "All repositories": `POST /user/repos` for `site-spike-pldu` (public, no auto-init).
4. The user narrows the installation to `site-spike-pldu` only.
5. `POST /user/repos` for a second throwaway repo, `site-spike-pldu-2` (approved by the user).
6. `GET /user/installations` and `GET /user/installations/{id}/repositories`, to see whether the new repo joined the selection.
7. Use the first repo for the rest of the phase: a git2 push of commit A with workflow files, settings, Pages and a ruleset (S06, S09, S16).

## Results

| Step | Call or action | Result |
|---|---|---|
| 1 | `POST /user/repos`, no installation | **403** "Resource not accessible by integration"; `x-accepted-github-permissions: administration=write; repository_creation=write` |
| 2 | Installation settings page, "Only select repositories" with none selected | **Save button disabled** (user's observation). The first install had been completed with "All repositories". |
| 3 | `POST /user/repos` `{name: site-spike-pldu}`, installation = all | **201**; `visibility: public`, `default_branch: main`, `size: 0`; `permissions.admin: true`, `push: true` |
| 5 | `POST /user/repos` `{name: site-spike-pldu-2}`, installation = selected (one repo) | **201** |
| 6 | `GET /user/installations` | `repository_selection: "selected"` |
| 6 | `GET /user/installations/192249640/repositories` | `total_count: 2`: both `site-spike-pldu` and `site-spike-pldu-2`. **The created repo joined the selection automatically.** |
| 6 | `GET /repos/fivebluepetals/site-spike-pldu-2` | 200; `admin: true`, `push: true` |
| 7 | git2 push of commit A (including `.github/workflows/*`) to `main` | ok (S06 covers the push itself) |

Clean-up: the user deleted both repos and the app. `GET /repos/…` returned 404 for both afterwards (see S02, appendix C).

## Verdict

An app user token with Repository creation: write **can** create a repo on a personal account. Once created, the repo is added to a "selected" installation automatically, with full access.

An installation **can't** be saved with zero repos, though. So J1.4 *New*'s order, "install the app, then create the repo", works only in two cases:
- the installation starts with **All repositories**, which briefly gives the app Administration: write on every repo the user owns;
- or it starts with at least one existing repo selected.

Neither fits 04 M13's least-privilege aim. The design's manual fallback avoids this, and also removes the need for the Repository creation permission.

## Design impact

| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|
| 02 J1.4 *New* | **Option (a), recommended:** make the manual path the main path. The editor opens a prefilled `github.com/new` link. The user creates the repo, then installs the app on that repo only (`github.com/apps/<slug>/installations/new`). Setup continues as *Existing*. | PROPOSAL (needs the user's confirmation: a fallback becomes the main path) | 23, 03 Design 9 |
| 02 J1.2, J7 table | With option (a), drop Repository creation: write from the manifest and from the J7 table. That leaves three setup-only permissions (Administration, Workflows, Pages). | PROPOSAL | 23 |
| 02 J1.4 *New* | **Option (b):** keep the API path. The user installs with "All repositories", the editor creates the repo, then the user narrows the installation to that repo. This adds a browser step, and leaves a window in which the app can administer every repo the user owns. | PROPOSAL (not recommended) | 23, 03 Design 9 |
| 02 J1.4 *Existing* | Confirmed: `GET /user/installations/{id}/repositories` lists the selected repos, so polling it works. | none | 23 |

## Fallback (if refuted)

The manual fallback named in J1.4 wasn't run end to end, but its parts were:
- narrowing the installation to one chosen repo worked (step 4);
- every later call on that repo worked with the selected-repo installation (S06, S09, S16).

## Follow-ups

- **The user decides** between option (a) and option (b) before phase 23. Option (a) also changes 03 Design 9's *New repo* step.
- **Not tested:** whether the *first* install page (as opposed to the installation settings page) also refuses an empty selection. The result doesn't change the conclusion, because an installation with no repos can't be saved either way.

## Sources

- https://docs.github.com/en/rest/repos/repos#create-a-repository-for-the-authenticated-user
- https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/choosing-permissions-for-a-github-app
- `spikes/03-github/research-notes.md` §1–§3
- Redacted log: `spikes/03-github/out/log.md` (git-ignored), sections `api POST /user/repos` and `api GET /user/installations…`

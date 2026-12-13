# GitHub docs research notes (phase 03 spikes)

Serves S01, S02, S06, S07, S09, S16 (DEC-2, DEC-3, D14, D15). Read-only research, done 2026-12-12 against docs.github.com (free, pro and team plan, REST API version 2022-11-28 unless noted), the github.blog changelog, the `github/docs` and `github/rest-api-description` source repos, and `actions/*` action sources. Raw page text came from the docs article API (`https://docs.github.com/api/article/body?pathname=/en/...`).

"Unconfirmed" means the docs don't say, and a spike has to test it.

Note: the REST docs now offer API version `2026-03-10` as well as `2022-11-28`; the docs' own curl examples send `X-GitHub-Api-Version: 2026-03-10`.

## 1. GitHub App manifest

Source: https://docs.github.com/en/apps/sharing-github-apps/registering-a-github-app-from-a-manifest

Flow: send a `POST` to `https://github.com/settings/apps/new` (personal account) or `https://github.com/organizations/ORGANIZATION/settings/apps/new`, with the manifest as a JSON string in a form field named `manifest`. An optional `state` query parameter (an unguessable random string, for CSRF protection) is echoed back on `redirect_url` with `code`. All three steps must finish within one hour.

Full list of manifest parameters (that is the whole documented set):

| Parameter | Type | Notes |
|---|---|---|
| `name` | string | Registrant can edit it; if omitted they choose one |
| `url` | string | **Required.** Homepage |
| `hook_attributes` | object | Keys `url` (marked **Required**) and `active` (boolean, defaults to true) |
| `redirect_url` | string | Full URL GitHub redirects to after registration starts |
| `callback_urls` | array of strings | Up to 10 |
| `setup_url` | string | |
| `description` | string | |
| `public` | boolean | |
| `default_events` | array | |
| `default_permissions` | object | permission key to `read` / `write` |
| `request_oauth_on_install` | boolean | "Request user authorization (OAuth) during installation" |
| `setup_on_update` | boolean | |

`default_permissions` keys. The manifest doc points to "Permissions required for GitHub Apps" for the parameterized names. Keys below come from the OpenAPI `app-permissions` schema (https://github.com/github/rest-api-description, `components.schemas.app-permissions`) and, for the two new ones, from the docs source data that generates that page (`github/docs`, `src/github-apps/data/fpt-2026-03-10/server-to-server-permissions.json`, last updated 2026-12-11):

| Permission (UI name) | Key | Source |
|---|---|---|
| Metadata | `metadata` | OpenAPI schema |
| Contents | `contents` | OpenAPI schema |
| Pull requests | `pull_requests` | OpenAPI schema |
| Checks | `checks` | OpenAPI schema |
| Commit statuses | `statuses` | OpenAPI schema |
| Actions | `actions` | OpenAPI schema |
| Administration (repository) | `administration` | OpenAPI schema |
| Workflows | `workflows` | OpenAPI schema |
| Pages | `pages` | OpenAPI schema |
| Repository creation | `repository_creation` | docs data + changelog; **not yet in the OpenAPI `app-permissions` schema** |
| GitHub App installation repository access | `installation_repositories` | docs data + changelog; not yet in the OpenAPI schema |

The Repository creation permission was announced on 2026-10-13: https://github.blog/changelog/2026-10-13-github-app-improvements-for-least-privilege-and-management/ (the changelog writes it as `repository_creation:write`). Its docs section is https://docs.github.com/en/rest/authentication/permissions-required-for-github-apps#repository-permissions-for-repository-creation. That `repository_creation` is accepted as a manifest `default_permissions` key is very likely but **unconfirmed** (no manifest example uses it, and the OpenAPI schema lags). The spike should register a test app with it and read back `GET /app` → `permissions`.

Answers to the sub-questions:

- **`hook_attributes.url` when `active: false`:** **unconfirmed.** The manifest table marks `url` as required, without a condition. The UI registration flow only asks for a webhook URL when **Active** is selected (https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/registering-a-github-app, steps 15–16), but the manifest doc does not say the same. Spike: try `"hook_attributes": {"active": false}` with no `url`, and also omitting `hook_attributes` entirely.
- **"Expire user authorization tokens":** no manifest parameter exists for it. Expiry is on by default for new apps (https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/refreshing-user-access-tokens), and from 2027-01-05 newly registered GitHub Apps and OAuth apps on GitHub.com support only expiring user access tokens (same page). Whether a manifest-created app gets expiry on is **unconfirmed** but implied by "enabled by default".
- **"Request user authorization (OAuth) during installation":** yes, `request_oauth_on_install: true`. The UI doc says that with this setting you can't enter a setup URL; users go to the callback URL instead (registering-a-github-app, step 13 note).
- **`redirect_url` constraints:** only "full URL" is documented. Whether `http://127.0.0.1:<port>/...` is accepted is **unconfirmed** (no loopback rule for `redirect_url` in the docs).
- **`callback_urls` constraints:** up to 10. From 2027-02-01 URLs with a `#fragment` are rejected (https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/about-the-user-authorization-callback-url). No manifest field for per-URL wildcard matching is documented; see question 3 for loopback.

## 2. `POST /app-manifests/{code}/conversions`

Source: https://docs.github.com/en/rest/apps/apps#create-a-github-app-from-a-manifest

- **Auth:** none documented. The OpenAPI operation has no `security` entry, `enabledForGitHubApps` is false, and the docs' curl example sends no `Authorization` header. The temporary `code` is the credential. The endpoint is rate limited (manifest page).
- **Lifetime:** "You must complete this step of the GitHub App Manifest flow within one hour." (manifest page, step 3; the note at the top says all three steps must fit in one hour).
- **Responses:** `201`, `404`, `422` (validation failed, or the endpoint was spammed).
- **201 response fields:** the GitHub App object (`id`, `slug`, `node_id`, `client_id`, `owner`, `name`, `description`, `external_url`, `html_url`, `created_at`, `updated_at`, `permissions`, `events`, `installations_count`) plus `client_id`, `client_secret`, `webhook_secret` (string or null), `pem` (all required except `webhook_secret`).

## 3. User authorization web flow (GitHub App user access tokens)

Source: https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-user-access-token-for-a-github-app

Authorize URL `https://github.com/login/oauth/authorize`, query parameters:

| Parameter | Status | Notes |
|---|---|---|
| `client_id` | Required | Client ID, not app ID |
| `redirect_uri` | Strongly recommended | Must match one of the registered callback URLs; no extra parameters |
| `state` | Strongly recommended | |
| `scope` | Optional | Only `offline_access` is supported; forces an expiring token plus refresh token |
| `code_challenge` | Strongly recommended | PKCE; 43-character SHA-256 value |
| `code_challenge_method` | Strongly recommended | Must be `S256`; `plain` is not supported |
| `login`, `allow_signup`, `prompt` | Optional | `prompt=select_account` forces the account picker |

Token exchange: `POST https://github.com/login/oauth/access_token` with `client_id` (required), `client_secret` (required), `code` (required), `redirect_uri`, `code_verifier` (required if `code_challenge` was sent), `repository_id` (optional, narrows the token to one repository).

Response: `access_token` (`ghu_` prefix), `expires_in` (always `28800`, 8 h), `refresh_token` (`ghr_` prefix), `refresh_token_expires_in` (always `15897600`, 6 months), `scope` (always empty string), `token_type` (`bearer`). The expiry fields and refresh token are omitted when the token doesn't expire.

Refresh (https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/refreshing-user-access-tokens): `POST https://github.com/login/oauth/access_token` with `client_id`, `client_secret` (required unless the token came from the device flow), `grant_type=refresh_token`, `refresh_token`. Same response fields. **Refreshing invalidates both old tokens:** "that refresh token and the old user access token will no longer work."

Loopback redirect rules:

- The GitHub App docs only say `redirect_uri` must match a callback URL, and the callback-URL page says that with wildcard matching disabled the redirect URL must match the callback URL exactly; with wildcard matching enabled, host and **port** must match exactly (https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/about-the-user-authorization-callback-url). Wildcard matching is a per-callback-URL setting since August 2026; apps with a single callback URL registered before 2026-08-03 have it on.
- The **only** documented loopback exception is on the OAuth apps page (https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps#loopback-redirect-urls): for callback `http://127.0.0.1/path`, `http://127.0.0.1:1234/path` is accepted, because the `redirect_uri` port need not match the callback URL port. It recommends `127.0.0.1` or `::1` over `localhost` (RFC 8252 §7.3), but does not say whether `localhost` gets the same port exception.
- Whether the loopback any-port rule applies to **GitHub Apps**, and whether it still holds with wildcard matching off, is **unconfirmed**. Spike: register `http://127.0.0.1/callback` and authorize with `redirect_uri=http://127.0.0.1:<random>/callback`; also try `localhost`.

## 4. Creating a repository with a user access token, and installation repository access

- **`POST /user/repos` permission:** "Administration" (repository) write **or** "Repository creation" write; the table marks it "Additional permissions ✓" (one of a set). Works with user access tokens (UAT) and installation tokens. Sources: https://docs.github.com/en/rest/authentication/permissions-required-for-github-apps#repository-permissions-for-repository-creation and the docs data (`user-to-server: true`). The new permission is recommended over Administration: https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/choosing-permissions-for-a-github-app.
- **Automatic access to the new repo:** yes. "Your app is automatically given access to repositories it creates." (choosing-permissions page). The installation docs repeat it for "Only select repositories" installs (https://docs.github.com/en/apps/using-github-apps/installing-your-own-github-app). The changelog says the app **or user** that created it is given access. Whether this holds for a repo created with a **user** access token (as opposed to an installation token) is implied but **unconfirmed**. Spike it.
- **Zero selected repositories on a personal-account installation:** **unconfirmed.** Not documented. The only related rule is for organizations: `DELETE /user/installations/{id}/repositories/{repo}` returns `422` if the call would remove the last repository the app can access in the organization (https://docs.github.com/en/rest/apps/installations#remove-a-repository-from-an-app-installation).
- **`GET /user/installations`:** UAT only (not for installation tokens; `enabledForGitHubApps: false` means not with installation tokens); no specific permission listed. Lists installations of your app that the user can access. https://docs.github.com/en/rest/apps/installations#list-app-installations-accessible-to-the-user-access-token
- **`GET /user/installations/{installation_id}/repositories`:** UAT only, "Metadata" read. https://docs.github.com/en/rest/apps/installations#list-repositories-accessible-to-the-user-access-token
- **`PUT /user/installations/{installation_id}/repositories/{repository_id}`:** works with a GitHub App user access token, a fine-grained PAT, and a classic PAT (`repo` scope). App permission: "GitHub App installation repository access" (`installation_repositories`) write. The user needs admin access to the repository. Responses `204`, `304`, `403`, `404`. Sources: https://docs.github.com/en/rest/apps/installations#add-a-repository-to-an-app-installation, https://docs.github.com/en/rest/authentication/permissions-required-for-github-apps#repository-permissions-for-github-app-installation-repository-access, https://docs.github.com/en/rest/authentication/endpoints-available-for-github-app-user-access-tokens. App and fine-grained PAT support was added on 2026-10-13 (changelog above); before that it was classic-PAT `repo` scope only. The changelog frames it as "in the organization"; behaviour for a personal-account installation is **unconfirmed**.

## 5. GraphQL `enablePullRequestAutoMerge`

Source: GraphQL schema (`github/docs` `src/graphql/data/fpt/schema.docs.graphql`), rendered at https://docs.github.com/en/graphql/reference/input-objects#enablepullrequestautomergeinput

`EnablePullRequestAutoMergeInput` fields: `pullRequestId: ID!` (required), `mergeMethod: PullRequestMergeMethod = MERGE` (defaults to `MERGE`, so pass `SQUASH` explicitly), `expectedHeadOid: GitObjectID` (the expected head commit of the pull request), `commitHeadline: String`, `commitBody: String`, `authorEmail: String`, `includeStack: Boolean = false`, `clientMutationId: String`. Commit message and merge method inputs are ignored under a merge queue.

Automatic disable rules (https://docs.github.com/en/pull-requests/how-tos/merge-and-close-pull-requests/automatically-merging-a-pull-request):

- Auto-merge is disabled when someone without write permission pushes to the head branch or switches the base branch. So pushes by someone **with** write access do not disable it; no rule disables it for every push.
- Auto-merge can only be enabled on a pull request that can't be merged immediately (required checks or reviews still pending). This matches the "clean status" refusal in CLAUDE.md.
- Repository setting "Allow auto-merge" must be on: https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/configuring-pull-request-merges/managing-auto-merge-for-pull-requests-in-your-repository

What happens when `expectedHeadOid` doesn't match (error vs. silent) is **unconfirmed**.

## 6. Actions artifacts REST endpoints

Sources: https://docs.github.com/en/rest/actions/artifacts and https://docs.github.com/en/rest/authentication/permissions-required-for-github-apps#repository-permissions-for-actions

| Endpoint | App / fine-grained permission | Tokens |
|---|---|---|
| `GET /repos/{owner}/{repo}/actions/runs/{run_id}/artifacts` | Actions: read | UAT, installation token, fine-grained PAT |
| `GET /repos/{owner}/{repo}/actions/artifacts/{artifact_id}/{archive_format}` | Actions: read | UAT, installation token, fine-grained PAT |

Listing: anyone with read access to the repository can use it (public repos need no permission). Classic PATs need `repo` for private repos.

Download: returns `302` with a `Location` header; "This URL expires after 1 minute." `archive_format` must be `zip`. `410 Gone` when the artifact has expired. The redirect target is a different host (blob storage), so the client must not forward the GitHub `Authorization` header to it (that last point is general HTTP practice, not stated in the docs).

## 7. Pages artifact, attestations, and pinned action SHAs

### `actions/upload-pages-artifact` v5.0.0

Source: https://github.com/actions/upload-pages-artifact/blob/fc324d3547104276b827a68afc52ff2a11cc49c9/action.yml

- Tarball path: **`$RUNNER_TEMP/artifact.tar`** (`${{ runner.temp }}/artifact.tar`; `$RUNNER_TEMP\artifact.tar` on Windows). Built with `tar --dereference --hard-dereference --directory "$INPUT_PATH" -cvf ... --exclude=.git --exclude=.github`, plus `--exclude=.[^/]*` unless `include-hidden-files: true`. macOS uses `gtar`.
- Inputs: `name` (default `github-pages`), `path` (required, default `_site/`), `retention-days` (default `1`), `include-hidden-files` (default `false`).
- Outputs: **`artifact_id` only** (from the inner `actions/upload-artifact` step's `artifact-id`). No digest output, though the inner `upload-artifact` produces `artifact-digest`.
- It uploads through `actions/upload-artifact@bbbca2ddaa5d8feaa63e36b76fdaad77386f024f` (v7.0.0) with the default `archive: true`, so the stored artifact (and the REST download) is a zip containing `artifact.tar`.
- Hidden files (dotfiles) are **excluded by default**. Note this for `site/` if it ever needs `.nojekyll` or `.well-known/`.

### `actions/attest` v4.2.2

Source: https://github.com/actions/attest/blob/1e69f48acb82d1966a394da916b4c1698aa569d6/action.yml

- Subject inputs (at most one of the first three): `subject-path` (path, glob or list; up to 1024 subjects), `subject-digest` (`sha256:<hex>`), `subject-checksums` (checksums file). `subject-name` is required with `subject-digest`. If none is given, subjects come from `$GITHUB_ARTIFACTS_LIST`.
- Other inputs: `subject-version`, `sbom-path`, `predicate-type`, `predicate`, `predicate-path`, `push-to-registry` (default false), `create-storage-record` (default true, needs `push-to-registry`), `show-summary` (default true), `github-token` (default `github.token`).
- Mode: with no SBOM or predicate inputs it generates SLSA build provenance.
- Outputs: `bundle-path`, `attestation-id`, `attestation-url`, `storage-record-ids`. Each bundle path is also appended to `${RUNNER_TEMP}/created_attestation_paths.txt`.
- Permissions: the docs (https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations) list `id-token: write`, `contents: read`, `attestations: write`. The v4 README adds `artifact-metadata: write`, which is needed only for the storage record (registry pushes).
- Public repos use the public-good Sigstore instance; private repos need GitHub Enterprise Cloud (README).

### `gh attestation verify`

Docs: `gh attestation verify PATH/TO/YOUR/BUILD/ARTIFACT-BINARY -R ORGANIZATION_NAME/REPOSITORY_NAME` (same docs page). Local `gh` 2.106.1 also offers `--owner`, `--signer-workflow`, `--signer-repo`, `--source-ref`, `--source-digest`, `--predicate-type` (default `https://slsa.dev/provenance/v1`), `--deny-self-hosted-runners`, `--bundle` (offline), and `--format json`. Manual: https://cli.github.com/manual/gh_attestation_verify

### Latest release tags and commit SHAs

Resolved on 2026-12-12 with `gh api repos/<owner>/<repo>/git/ref/tags/<tag>`. All five tags are lightweight (they point at the commit directly), and the moving major tag points at the same commit as the latest release:

| Action | Latest release | Commit SHA |
|---|---|---|
| `actions/checkout` | v7.0.1 (2026-07-20) | `3d3c42e5aac5ba805825da76410c181273ba90b1` |
| `actions/upload-pages-artifact` | v5.0.0 (2026-04-10) | `fc324d3547104276b827a68afc52ff2a11cc49c9` |
| `actions/attest` | v4.2.2 (2026-08-04) | `1e69f48acb82d1966a394da916b4c1698aa569d6` |
| `actions/deploy-pages` | v5.0.1 (2026-09-01) | `368f82528645a54fb793d4d04e342629a3f51346` |
| `actions/upload-artifact` | v7.0.2 (2026-10-07) | `cf430e030ddbb5b0abf93d22962f4752f3646cd9` |

Note: `upload-pages-artifact` v5.0.0 pins `upload-artifact` v7.0.0 (`bbbca2dd…`) internally, not v7.0.2.

## 8. Rulesets `required_signatures`

Sources: https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/available-rules-for-rulesets#require-signed-commits and https://docs.github.com/en/authentication/managing-commit-signature-verification/about-commit-signature-verification

- **Squash merges are signed by GitHub.** Commits GitHub makes in the web interface are GPG-signed with the `web-flow` key (https://github.com/web-flow.gpg) and show as verified. The rulesets page says "GitHub would sign the final squash commit".
- **But unsigned commits on the head branch block the squash merge.** GitHub checks the commits introduced by its test merge, including the head branch's commits, so unsigned commits on the PR branch can block a squash merge. The fix is to sign the head-branch commits, or have someone with bypass permission merge. **This matters for `save/*` branches: their commits must be verified, not just the final squash.**
- **Rebase and merge** commits are not signed by GitHub.
- **Auto-merge:** not addressed directly. It uses the same squash merge, so the web-flow signature should apply. **Unconfirmed**; spike by checking `commit.verification` on an auto-merged squash commit.
- **Scope: new commits only, no retroactive history check.** When a branch is created, rulesets check only commits not reachable from other branches; on update, all commits in the pushed range are checked. Nothing checks existing history.
- **Commits made through the API:** bot signatures are verified only when the request is authenticated as the GitHub App or bot with no custom author, committer or signature data (about-commit-signature-verification, "Signature verification for bots"). Whether commits created through the Git Data or Contents API with a **user** access token are web-flow signed is **unconfirmed** by these pages.

## 9. Push protection

- **GH013 format:** only fragments are documented. The migration troubleshooting page shows `GH013: Repository rule violations found for refs/heads/main` (https://docs.github.com/en/migrations/troubleshooting/troubleshooting-your-migration-with-github-enterprise-importer). The push-protection how-to shows the per-secret block: `remote:   —— GitHub Personal Access Token ——…`, then `remote:    locations:` / `remote:      - commit: <sha>` / `remote:        path: README.md:4` (https://docs.github.com/en/code-security/how-tos/secure-your-secrets/work-with-leak-prevention/push-protection-on-the-command-line). The command line shows up to five secrets, plus a URL to bypass or request bypass (https://docs.github.com/en/code-security/concepts/secret-security/command-line-push-protection). The full exact text (for example a "Push cannot contain secrets" heading) is **not in the docs**; it appears only in third-party write-ups. Treat it as **unconfirmed**, and parse defensively (match `GH013` and `Repository rule violations` / `remote:` lines, not an exact layout).
- **Already-alerted secrets are not blocked again:** if an alert already exists for a secret in the repository, GitHub does not block it (command-line push protection page). This affects repeatable tests.
- **Safe test trigger:** **none documented.** No test token or test pattern for push protection is published in the docs (searched docs.github.com and the `github/docs` source). Options left for the spike, all **unconfirmed**: a custom secret-scanning pattern with push protection on a throwaway repo (custom patterns may need GitHub Secret Protection), or a deliberately invalid but well-formed token of a supported type in a throwaway repo. Never use a real token.

## 10. Editing a GitHub App registration, and permission changes

- **No API edits an app's registration or permissions.** The REST "GitHub Apps" endpoints (https://docs.github.com/en/rest/apps/apps) are read, manifest conversion, installation management and token endpoints only. `PATCH /app/hook/config` (https://docs.github.com/en/rest/apps/webhooks) changes only the webhook config. The GraphQL schema has no mutation for app registrations. The only documented path is the settings page, **Permissions & events** (https://docs.github.com/en/apps/maintaining-github-apps/modifying-a-github-app-registration#changing-the-permissions-of-a-github-app).
- **Reduced permissions take effect immediately, without approval:** removing permissions or webhooks "will take effect immediately" (same page).
- **Increased permissions need approval per installation:** each account where the app is installed must approve new repository or organization permissions, and each authorizing user must approve new account permissions. Updated permissions do not apply to an installation until approved; until then the installation keeps the old permissions (https://docs.github.com/en/apps/using-github-apps/approving-updated-permissions-for-a-github-app). The `installation` webhook action `new_permissions_accepted` signals approval.
- Organization installs: Repository creation, Repository administration and all organization permissions need organization-owner approval (2026-10-13 changelog).

## Unconfirmed items to test in the spikes

1. `repository_creation` accepted as a manifest `default_permissions` key (and `installation_repositories`).
2. Manifest with `hook_attributes.active: false` and no `url`, or with no `hook_attributes` at all.
3. Manifest `redirect_url` and `callback_urls` on `http://127.0.0.1:<port>/…`.
4. Loopback any-port `redirect_uri` for GitHub Apps (documented only for OAuth apps), with wildcard matching off; `127.0.0.1` vs `localhost`.
5. Token expiry setting on a manifest-created app (expected: on by default).
6. A personal-account installation with zero selected repositories.
7. Automatic access to a repo created with a **user** access token through `POST /user/repos` under a "selected repositories" install.
8. `PUT /user/installations/{id}/repositories/{repo_id}` on a personal-account installation with a user access token.
9. `enablePullRequestAutoMerge` behaviour on an `expectedHeadOid` mismatch.
10. Auto-merged squash commits show `verification.verified: true` (web-flow), and whether API-created commits on `save/*` made with a user token are verified (they must be, or `required_signatures` blocks the squash).
11. The exact GH013 push-protection message layout, and a safe way to trigger it.

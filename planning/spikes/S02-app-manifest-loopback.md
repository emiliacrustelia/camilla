# S02 · App manifest flow with a loopback redirect, and the OAuth sign-in

Phase: 03 · Date: 2026-12-12 · Verdict: confirmed with changes

## Question

02 J1.2: "On return, the editor checks `state` and calls `POST /app-manifests/{code}/conversions`, within one hour of starting. `client_id`/`client_secret` go to the keychain; `pem` and `webhook_secret` are zeroized (DEC-3). **Spike:** does GitHub accept a loopback `redirect_url`? If not, the user pastes the code manually." (00-overview early spike #2.)

The phase also tests J1.3 / DEC-2: the web flow with `state` and PKCE `S256` to a loopback listener, the 8-hour token, the refresh token, and one-shot listener behaviour.

## Why it matters

- **Phase 23:** implements J1.2 and J1.3.
- **DEC-3:** manifest registration.
- **DEC-2:** a GitHub App with user tokens, signed in through the loopback web flow with PKCE.
- **04 T6.2 and T6.3:** the token threats, with mitigations M2 (redaction) and M13 (step-down).
- **If the loopback redirect were refused,** setup would need a manual code paste (03 Design 9).

## Setup

- **Account:** sandbox personal account `fivebluepetals`. The user did every browser step.
- **Spike binary:** `spikes/03-github/`, with:
  - Rust 1.100.1, ureq 3.6.0, sha2 0.11, getrandom 0.4;
  - keyring 4.2.0, keychain service `camilla-gh-spike`;
  - `secrecy` and `zeroize` for secrets.
- **Listener:** binds `127.0.0.1:0`, answers once, and checks the `Host` header (421 for any other host).
- **Redaction (04 M2):** token prefixes, PEM blocks, secret JSON keys, profile fields, query strings on hosts other than GitHub's, and `code` parameters.
- **Platform:** macOS 26.7.3, with the browser in the sandbox account's own session.
- **Manifest** (`spikes/03-github/manifest.json`):
  - the 02 J1.2 permission set, including `repository_creation`;
  - an inactive webhook;
  - `callback_urls: ["http://127.0.0.1/callback"]`;
  - `public: false`.

## Method

1. **Register.** `gh-spike register` starts the listener on a random port and prints a local URL. The user opens it; the page auto-POSTs `manifest` and `state` to `https://github.com/settings/apps/new?state=…`, with `redirect_url: http://127.0.0.1:<port>/manifest/callback`.
2. **Check and convert.** On the callback, check `state` (constant-time), close the listener, and call `POST /app-manifests/{code}/conversions` with no auth. Store `client_secret` in the keychain. Wipe `pem` and `webhook_secret` without storing them.
3. **Sign in.** `gh-spike login` sends the browser to `https://github.com/login/oauth/authorize` with:
   - `redirect_uri=http://127.0.0.1:<new port>/callback` (a port that differs from the registered callback);
   - a random `state`;
   - `code_challenge` (S256).

   On the callback, check `state` and `iss`, then exchange the code with `code_verifier`.
4. **Check the token.** `GET /user`, then read the token response's fields.
5. **Rotate.** Late in the phase, `gh-spike refresh --probe-old-refresh`:
   - refresh;
   - try the old access token;
   - try the old refresh token again;
   - confirm the new access token still works.

## Results

| Step | Observation |
|---|---|
| 1 | GitHub accepted `http://127.0.0.1:54298/manifest/callback` as `redirect_url` and redirected to it with `code` and `state` only. |
| 1 | **The app creation page didn't list the requested permissions** (user's observation). The OAuth authorize page in step 3 didn't either. |
| 2 | `state` matched. After the callback, the listener's port was closed (`port_is_closed = true`). |
| 2 | `POST /app-manifests/{code}/conversions` returned **201** with no authentication. The body has `id`, `slug`, `client_id`, `client_secret`, `pem`, `webhook_secret`, `owner` and `permissions`. |
| 2 | `pem: received, wiped, not stored`; `webhook_secret: received, wiped, not stored`. |
| 2 | The granted `permissions` match the manifest. `repository_creation: write` is accepted as a manifest key. |
| 3 | GitHub accepted `redirect_uri` on port 54437, although the registered callback has no port. The callback carried `code`, `state` and **`iss=https://github.com/login/oauth`** (RFC 9207). `state` and `iss` matched. |
| 3 | The token exchange with `code_verifier` returned 200 with these fields: `access_token`, `expires_in: 28800`, `refresh_token`, `refresh_token_expires_in: 15724800` (182 days), `scope: ""`, `token_type: bearer`. |
| 4 | `GET /user` returned 200, with `github-authentication-token-expiration` 8 hours ahead. |
| 5 | **Refresh:** 200 with a new pair. **Old access token:** `GET /user` returns **401**. **Old refresh token, reused:** **HTTP 200** with `{"error": "bad_refresh_token"}`, not an HTTP error status. **New access token after that reuse:** still valid (200). |
| all | **Acceptance grep:** `ghu_`, `ghr_`, `github_pat_` and `-----BEGIN` find nothing in `out/` or the diff. |

## Verdict

The manifest flow works with a loopback `redirect_url`, so no manual code paste is needed. The conversion needs no auth, and the secrets the editor doesn't keep can be wiped at once. The OAuth web flow with PKCE works with a loopback redirect on any port. The token lifetimes match DEC-2.

Four changes are needed:

1. **Check `iss`:** GitHub sends it on the OAuth callback.
2. **Read the refresh `error` field:** the token endpoint reports errors with HTTP 200, so the editor has to check the body.
3. **Treat refresh tokens as single-use:** store the new one before using the new access token.
4. **Show the permissions in the editor:** GitHub's pages don't show them, so J1.2's in-editor permission list is the only place the user sees them before approving.

## Design impact

| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|
| 02 J1.2 | Confirmed: loopback `redirect_url`. Drop the "Spike" note and the manual-paste fallback from the main path. | PROPOSAL | 23 |
| 02 J1.2, 03 Design 9 | GitHub's creation and authorize pages don't show permissions. The editor's list, with each permission's reason and setup-only marker, is the user's only view of what they approve. Keep it mandatory. | PROPOSAL | 23, 03 Design 9 |
| 02 J1.3, DEC-2 | Check `iss == https://github.com/login/oauth` on the callback, as well as `state` (RFC 9207, mix-up defence). | PROPOSAL (internal detail) | 23 |
| 02 §2.5 retries, J1.3 | A refresh failure comes back as **HTTP 200** with `error` (`bad_refresh_token`). Check the body, not the status. On `bad_refresh_token`, ask the user to sign in again. | PROPOSAL (internal detail) | 23, 24 |
| 02 J1.3 | Refresh tokens are single-use. Write the new refresh token to the keychain before the new access token is used, so a crash can't leave a dead token stored. | PROPOSAL (internal detail) | 23 |
| 02 J1.2 | `callback_urls` without a port, plus a `redirect_uri` on any loopback port, works. The spike used the same path (`/callback`) in both; a different path wasn't tested. | none | 23 |
| 02 J7.4 | Confirmed from the docs: no API edits an app's registration (appendix A). | PROPOSAL (drop "unverified") | 23 |

## Fallback (if refuted)

Not needed. The manual code paste wasn't tried.

## Follow-ups

- **Phase 23:** keep the listener's `Host` check and one-shot behaviour. The spike's unit test refuses `Host: evil.example` with 421.
- **Phase 23:** redaction (04 M2) must cover profile fields as well as tokens. The first `GET /user` log line held profile fields until the spike added them to the redaction list.

## Sources

- https://docs.github.com/en/apps/sharing-github-apps/registering-a-github-app-from-a-manifest
- https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-user-access-token-for-a-github-app
- https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/refreshing-user-access-tokens
- RFC 7636 (PKCE), RFC 8252 §7.3 (loopback redirects), RFC 9207 (`iss`)
- `spikes/03-github/research-notes.md` §1, §2, §10
- Redacted log: `spikes/03-github/out/log.md` (git-ignored), sections `S02 register`, `DEC-2 login` and `B.4 refresh`

---

## Appendix A · Unverified notes (02 §2.5 GH013, 02 J7.4)

| Note | Result |
|---|---|
| **GH013, the push-protection rejection (02 §2.5)** | **Not tested.** GitHub documents no safe way to trigger push protection: no published test token or test pattern (`research-notes.md` §9). The docs show only fragments of the message: `GH013: Repository rule violations found for refs/heads/<branch>`, then per-secret `remote:` blocks with `locations` and a bypass URL. Phase 24 should match on `GH013` and the `Repository rule violations` line, not on an exact layout. Also, secrets that already have an alert are not blocked again. |
| **No API edits an app registration (02 J7.4)** | **Confirmed from the docs.** The REST GitHub Apps endpoints only cover reads, manifest conversion, installations and tokens. `PATCH /app/hook/config` changes only the webhook. GraphQL has no mutation for app registrations. Permission changes happen only on the settings page (*Permissions & events*). |

## Appendix B · Permission step-down and re-request (02 J7, 04 M13)

Run on 2026-12-12 against the test installation. Every API call used the same user access token, with no refresh in between.

| Step | Action | Result |
|---|---|---|
| 1 | Before: `GET /user/installations` | 10 permissions, including `administration`, `pages`, `workflows` and `repository_creation: write` |
| 2 | The user sets Administration, Pages, Workflows and Repository creation to *No access* and saves. No approval step appeared. | Immediately afterwards, `GET /user/installations` shows only the six kept permissions: `actions: read`, `checks: read`, `contents: write`, `metadata: read`, `pull_requests: write`, `statuses: read`. |
| 3 | `GET /repos/{o}/{r}/actions/permissions` (needs Administration: read) | **403** "Resource not accessible by integration", with `x-accepted-github-permissions: administration=read`. The token already in use lost the permission at once. |
| 4 | git2 push of a changed `.github/workflows/site-checks.yml` to a new branch | Refused per ref: "refusing to allow a GitHub App to create or update workflow `.github/workflows/site-checks.yml` without `workflows` permission" |
| 5 | `GET /repos/{o}/{r}/pages` without Pages | 200 (`x-accepted-github-permissions: pages=read`). Probably allowed because the repo is public. Harmless. |
| 6 | The user sets Workflows back to *Read and write* on the app settings page and saves. | The installation still lacks `workflows`, and the same push is still refused. |
| 7 | The user accepts the new permission on the installation page (`github.com/settings/installations/<id>`). | Immediately afterwards, `workflows: write` is back, and the same push succeeds with the same token. |

The J7 design holds:
- **Removal** takes effect immediately and needs no approval.
- **Addition** needs the installation owner's approval, and the installation keeps the old set until then.

One refinement: both changes apply to the token already in use, so the "refresh the token" step in J7.2 and J7.3 isn't needed. It does no harm (PROPOSAL, internal detail; phase 23).

The workflow-push refusal text is stable enough for phase 24 to map it to the J7 re-request flow, alongside the 403 with `X-Accepted-GitHub-Permissions`.

## Appendix C · Clean-up (task 10)

1. **The user deleted the test app, then both repos** (2026-12-12).
2. **The old token is dead:** `GET /user` with it returns **401** "Bad credentials". Deleting the app revokes its user tokens.
3. **Both repos are gone:** `GET /repos/fivebluepetals/site-spike-pldu` and `…-2` return 404.
4. **The Pages site is gone:** it now returns 404.
5. **Keychain:** `gh-spike forget` deleted the three keychain entries (`client_secret`, `access_token`, `refresh_token`). A separate existence check with `security find-generic-password` was denied by the session's permissions, so the evidence is `forget`'s own report.
6. **Untouched:** the sandbox account's other repos.

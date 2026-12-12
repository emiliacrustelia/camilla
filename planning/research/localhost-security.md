# Localhost service security: ingress, GitHub token scope, token storage

Research note for Candidate A (local mode), 2026-12-09. Not a decision. GitHub facts were checked against docs.github.com (see Sources).

## A. Ingress analysis and lockdown

### A.1 Ingress paths

| Path | Attack | Mitigation |
|---|---|---|
| Websites: form POST, simple requests | CSRF. Top-level navigations aren't gated by Chrome's Local Network Access (LNA) | Mutating calls need the session cookie, an `X-CSRF-Token` header and an exact `Origin`. Reject `Sec-Fetch-Site: cross-site`. GET is side-effect free |
| Websites: `no-cors` fetch | Can't read the response, but side effects still happen | A custom header forces a CORS preflight. We send no CORS headers (deny by default) |
| DNS rebinding | `evil.com` re-resolves to 127.0.0.1 | Allowlist `Host`: `127.0.0.1:PORT`, `localhost:PORT`, `[::1]:PORT` |
| WebSockets | No CORS, so cross-site hijacking is possible | On the upgrade, require an exact `Origin` (browsers always send it) plus the cookie |
| Other localhost origins (other ports) | Cookies aren't port-isolated (RFC 6265). SameSite ignores the port | The Origin check includes the port. Never rely on SameSite alone |
| Browser extensions | Extensions with host access can call the API and read the DOM | Can't be blocked. Keep the GitHub token server-side only. Confirm Publish and repo creation. Suggest a dedicated profile or the desktop shell |
| Same-user processes | Reach the port, read the user's files | The secret stops blind callers. Malware is inside the boundary (C.4) |
| Other OS users | Loopback TCP is open to all. argv shows in `ps` | Secret kept out of argv (A.2). Unix socket or named pipe (A.3) |
| LAN | Exposed if bound to `0.0.0.0` | Bind 127.0.0.1/::1 only. Refuse other binds in local mode |
| OAuth loopback callback | Code injection or interception | `state` + PKCE, one-shot listener |

### A.2 Session bootstrap

1. Bind `127.0.0.1:0` (random port). That's only obscurity, since pages can scan ports.
2. The launcher makes a 256-bit one-time token (single use, 60 s). To keep it out of the browser's argv, it writes a 0600 HTML file that redirects to `http://127.0.0.1:PORT/boot#t=…` (Jupyter's pattern) and opens that file.
3. Page JS POSTs the token and gets back `Set-Cookie: sid=…; HttpOnly; SameSite=Strict; Path=/` plus a CSRF token. `history.replaceState` strips the fragment.
4. Every request:

```rust
let host_ok   = allowed_hosts.contains(header(HOST));             // anti-rebinding
let origin_ok = match header(ORIGIN) { Some(o) => o == self_origin, // incl. port
                                       None => is_safe_get && !is_ws_upgrade };
let fetch_ok  = header("sec-fetch-site") != Some("cross-site");
host_ok && origin_ok && fetch_ok && session.valid(cookie, csrf_header)
```

Only the OAuth callback skips the Origin check, and it uses `state` instead.

### A.3 Other local apps and the desktop shell

- **Local API clients:** a Unix socket at `$XDG_RUNTIME_DIR/editor/api.sock` (directory 0700, socket 0600), or on Windows a named pipe whose DACL allows only the current user. Browsers can't reach either, and file permissions separate OS users.
- **Desktop shell:** a custom protocol plus IPC (Tauri's default), with no port. Tauri's localhost plugin warns of "considerable security risks".

### A.4 Honest limits

A server can't verify that a caller "is the browser". Non-browser clients can forge any header. Header checks only stop the browser being used as a confused deputy. The secret is the only authenticator, so whatever can read it gets in.

### A.5 Browser local-network protections (December 2026)

- **Chrome:** Private Network Access preflights were put on hold and replaced by LNA. Chrome 142 prompts for public→local/loopback and local→loopback requests, in secure contexts only. Chrome 145 split the permission into `local-network` and `loopback-network`. `ws://` to localhost is gated too (Chrome 147). **Not covered:** main-frame navigations (so form-POST CSRF still works), loopback→loopback (other localhost apps), extensions, and non-browser processes.
- **Firefox 153:** on by default, with prompts.
- **Safari/WebKit:** a feature flag landed in 2025, but the implementation bug is still open. I found no shipped protection.

**Verdict:** defense in depth only. Never rely on it.

## B. Restricting the GitHub token

### B.1 OAuth App vs GitHub App

| | OAuth App | GitHub App (user access token) |
|---|---|---|
| Granularity | Scopes. `repo` = "full access to public and private repositories" | Fine-grained. The token gets only what *both* the user and the app have |
| Repo selection | None | Installation limited to selected repositories |
| Lifetime | "Long-lived by default" | 8 h access + 6-month rotating refresh token |

GitHub says "GitHub Apps are preferred". A GitHub App user authorization is an OAuth 2.0 web or device flow, so **R1 is met**.

### B.2 Minimum permissions (installed on the personal account, "Only select repositories")

| Permission | Why |
|---|---|
| Metadata: read | Mandatory |
| Contents: write | Push the source+HTML branch (R3). Merging a PR (`PUT …/merge`) needs it |
| Pull requests: write | Open the PR, enable auto-merge (P3) |
| Checks: read, Commit statuses: read | Show results (P3) |
| Workflows: write | **Only if** the editor writes `.github/workflows` |
| Repository creation: write | R2 "create". New 2026-10-13. Replaces Administration, which "also covers deletion and transfer". `POST /user/repos` accepts user tokens, and the docs say "Your app is automatically given access to repositories it creates" |
| Pages: write | Set up Pages and the custom domain (G2) |
| Administration: write | *Optional.* Only for `allow_auto_merge` (`PATCH /repos`) and a required-checks ruleset. Or guide the user through it once by hand |

**R2:** per the docs, a *user* token can create the repo. Community threads say *installation* tokens can't, so spike-test it. Fallback with no creation permission: the user creates the repo on github.com and adds it to the installation.

**Auto-merge** needs auto-merge enabled on the repo, required checks (branch protection or a ruleset), and a caller with write access. It is "disabled if someone without write permissions pushes".

### B.3 OAuth flow for an installed app

- **No secret possible:** GitHub says "you cannot secure your client secret. You do have to ship the client secret", and recommends PKCE.
- **Web flow:** PKCE is supported (`S256` only), but the token exchange still requires `client_secret`. Loopback redirect ports may differ from the registered one; use `127.0.0.1`.
- **Device flow:** no secret, for the flow or for refresh. However, GitHub warns it enables phishing and limits it to headless or CLI cases.
- **Recommendation:** web flow + loopback + PKCE + `state`, with the shipped secret treated as public. Use the device flow only for headless use.

### B.4 Lifetimes and revocation

- **Expiry:** opt in on the app. Refresh rotates: "that refresh token and the old user access token will no longer work."
- **Revocation:** by the user in Settings. `DELETE /applications/{client_id}/token` needs the client secret. `POST /credentials/revoke` is unauthenticated (60/hour) and accepts `ghu_` and `ghr_` tokens.
- **Automatic revocation:** GitHub revokes tokens pushed to public repos and tokens unused for a year.

## C. Storing the token

### C.1 Design

- **Refresh token:** in the OS store (macOS Keychain, Windows Credential Manager/DPAPI, Linux Secret Service). `keyring` v4 tells apps to link `keyring-core` plus per-platform store crates. v3.6 has the `apple-native`, `windows-native` and `sync-secret-service` features.
- **Access token:** memory only, as `secrecy::SecretString` (redacted Debug) or `zeroize::Zeroizing`.
- **Rotation:** persist the new refresh token *before* dropping the old one. If the write fails, keep it in memory and warn.

### C.2 Fallback (headless Linux)

Use kernel keyutils (lost on reboot), or a file encrypted with a passphrase-derived key (Argon2id + XChaCha20-Poly1305), mode 0600 in a 0700 directory under `$XDG_CONFIG_HOME`. A key stored beside the file is mere obfuscation; say so in the UI.

### C.3 Never leak

- **Public repo:** the site repo is public (Pages). Scan before each push for `ghu_|ghr_|gho_|ghp_|github_pat_` and enable push protection.
- **Git credentials:** no token in remote URLs (they land in `.git/config`) or argv. Use an in-process credential callback (`gix`/`git2`).
- **Logs and config:** redact `Authorization` in tracing. No tokens in config.
- **Process hardening (Linux):** `prctl(PR_SET_DUMPABLE, 0)` disables core dumps and blocks same-UID ptrace.
- **Zeroize limits:** zeroize can't erase copies left by reallocation or stack spills.

### C.4 Logout, and what malware can still do

- **Logout:** revoke via `/credentials/revoke`, delete the keyring entry, zeroize, end sessions, and suggest uninstalling the app.
- **Same-user malware can still:** read unlocked Secret Service collections (no per-app ACL), use the Windows credential APIs (DPAPI is per-user), steal the session cookie, drive the API, keylog the passphrase, or replace the binary. Keychain ACLs on a signed macOS binary help a little.
- **The real defense is blast radius:** one repo, no Administration, 8 h tokens.

## Prioritized checklist

**P0**
1. Loopback-only bind on port 0 (A.2).
2. `Host` allowlist, exact `Origin` on HTTP and WS, `Sec-Fetch-Site` check, no CORS (A.2).
3. Bootstrap token via a 0600 file, swapped for a cookie plus a CSRF header (A.2).
4. GitHub App: user tokens, selected repos, expiry on (B).
5. Refresh token in the OS store, access token in memory, no leaks (C.3).

**P1**

6. Repository creation instead of Administration (B.2).
7. Web flow + PKCE. Device flow off (B.3).
8. Pre-push secret scan plus push protection.
9. Logout = revoke + delete + zeroize.
10. Unix socket or named pipe for local API clients.

**P2**

11. Desktop shell with a custom protocol.
12. Non-dumpable process.
13. Opaque-origin sandboxed iframes for module editors, so the API rejects calls from buggy modules.

## Open questions

1. Is headless or remote Linux in scope? It needs the device flow and a passphrase file.
2. Should the editor create repos, or should the user create them on github.com (fewer permissions)?
3. One shared GitHub App, or does each user register their own (manifest flow), so the secret really is theirs?
4. Should the editor manage workflow files (Workflows: write), or ship them once at setup?

## Sources

- https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-user-access-token-for-a-github-app
- https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/refreshing-user-access-tokens
- https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/scopes-for-oauth-apps
- https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/differences-between-github-apps-and-oauth-apps
- https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps
- https://docs.github.com/en/apps/creating-github-apps/about-creating-github-apps/best-practices-for-creating-a-github-app
- https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/choosing-permissions-for-a-github-app
- https://docs.github.com/en/rest/authentication/permissions-required-for-github-apps
- https://docs.github.com/en/rest/repos/repos
- https://docs.github.com/en/rest/pulls/pulls#merge-a-pull-request
- https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/incorporating-changes-from-a-pull-request/automatically-merging-a-pull-request
- https://docs.github.com/en/rest/apps/oauth-applications
- https://docs.github.com/en/rest/credentials/revoke
- https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/token-expiration-and-revocation
- https://github.blog/changelog/2026-10-13-github-app-improvements-for-least-privilege-and-management
- https://github.com/orgs/community/discussions/171040
- https://developer.chrome.com/blog/local-network-access
- https://developer.chrome.com/docs/modern-web-guidance/guides/security/local-network-access
- https://developer.chrome.com/release-notes/142
- https://groups.google.com/a/chromium.org/g/blink-dev/c/Zl3P6NHhMBw
- https://groups.google.com/a/chromium.org/g/Blink-dev/c/O6GMKt44Ups
- https://groups.google.com/a/chromium.org/g/blink-dev/c/8AK8V4fSZFU
- https://support.mozilla.org/en-US/kb/control-personal-device-local-network-permissions-firefox
- https://bugs.webkit.org/show_bug.cgi?id=295048
- https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Sec-Fetch-Site
- https://www.rfc-editor.org/rfc/rfc6265#section-8.5
- https://docs.rs/keyring/latest/keyring/ ; https://docs.rs/keyring-core ; https://docs.rs/crate/keyring/3.6.3/source/README.md
- https://docs.rs/zeroize/latest/zeroize/
- https://docs.rs/tauri-plugin-localhost

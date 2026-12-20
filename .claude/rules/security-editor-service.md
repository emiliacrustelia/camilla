---
paths:
  - "crates/api/**"
  - "crates/github/**"
  - "crates/publish/**"
  - "crates/store/**"
  - "crates/engine/**"
  - "crates/excerpts/**"
  - "crates/camilla/**"
  - "ui/host/**"
  - "ui/preview-worker/**"
---

# Security rules: editor service, GitHub, storage

Sources: 04 §4 (M1–M4, M8, M10, M12, M13, M17, M18), DEC-31, DEC-32, 01 §6.4, research/localhost-security.md A–C. The editor holds GitHub credentials and unpublished drafts, and any web page the author visits can try to reach it. These rules are not optional. If one can't be met, raise a CONFLICT.

## Ingress lockdown (M1, T1.1, T1.2, T13.1, T14.1)

- Bind `127.0.0.1` on port 0 only. Any other bind address is a hard error in code, not just a default.
- **Every route**, including `/p/…` and `/api/v1/oauth/callback`, checks `Host` against the exact `127.0.0.1:<port>` (and `localhost:<port>` only if the boot page uses it).
- Reject `Sec-Fetch-Site: cross-site`, except on `/p/{cap}/…` (opaque-origin frames count as cross-site).
- Send no CORS headers, except `/p/{cap}/…`: `Access-Control-Allow-Origin: *`, never with credentials.
- **Session bootstrap:** a one-time boot token, valid 60 s, written to a 0600 HTML file. `POST /boot` swaps it for a `sid` cookie (`HttpOnly; SameSite=Strict; Path=/`) and a session header token.
- **Every `/api` request, GETs and long-polls included,** needs both the cookie and `X-Camilla-Token`. No GET ever returns the session token.
- **Mutations** also need an exact `Origin` (scheme, host and port) and `Content-Type: application/json`. The two upload routes, `POST /api/v1/entries/{id}/assets` and `POST /api/v1/modules/install`, take `application/octet-stream` instead: it isn't CORS-safelisted, so a cross-site page's preflight is still refused, and they still need the exact `Origin`, the cookie and the header token (DEC-31). `Origin: null`, `text/plain` and form encodings are refused.
- Send `Content-Security-Policy: frame-ancestors 'none'` on every UI response.
- **Single instance:** one per data folder: a lock file plus a local socket in the data folder's `run/`, 0700 and owned by the current user (a link, or a folder another user owns, is refused), with a peer-UID check (DEC-31). On Windows, a named pipe with an explicit DACL for the current user and `PIPE_REJECT_REMOTE_CLIENTS`. Only the owner can ask it for a fresh boot token.
- **Tests (matrix):** rebinding `Host`, wrong port, cross-site form POST, `Origin: null`, `text/plain` body, a GET without the header, a cookie replayed from another port, and a second OS user (Linux and Windows CI).

## Host UI XSS (M3, T1.3)

- UI CSP: `script-src` limited to the UI's own paths and the module paths (no `'unsafe-inline'`, no `'unsafe-eval'`; `'wasm-unsafe-eval'` only in the CSP of the worker's own script, `/ui/worker/preview.js`, never on a UI document: that CSP is `default-src 'none'`, scripts from itself and `<origin>/p/`, connections to `<origin>/p/` only, DEC-32), `object-src 'none'`, `base-uri 'none'`, `connect-src 'self'`, `frame-src` set to the preview route `<origin>/p/`. The capability itself never appears in a response that needs only the cookie, such as `GET /`: a server on another local port can receive the cookie and replay it. The editor gets its capability from the API, which also needs the header token (user decision 2026-12-18, phase 14; in local mode the capability is the preview's only access control, and a hosted mode would replace it with server-side access control). Trusted Types in report-only mode.
- `vue/no-v-html` is an error. Module diagnostics, titles and file names render as text.
- Excerpt previews render only inside the sandboxed preview frame.

## Preview containment (M4, T3.1, T3.2)

- Every `/p/{cap}/…` response sends `Content-Security-Policy: sandbox`, `X-Content-Type-Options: nosniff` and `Referrer-Policy: no-referrer`. `frame.html` and pre-flight build pages add `sandbox allow-scripts` and `default-src 'none'`, with sources limited to the capability prefix, `blob:` and `data:`: `script-src` is the prefix alone (no `'unsafe-inline'`, `blob:` or `data:`), `base-uri` the prefix, `form-action 'none'`, and `frame-ancestors` the editor's origin. The only other allowances are `style-src-attr 'unsafe-inline'` for module and KaTeX style attributes and `media-src {prefix} blob:` (DEC-32).
- The capability is 256 bits and per session. The route is GET only and serves immutable resources only: preview code, media by hash, and pre-flight build pages. It never serves sources or API data.
- Host and frame talk over a `MessageChannel` set up by a nonce handshake. Never `postMessage(…, "*")`. A second `load` event re-creates the frame. Links open in a `noopener` tab.
- Check inbound messages against a schema and `event.source`.

## Tokens and secrets (M2, T5.1, T5.2, T6.2)

- The access token lives in memory only, as `secrecy::SecretString` or `zeroize::Zeroizing`. The refresh token, client id and client secret live in the OS keychain. Secret types implement neither `Serialize` nor `Display`, and their `Debug` is redacted.
- The manifest flow's PEM and webhook secret are zeroized at once. Their type can't be persisted: no `Serialize`, and nothing writes it.
- On refresh-token rotation, persist the new token **before** dropping the old one.
- git goes through **git2 with an in-process credential callback**. A token never appears in a remote URL, `.git/config`, argv, an environment variable passed to a child process, or a file.
- OAuth and manifest callbacks: check `state` and PKCE `S256`, and use one-shot listeners that close after first use.
- Logout revokes the token (`/credentials/revoke`), deletes the keychain entries, zeroizes memory and ends sessions.
- Process: `prctl(PR_SET_DUMPABLE, 0)` on Linux, no core dumps, and a panic hook that scrubs secrets.

## Logging and redaction

- A tracing redaction layer drops or masks `Authorization`, `Cookie`, `Set-Cookie`, `X-Camilla-Token`, boot tokens, capability prefixes, OAuth `code`/`state`/`code_verifier`, client secrets and anything matching `gh[uorsp]_`, `ghr_` or `github_pat_`.
- Never log entry content, draft text or excerpt HTML. Log entry IDs and paths.
- Errors shown in the UI, toasts and the change feed carry no secrets. The **canary test** (M2) runs a full flow with a fake token, then greps logs, `state/`, `.git/config`, dumps, argv and the change feed for it.
- Keep an audit record of publish, install, setup and permission changes: one create-only object per event, `state/audit/<ulid>.json`, never changed or deleted by the editor (T1.5, DEC-31).

## Paths and storage (M8, T4.2, T4.3, T5.3, T5.5)

- All keys are `SafePath`: NFC, relative, no `..`, no drive letters, no UNC paths, no `:` alternate streams, no reserved device names (`CON`, `NUL`, …), with case-fold collision checks.
- `LocalFs` refuses symlinks and junctions when reading (`O_NOFOLLOW` or the equivalent) and writes atomically (temp file plus rename).
- Data directories are 0700 (T5.5).
- render-core's copy plan runs only within the entry's directory and the module chain.
- Aux file names are one segment ending in `.xml`, `.json` or `.txt`. Reserved names (`index.html`, `index.json`, `fragments.json`) are refused.

## Publishing (M10, M12, M13, T6.x)

- The commit's `_source/` is the **publish view**. Draft entries, and media used only by drafts, never leave the machine (D9, DEC-15).
- A push names exactly one ref, `refs/heads/save/…`. `refs/camilla/*` is never pushed (T6.9).
- Before any push, scan for `ghu_`, `ghr_`, `gho_`, `ghp_`, `github_pat_` and private-key headers. A match blocks the push.
- Enable auto-merge with `expectedHeadOid` on every enable, including after each force-push (M10).
- Setup-only permissions are dropped after setup and after each re-grant (M13, 02 J7).

## Outbound fetches (M18, T9.1)

- Every server-side fetch of a user-supplied URL (reference import now; excerpts in iteration 2) goes through the safe fetcher:
  - http(s) only;
  - resolve once, then connect to the pinned IP;
  - refuse private, loopback, link-local, CGNAT and metadata ranges, IPv4-mapped forms included, again on every redirect (at most 5);
  - no cookies;
  - size, time and DOM caps.

## Before opening a PR

Changes under these paths require a `security-reviewer` pass over the saved diff. Record the result in the PR.

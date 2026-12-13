# Phase 14 · Editor service API, session and ingress lockdown

**Iteration:** 1 · **Depends on:** 13 · **Branch:** `phase/14-service-api` · **Plan mode:** recommended
**Checkpoints:** 🔒 at the end (TB1, TB3, TB5, TB13, TB14 review)

## Goal

Turn `site-editor` into the loopback web service, with the full ingress lockdown, the session, the REST API, the long-poll change feed, the capability route for preview resources, and credential and log hygiene. The publish, setup and GitHub endpoints are stubs until phases 23–24.

## Read first

- 01 §1.1 (process model), §1.3 (embedded assets), §6.1 (resources), §6.2 (preview delivery), §6.3 (long-polling and job states), §6.4 (session and auth).
- 02 J3 (create, edit, autosave, media, draft, move), J8 (recovery).
- research/localhost-security.md A.1–A.5, C.1–C.4.
- 04 TB1, TB3, TB5, TB13, TB14 rows, and actions M1, M2, M3 (CSP header part), M4 (route headers), M8, plus T1.5 (audit log) and T5.5.
- `.claude/rules/security-editor-service.md`.

## Preconditions and checkpoints

- Ask before adding crates (`tokio`, `axum`, `tower`, `rust-embed`, `secrecy`, `zeroize`, `tracing`/`tracing-subscriber`, platform crates for `prctl` and named pipes).

## Tasks

1. **`crates/api`** on tokio + axum. Wasmtime calls go to the bounded blocking pool from phase 07.
2. **Bind and instance** (M1):
   - bind `127.0.0.1:0`; any other address is a hard error;
   - single instance: a lock file plus a local socket in a per-user 0700 directory with a peer-UID check;
   - Windows: a named pipe with an explicit DACL and `PIPE_REJECT_REMOTE_CLIENTS`;
   - `site-editor open` asks a running instance for a fresh boot token, or starts one.
3. **Bootstrap** (01 §6.4): a one-time token valid 60 s in a 0600 HTML file; it redirects to `/boot#t=…`; `POST /api/v1/boot` swaps it for the `sid` cookie and the session header token.
4. **Middleware, in order:**
   - an exact `Host` check on **every** route;
   - `Sec-Fetch-Site` (except `/p/`);
   - the session cookie **and** `X-Site-Editor-Token` on every `/api` request (GETs included);
   - exact `Origin` and a JSON body on mutations;
   - no CORS (except `/p/`);
   - `frame-ancestors 'none'`;
   - the UI CSP from 01 §6.4 and M3.
5. **Endpoints** (01 §6.1):
   - `/status`, `/changes?since=&wait=25` (long-poll, a versioned in-memory log, `{reset: true}` past the window; events per 01 §6.3);
   - `/site/config`;
   - `/entries`: list, create (mints the ULID and writes `_source/<path>.md`), get, put (`If-Match`, atomic, 412 on conflict), move (ID kept; 409 with dependents unless `force`), delete;
   - `/entries/{id}/assets`: upload (size rules; `svg` profile on SVG; metadata findings, with author credit as its own kind, DEC-19; large-file warning) and `…/strip-metadata` (D10);
   - `/modules`: list, install, link, delete;
   - `/preview/bundle` and `/preview/snapshot` (Editor profile, drafts included, compressed, **no media bytes**: D6);
   - `/auth/logout` (local part: end sessions; token revocation is phase 23);
   - **stubs** returning `501` with a JSON error naming the phase: `/publish*`, `/discarded*`, `/setup/*`, `/oauth/callback`, `/github/permissions`, `/references/import` (phase 20), `/captures` and `/excerpts/*` (iteration 2).
6. **Capability route** `/p/{cap}/…` (M4):
   - a 256-bit per-session capability; GET only; immutable resources only (preview code, the runtime, KaTeX, media by hash, and later pre-flight build pages under `/p/{cap}/build/<id>/…`);
   - headers: `CSP: sandbox` (plus `allow-scripts` and `default-src 'none'` with the capability prefix, `blob:` and `data:` for `frame.html` and build pages), `nosniff`, `no-referrer`, `Access-Control-Allow-Origin: *` without credentials, `Cache-Control: immutable`.
   - pre-flight build pages only (when they arrive): the route adds `crossorigin="anonymous"` to the page's `<script src>` tags and the capability origin next to `'self'` in the page's meta CSP (DEC-19, spike S08, 01 §7.6). The published page is never rewritten; covered by the 🔒 review.
7. **Embedded UI:** a `rust-embed` placeholder `index.html` until phase 16, served `immutable` except the entry HTML.
8. **Workspace and recovery** (02 J8): the Store namespaces; the watcher feeds `snapshot.delta` events; leftover temp files are cleaned at start.
9. **Hygiene** (M2, T1.5, T5.5):
   - the tracing redaction layer (`security-editor-service.md` "Logging and redaction");
   - a panic hook that scrubs secrets;
   - `PR_SET_DUMPABLE=0` on Linux, and no core dumps;
   - an append-only audit log in `state/audit.log` for install, publish, setup and permission events;
   - 0700 data directories.
10. **`site-editor doctor`** skeleton: report the data directory permissions, a single-instance check, and the bind. Later phases add checks.
11. **Tests:**
    - the **M1 matrix**: rebinding `Host`, wrong port, `Origin: null`, cross-site form POST, a `text/plain` body, a GET without the header, a cookie replayed from another port, a non-loopback bind refused, a second OS user on the socket (Linux CI);
    - **M4 headers** on every `/p/` response;
    - **long-poll:** wait, wake, reset;
    - **entries:** a 412 conflict, and a 409 on a move with dependents;
    - **a canary run** (M2 part): a fake token injected into config, errors and panics must not appear in logs, the change feed or `state/`.

## Security actions

**M1, M2 (logging and process part), M3 (CSP header, no token from any GET), M4 (route headers and capability), M8 (API paths), T1.5, T5.5, T13.1, T14.1.**

## Acceptance criteria

- `cargo test -p api -p site-editor --locked` passes, including the M1 matrix and M4 header tests.
- Manual smoke: `cargo run -p site-editor -- open` with `SITE_EDITOR_DATA_DIR=$(mktemp -d)` opens the boot page; `curl` without the header gets 401/403 on `/api/v1/status`. Record the commands and outputs.
- The canary grep is clean.
- `cargo xtask ci` passes.

## Documentation

- `docs/FEATURES.md`: "Local editor service" → `in progress`.
- `docs/features/editor-service.md`: create it (status in progress). Cover how to start the editor (`site-editor open`), that it listens only on this computer, what a session is, the data directory and `SITE_EDITOR_DATA_DIR`, `doctor`, and the security notes (use a dedicated browser profile, 04 §5.1 assumption 1).
- CHANGELOG (Added, Security): "Editor service on loopback with session tokens, Host/Origin checks and a sandboxed preview resource route (E1, E6, 04 M1–M4)."

## Subagents

1. Endpoints, split by area: entries and assets; modules; preview.
2. The M1 test matrix.
3. Platform code (socket and pipe, `prctl`), behind a clear interface.

Keep the middleware in your own hands.

## Wrap-up

PROGRESS.md `blocked` (🔒). Run `security-reviewer`. Open the PR. **Stop for 🔒 sign-off.**

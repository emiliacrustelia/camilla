# 04 · STRIDE threat model and mitigation plan

Status: design draft, revised 2026-12-11 in the resolution pass (DEC-14 D1–D18, the accepted technical choices, and 05 Part B). This document assesses `01-system-architecture.md` ("01 §x"), reconciled with `02-edit-render-publish-and-github.md` ("02 §x"). Controls that 01 or 02 now specify count as **existing**; §4 lists what is still missing and marks which actions DEC-14 has adopted. **PROPOSAL** marks my own ideas, and **CONFLICT** marks a tension with a requirement or decision.

**Scope:** the local desktop editor (E6), the GitHub publish chain, the published site and its readers, and the capture extension (EX5, later). The hosted editor is out of scope (SEC4); §5.3 lists where its risks differ. Modules in iteration 1 are written by the author, so their threat is bugs (SEC5). Malicious third-party modules (SEC1, SEC3) are rated as a future scenario. Composite modules are deferred to iteration 2 (D4); their threat is in §5.5.

## 0. Method

**Rating: risk = likelihood (1–3) × impact (1–3). High = 6–9, Medium = 3–4, Low = 1–2.** Ratings are residual: they assume that what REQUIREMENTS, DEC-1…14, 01 and 02 already specify is built as written. A bracketed rating, e.g. `L [H]`, is the rating once malicious third-party modules exist. **Ranking:** by score, then impact, then the bracketed rating (a threat that becomes High with third-party modules ranks higher), then ID.

| Score | Likelihood | Impact |
|---|---|---|
| 3 | normal use, any web page, or any excerpted site | credentials or repo lost; script on the published site; private data made public; code execution on the author's machine |
| 2 | a plausible bug or a common attacker capability | one page defaced; drafts read locally; checks bypassed; recoverable loss |
| 1 | a rare condition or a targeted attacker | nuisance; self-DoS |

**Assets:** A1 GitHub credentials · A2 editor session (boot token, `sid`, session header token, preview capability) · A3 unpublished content and personal data · A4 published site and domain · A5 repo integrity (`main`, workflows, rulesets) · A6 the author's machine · A7 readers · A8 module store and lock · A9 availability.

## 1. Decomposition, data flow and trust boundaries

```mermaid
flowchart LR
  subgraph DESK["Author desktop (E6)"]
    subgraph BR["Browser profile"]
      UI["Host UI (Vue 3)"]
      ME["Module editors (same realm)"]
      W["Preview worker: render-core.wasm"]
      WM["Module wasm (jco glue)"]
      F["Preview and pre-flight frames (opaque origin)"]
      EXT["Capture extension (EX5)"]
    end
    SVC["Editor service: api, engine, publish, github, excerpts"]
    MH["render-core.wasm + module wasm (wasmtime)"]
    KC[("OS keychain")]
    FS[("Workspace (drafts), modules, cache, state, local refs")]
    LP["Other local processes / OS users"]
  end
  GH[("GitHub API + git")]
  ACT["Actions: site-checks, site-deploy"]
  PG["Pages + custom domain"]
  RD["Readers: page runtime, KaTeX, search, tx-refresh"]
  EXS["External sites"]
  DIST["Installer / updates"]
  SC["Supply chain: crates, npm, actions, KaTeX, modules"]
  LAN["LAN"]
  ME -- "TB2" --- UI
  UI -- "TB1 REST + long-poll" --- SVC
  UI -- "TB3 postMessage" --- W
  W -- "TB4" --- WM
  UI -- "TB3 HTML" --> F
  F -- "TB3 GET /p/cap" --> SVC
  SVC -- "TB4" --- MH
  SVC -- "TB5" --- KC
  SVC -- "TB5" --- FS
  SVC -- "TB6" --> GH
  GH -- "TB7" --> ACT
  ACT -- "TB7 artifact" --> PG
  PG -- "TB8" --> RD
  SVC -- "TB9 fetch" --> EXS
  EXT -- "TB10 /captures" --> SVC
  EXS -. "TB10 DOM" .-> EXT
  DIST -- "TB11" --> SVC
  SC -. "TB12" .-> SVC
  SC -. "TB12" .-> ACT
  LP -. "TB13" .-> SVC
  LAN -. "TB14 refused" .-> SVC
```

| TB | Boundary | Control in the design today |
|---|---|---|
| 1 | Host UI ↔ service | Loopback bind, Host allowlist, Strict cookie, session header on every request (GETs included), Origin + JSON body on mutations, `Sec-Fetch-Site`, CSP (01 §6.4) |
| 2 | Module editors ↔ host UI | None: same realm; frame shim later (01 §4.3) |
| 3 | Preview and pre-flight frames, worker ↔ editor | Opaque-origin frames; capability route (01 §6.4, §7.4, §7.6) |
| 4 | Module wasm and render-core.wasm ↔ host | No WASI; import list; render-core.wasm has no imports; one budget (epoch deadline, `StoreLimits`) on module and render-core Stores, the same in the worker; `module` sanitizer profile; watchdog (01 §3.5, §4.3) |
| 5 | Editor ↔ keychain and filesystem | Keychain; in-memory access token; validated keys; drafts only in the local workspace |
| 6 | Editor ↔ GitHub | App user tokens, one repo, 8 h, PKCE + `state`; setup-only permissions dropped after setup (D14, 02 J7); publish view keeps drafts local (D9); one ref per push (02 §2.3) |
| 7 | Actions ↔ repo | Least privilege, SHA pins + workflow lockfile with "Require lockfile", ruleset, environment, digest-pinned image, drift detection (02 §4) |
| 8 | Pages ↔ readers | Sanitizer profiles at ingestion; page-relative URLs and same-origin `tx-refresh.js`; A5 rules; TR5 hash; CI lint (01 §3, 02 §3.3) |
| 9 | Editor ↔ external sites | `excerpt` sanitizer profile (EX4) |
| 10 | Extension ↔ editor and pages | Pairing token + Origin |
| 11 | Installer and updates | Signing, attestations, security-release check on by default (02 §5.3–5.4) |
| 12 | Supply chain | Locked builds, audits (02 §5.1); module lock (D8) |
| 13 | Local processes and OS users | Session secret; socket ACL |
| 14 | LAN | Loopback bind |

Local Network Access (LNA) is not a control here. Chrome prompts on requests into a more private address space; Firefox 153 enables it by default; WebKit's implementation is still open (bug 250607, status NEW). It covers neither navigations (unverified; Chrome's guide doesn't address them, confirm in spike), loopback-to-loopback requests, extensions nor non-browser clients.

## 2. STRIDE by boundary and element

Columns: L = likelihood, I = impact, R = risk. The last column names the gap and points to its action in §4. Rows re-rated in the resolution pass say so in the Existing column.

### TB1 · Host UI ↔ editor service (`api`)

| ID | STRIDE | Scenario | Assets | L | I | R | Existing | Gap → action |
|---|---|---|---|---|---|---|---|---|
| T1.1 | S, E | DNS rebinding: `evil.example` re-resolves to 127.0.0.1, then calls the API "same-origin" | A2, A3 | 1 | 3 | M | Host allowlist; Strict cookie; session header | Exact `host:port` match on every route, including `/p/` and `/oauth/callback`; tests → M1 |
| T1.2 | T, E | CSRF: a cross-site form POST or `no-cors` fetch hits `/publish` or `/modules/install`. LNA doesn't gate navigations | A4, A5 | 1 | 3 | M | Origin + session header; JSON body on mutations (01 §6.4) *DEC-31 (2026-12-19): the two upload routes take `application/octet-stream`, still with Origin, cookie and header token; it isn't CORS-safelisted, so the preflight is refused.* | Matrix tests → M1 |
| T1.3 | E | XSS in the host UI through module diagnostics, titles or excerpt previews rendered as HTML. `script-src 'self'` also admits same-origin uploads under `/p/` | A1–A5 | 1 | 3 | M | Vue escaping; CSP | No `v-html` ban; CSP paths too wide → M3 |
| T1.4 | I | Cookies aren't port-isolated (RFC 6265): a hostile service on another 127.0.0.1 port receives `sid` and replays it on GETs to read drafts | A3 | 1 | 2 | L | **Resolution pass:** every `/api` request, GETs included, needs the session header; long-polling replaced SSE, so there is no EventSource exception (01 §6.3–6.4) *DEC-31 (2026-12-19): no response that needs only the cookie, such as `GET /`, carries the preview capability: the UI CSP's `frame-src` is `<origin>/p/` (M3, M4).* | — |
| T1.5 | R | No record of who started a publish, install, setup change or capture | A5 | 2 | 1 | L | Publish journal (02 §2.5) | Append-only audit log (cheap) *DEC-31 (2026-12-19): built as one create-only object per event, `state/audit/<ulid>.json`; module install and delete and logout since phase 14, publish, setup and permission events with their phases.* |
| T1.6 | S | Framing the UI; replaying the boot token | A2 | 1 | 1 | L | Strict cookie; one-time 60 s token | `frame-ancestors 'none'` (M1) |
| T1.7 | I | Port-scan fingerprinting of the author | A7 | 2 | 1 | L | LNA (partial) | Accept |

### TB2 · Module editors ↔ host UI (same realm)

| ID | STRIDE | Scenario | Assets | L | I | R | Existing | Gap → action |
|---|---|---|---|---|---|---|---|---|
| T2.1 | E | Editor JS can read the session token and call any endpoint (publish, install, setup). Today the risk is bugs; later, malice | A1–A5 | 1 | 2 | L [H] | Frame shim planned | → M5, M11 (before third parties) |
| T2.2 | T | A buggy editor mutates shared reactive host state or saves into another entry | A3 | 2 | 2 | M | `If-Match`; git history | Instance-scoped `services`; cloned values → M5 |
| T2.3 | D | An editor's loop freezes the UI | A9 | 2 | 1 | L | Autosave | Frame shim later |
| T2.4 | T | A custom-element tag collision hijacks another module's editor or `ek-*` widgets | A3 | 1 | 2 | L [M] | none | Module-prefixed tags (M5) |

### TB3 · Preview worker, preview and pre-flight frames ↔ editor

| ID | STRIDE | Scenario | Assets | L | I | R | Existing | Gap → action |
|---|---|---|---|---|---|---|---|---|
| T3.1 | I | The frame navigates away (the author clicks an external link in the preview, or a library sets `location`). Because the frame's origin is opaque the host posts to `"*"`, so later draft HTML reaches the new site | A3 | 2 | 2 | M | `event.source` check (inbound only) | MessageChannel; re-create the frame → M4 |
| T3.2 | E | A `/p/` resource opened **top-level** ("Open image in new tab" on a scripted SVG, `frame.html`, or a pre-flight build page under `/p/{cap}/build/`) runs at the editor's origin, because the opaque origin comes only from the iframe attribute. It can call the API with the cookie | A1–A5 | 2 | 3 | **H** | Session header on every request; but a page at the editor's origin can still reach the UI (e.g. by framing it) and take the token | `CSP: sandbox` header and `nosniff`; `frame-ancestors 'none'`; no GET returns the session token → M4, M1, M3 |
| T3.3 | I | The capability leaks (frame scripts read `document.URL`; Referer); with `ACAO: *` the reader can fetch draft media | A3 | 1 | 2 | L | 256-bit, per session | `no-referrer`; egress CSP (M4) *DEC-31 (2026-12-19): the capability is never in a response that needs only the cookie (T1.4); the editor gets it from the preview API.* |
| T3.4 | I | Remote resources in the preview track the author or carry exfiltrated data | A3 | 2 | 1 | L | none | Frame CSP (M4) |
| T3.5 | T | Forged `focus-field`, pre-flight results or other frame messages | A3 | 1 | 1 | L | `event.source`; the author still chooses Push anyway | Schema checks (M4) |
| T3.6 | D | Runaway or OOM render in the worker | A9 | 2 | 1 | L | Watchdog with the manifest's budget, the same as the server's (01 §4.3) | Respawn backoff |

### TB4 · Module wasm and render-core.wasm ↔ host (wasmtime; jco in the worker)

| ID | STRIDE | Scenario | Assets | L | I | R | Existing | Gap → action |
|---|---|---|---|---|---|---|---|---|
| T4.1 | E | Wasmtime sandbox escape: Critical escapes in April and October 2026, several on aarch64 (Apple silicon) | A1, A6 | 1 | 3 | M [H] | No WASI; few imports; render-core.wasm has none | Patch cadence → M14 |
| T4.2 | E, I | Path traversal in asset resolution: `assets.resolve("../../.ssh/id_ed25519")`, `module:../`, absolute paths or symlinks copy private files into `site/`, which is a public repo | A3, A6 | 1 | 3 | M [H] | render-core has no file access on either side; it emits a copy plan, and only the host executes it; entry dir + module chain; publish blocks symlinks (02 §2.6) | Read-time normalization and symlink policy in the host → M8 |
| T4.3 | E, T | Aux-file abuse: a name like `../../.github/workflows/x.yml`, a reserved name (`index.json`, `fragments.json`), or `.svg`, `.xhtml` or `.js` aux files serving script on the site. *DEC-25 (2026-12-17): or an `.xml` aux file that a browser renders as XHTML, SVG or MathML, or styles with XSLT, on the site's origin, where no CSP applies* | A4, A5 | 1 | 3 | M [H] | `.html` and reserved names rejected (01 §2.6); `.github/**` taken from `origin/main` (02 §2.3); CI file-type lint (02 §3.3). *DEC-25: page assembly refuses such `.xml` files (`E-AUX-CONTENT`, M8)* | Validate names in `module-host` → M8 |
| T4.4 | T | Sanitizer bypass: mXSS through SVG/MathML namespace confusion (ammonia RUSTSEC-2025-0071) or parser differentials | A4, A7 | 1 | 3 | M [H] | One sanitizer with `module`, `excerpt` and `svg` profiles at ingestion; final pass asserts policy (E-POLICY); nightly fuzz; CI lint (01 §3.1–3.2, 02 §3.3, §5.1) *DEC-26 (2026-12-17): built on html5ever =0.40.1 and roxmltree =0.21.3, not ammonia. A corpus of 166 gadgets (the five ammonia advisories' inputs included) and 10,000 idempotence cases per profile run in CI; the reparse differential compared 4,773 outputs in three engines, locally, until its CI job (phase 30). html5ever 0.40.1 misreads one `annotation-xml` breakout in nested SVG; its output is neutralized and reparses the same in all three engines, so this is accepted as a known difference.* | Gadget corpus; reparse differential → M6 |
| T4.5 | E | **Script gadgets:** `data-*` and classes that the runtime acts on, e.g. an excerpt carrying `<div class="tx" data-tx-src="https://evil/…">` making `tx-refresh.js` inject attacker HTML | A4, A7 | 1 | 2 | L [M] | **Re-rated (was M):** `excerpt` and `svg` profiles strip the reserved runtime vocabulary at ingestion and again at render; `tx-refresh.js` resolves page-relative and refuses other origins; `data-check-exempt` no longer exists (exemptions live only in the plan) (01 §3.1, §3.3; 05 S6, B9, B13). The `module` profile still admits the vocabulary in iteration 1 (SEC5). *DEC-26 (2026-12-17): the citation pop-up's `data-cite*` and `data-ex` attributes and `cite*` classes aren't reserved; revisit before third-party modules. Since `excerpt` keeps `cite*` and `ex*` classes and `aria-describedby`, `cite-popup.js` must key on `data-cite*` only (phase 18). DEC-28: a copy that holds raw HTML goes through the `module` sanitizer, so it can't leave `div.tx` open. DEC-25: copies also lose raw HTML's `id` and `name` and the runtime vocabulary render-core's copies never write (`data-tx-src`, `data-tx-hash`, `data-ann*`, `data-requires-js`, `data-field`, classes `tx` and `ann-*`), and each copy in `fragments.json` passes `assert_policy`* | Gadget corpus (M6); Pre-3P: host markup to placeholders → M6 |
| T4.6 | D | Slow work outside the deadline: quadratic Markdown (cf. comrak CVE-2023-28626, not found in the RustSec database; the chosen pulldown-cmark's 2026 DoS advisories need wikilinks, which stay off, and are fixed in 0.13.6; DEC-16, S13), a naive spec §1.8 math scan (quadratic; render-core's is linear, S13), many crossing annotations, large host-side copies | A9 | 1 | 2 | L | **Re-rated (was M):** render-core now runs as WASM under the same epoch deadline and `StoreLimits` as modules, on the server and (via the watchdog) in the browser (D1, 01 §3.5, §4.3); input caps; nightly fuzz *DEC-23 (2026-12-14): a property test runs render-core's entry-level exports (`parse-entry`, `serialize-entry`, `render-preview`, `content.markdown`, `content.plain-text`) on generated entries in CI; the libFuzzer target in `fuzz/` is only checked (`cargo check`) in CI and runs nightly from phase 30.* | Depth and annotation caps → M9 |
| T4.7 | I | Publish builds show `draft = true` entries to modules, so aggregator lists, `index.json` and `feed.xml` publish them | A3 | 1 | 2 | L | **Re-rated (was M), resolved by D9:** drafts are absent from the Publish-profile SiteIndex before any module runs (01 §3.1, §5.1). *DEC-28 (2026-12-17): no profile gives a draft's `fragments.json`, a draft source embeds as missing, and the publish profile's `W-TX-MISSING` reads alike for a draft and a missing entry, so it can't reveal a draft. Other snapshot diagnostics still name their entry's file, drafts' included, so build diagnostics stay local: never in a commit, a PR body, a check summary or `site/` (phase 13 and the Save phases)* | Fixture test (M12) |
| T4.8 | S | A package claims `core.blog` or a parent's id, or swaps a locked version | A8 | 1 | 2 | L [M] | sha256 at install; lockfile with source (D8) | Reserve `core.*`; hash at every load (M11) |
| T4.9 | T | A tampered `.cwasm` cache file (deserializing it is unsafe, confirmed by S15: a flipped code byte still loads), including the precompiled render-core | A6 | 1 | 1 | L | Own cache only; key includes the full wasmtime version, the compatibility hash and the editor version; atomic writes (DEC-16, 01 §2.2) | Needs same-user write already; High if hosted |

### TB5 · Editor ↔ OS keychain and filesystem

| ID | STRIDE | Scenario | Assets | L | I | R | Existing | Gap → action |
|---|---|---|---|---|---|---|---|---|
| T5.1 | I | Tokens leak through logs, panic messages, crash dumps, argv, UI toasts or the change feed | A1 | 2 | 3 | **H** | Push uses a git2 credential callback (02 §2.3); research C.3 | Redaction, non-dumpable process, canary test → M2 |
| T5.2 | I | The manifest-flow PEM or webhook secret is kept: a non-expiring way to mint installation tokens | A1 | 1 | 3 | M | Zeroized and discarded (02 J1) | Make it structural; test → M2 |
| T5.3 | I, T | Workspace escape through API paths (`..`, `C:`, UNC, `CON`, `:stream`, case collisions) or symlinks and junctions in a cloned repo (02 J8 "connect existing site"); whatever is read can be published | A3, A6 | 1 | 3 | M | Validated keys; path rules (02 J3) | → M8 |
| T5.4 | I, E | Same-user malware reads the unlocked Secret Service (no per-app ACL), the cookie store or process memory | A1–A6 | 1 | 3 | M | One repo; 8 h tokens; setup-only permissions dropped (M13, adopted) | Accepted residual (RR1); → M2 |
| T5.5 | I | Data directories (workspace with drafts, discarded refs) readable by other OS users (umask) | A3 | 1 | 2 | L | none | 0700 (cheap) *DEC-31 (2026-12-19): built: unix 0700 (the store's folders, `run/`, `logs/`); Windows an owner-only protected DACL on the data folder, `run/` and `logs/`, with the tree checked before the first protection and the direct entries at every start; `doctor` checks them. Accepted residuals, all needing another account that could write into the data folder before camilla first made it private: the race between the walk and the permission change, a forged entry two or more levels down seen only at that first start, and a folder moved in deeper later.* |
| T5.6 | D | Caches, discarded saves or uploads fill the disk | A9 | 1 | 1 | L | Discarded refs pruned after 30 days (02 §2.4) | Accept |

### TB6 · Editor ↔ GitHub API and git

| ID | STRIDE | Scenario | Assets | L | I | R | Existing | Gap → action |
|---|---|---|---|---|---|---|---|---|
| T6.1 | E | A stolen token used while it holds the setup-only permissions (Administration, Workflows, Pages; Repository creation is no longer requested, DEC-18), during setup or a re-grant window: it can delete the repo, drop rulesets or backdoor workflows. Outside those windows it holds Contents, Pull requests, Checks and Actions read, and can still publish through the PR path (checks apply) | A4, A5 | 1 | 3 | M | One repo; 8 h; **M13 adopted:** step-down after setup and after each re-grant, persistent notice and `doctor` flag (D14, 02 J7) | Residual accepted (RR1) |
| T6.2 | S | Code injection or interception at the manifest-flow redirect (which returns the PEM and secrets), or login CSRF at the OAuth callback binding an attacker's repo | A1, A4 | 1 | 3 | M | `state` on both flows (02 J1); PKCE | One-shot listeners; tests → M2 |
| T6.3 | T | Auto-merge on the wrong head (a stranger's fork PR, or a concurrent push) | A4 | 1 | 3 | M | `head=<owner>:<branch>`, `expectedHeadOid` on every enable (re-enabled after each force-push), `sha` guard, lease on push (02 §2.4–2.5); **M10 adopted** as a mock-GitHub test (02 §4.7) | — |
| T6.4 | I | **Failed saves go public.** A Save pushes to a public PR branch before checks pass (DEC-13); after Discard the version stays reachable through PR refs until GitHub Support purges them. (Drafts no longer: `draft = true` entries never leave the machine, D9) | A3 | 2 | 2 | M | **Re-rated (was H):** drafts excluded from the publish view and the commit (D9); local pre-flight checks catch most failures before the push (D11); the Save dialog says the version becomes public now (03 Design 10) | **Accepted residual (RR2, DEC-14 D11)** |
| T6.5 | I | Photo GPS and device serials published because the author keeps them after the warning; copies of paywalled excerpts (RR7) | A3 | 1 | 3 | M | **Re-rated (was H):** location/camera metadata warning at upload and again in the Save dialog, with a lossless strip (D10, 01 §3.4; field-level and lossless in JPEG, PNG, WebP and HEIC, spike S12, DEC-19); noreply author (02 §2.3) | Fixture test (M12) |
| T6.6 | I | Third-party secrets pasted into content are pushed | A3 | 1 | 2 | L | Blocking pre-push scan; push protection (02 §2.6, J1) | — |
| T6.7 | R | Commits from a stolen token are indistinguishable from the editor's | A5 | 1 | 1 | L | Commit trailers | Audit log |
| T6.8 | D | A GitHub outage or rate limit | A9 | 1 | 1 | L | Workspace keeps everything; idempotent resume; timeouts end in *couldn't complete* (02 §2.5) | Accept |
| T6.9 | I | **New:** local-only data (draft entries in the working tree, `refs/camilla/discarded/*`, and since DEC-35 `state/deleted/` and the addresses drafts remember) pushed by a broad refspec or a composition bug | A3 | 1 | 2 | L | Tree composed from the publish view only; the push names exactly one ref, `refs/heads/save/…` (02 §2.3) | Test that no draft file or discarded ref ever reaches the remote (M12) |

### TB7 · GitHub Actions ↔ repo

| ID | STRIDE | Scenario | Assets | L | I | R | Existing | Gap → action |
|---|---|---|---|---|---|---|---|---|
| T7.1 | E | A compromised action in `package` or `deploy` (`id-token`, `pages: write`) deploys anything. tj-actions moved tags in more than 23,000 repos (2025); an industry report (not GitHub) describes 2026 impostor-commit incidents; a SHA pin guarantees immutability, not provenance | A4 | 1 | 3 | M | SHA pins, `sha_pinning_required`, GitHub-owned actions only, **workflow lockfile with "Require lockfile"** (M15 adopted, 02 §4.8) | Residual: GitHub notes that locking does not determine whether a dependency is safe; accept |
| T7.2 | E | Harness supply chain (npm, Playwright, browsers) forges a pass | A4 | 1 | 2 | L | `npm ci --ignore-scripts`; digest-pinned Playwright image; read-only token; no secrets (02 §4.1–4.2) | — |
| T7.3 | E | Fork-PR pwn requests, self-hosted runners, `${{ }}` injection | A5 | 1 | 1 | L | No `pull_request_target`/`workflow_run`, env-only interpolation, external-contributor approval, zizmor (02 §4.8) | — |
| T7.4 | T | Unchecked deploy: bootstrap commit A, or a ruleset edited away | A4 | 1 | 2 | L | No bypass actors; `main`-only environment; `verify.mjs` (02 §4.6–4.7) | Residual path is T6.1 |
| T7.5 | T | Workflow drift or a backdoor goes unnoticed | A5 | 1 | 2 | L | `templates.json` exact hashes checked before each Save; no Dependabot edits to owned files (D17, 02 §4.9) | — |
| T7.6 | S | A same-named status from another source | A4 | 1 | 1 | L | `integration_id` pin (02 §4.7) | — |
| T7.7 | I | Public check screenshots of pages from a failed save | A3 | 2 | 1 | L | 14-day retention; drafts never reach CI (D9) | Already public (T6.4) |
| T7.8 | T | Module check probes (`.site/checks/`, 02 §4.4) share the page context with the baseline probes, so they can patch measurements, including the non-waivable checks | A4 | 1 | 2 | L [M] | Trusted like their module (SEC5) | Separate contexts (M11) |

### TB8 · Pages ↔ readers (page runtime, KaTeX, search, transclusion)

| ID | STRIDE | Scenario | Assets | L | I | R | Existing | Gap → action |
|---|---|---|---|---|---|---|---|---|
| T8.1 | E | DOM XSS in the runtime: `list-search.js` renders `index.json` titles, `cite-popup.js` copies HTML, `tx-refresh.js` uses `innerHTML` | A4, A7 | 2 | 2 | M | Sanitizing at ingestion; same-origin `tx-refresh.js` (01 §3.3); CI catches noisy payloads | `textContent`, cloned nodes → M7 |
| T8.2 | T | No defense in depth: Pages sends no custom headers, and a meta CSP can't carry `frame-ancestors`, `sandbox` or reporting | A4, A7 | 2 | 2 | M | CI static lint (02 §3.3) | Meta CSP → M7 |
| T8.3 | E | A scripted SVG (uploaded, or copied from an excerpt) opened directly runs on the author's domain | A4 | 1 | 2 | L | **Re-rated (was M):** `svg` profile on upload and at render; captured SVG refused (01 §3.1, §3.4). *DEC-26 (2026-12-17): an SVG file is read as XML, with no entity expanded; `script`, `foreignObject`, `style` and the animation elements go, references must be `#…`, and attributes may call only allowlisted CSS functions. Neither pass is wired yet: phase 13 applies `svg` at render, phase 14 at upload* *DEC-30 (2026-12-19): the build applies it to every `.svg` it publishes, through `editor.sanitize-svg`* | Residual is T4.4 (M6) |
| T8.4 | T, D | KaTeX: a compromised release on upgrade; macro DoS from excerpted math (CVE-2024-28243/-28244, fixed in 0.16.10); `trust: true`; deep nesting that crashes the renderer or throws past `throwOnError` (S11, DEC-17) | A4, A7 | 1 | 3 | M | Pinned and self-hosted (DEC-7, 02 §3.1) | → M16 |
| T8.5 | S | Domain takeover if verification is skipped (setup step optional) and Pages is later disabled; wildcard DNS | A4 | 1 | 3 | M | TXT shown, HTTPS enforced (02 J1) | → M17 |
| T8.6 | I | Hotlinked media track readers | A7 | 2 | 1 | L | No external subresources (02 §3.3). *DEC-27 (2026-12-17): an excerpt's media is copied or omitted, never loaded from its source* | — |
| T8.7 | T | **Iteration 2 (DEC-15).** DOM clobbering through excerpt `id`/`name` | A4 | 2 | 1 | L | `excerpt` profile drops `id`/`name`; duplicate IDs rejected. *DEC-27 (2026-12-17): stored excerpts render in iteration 1, and `assert_policy(excerpt)` refuses an `id` or `name` in one (`E-EX-UNSAFE`)* | — |
| T8.8 | D | Heavy pages; fragment fetch storms | A7 | 1 | 1 | L | DEC-12 jank check | Accept |

### TB9 · Editor ↔ external sites (`excerpts`)

External excerpt fetching and re-check (EX2/EX3) are **deferred to iteration 2** (DEC-15), so T9.3 and T9.4 are iteration 2. T9.1 and T9.2 stay in iteration 1 because DOI/URL reference imports use the same safe fetcher (M18); their excerpt vectors arrive with iteration 2. Ratings are unchanged.

| ID | STRIDE | Scenario | Assets | L | I | R | Existing | Gap → action |
|---|---|---|---|---|---|---|---|---|
| T9.1 | I, E | SSRF: excerpt or reference-import URLs (pasted, captured, or stored and re-fetched on save, EX3; DOI/URL import, 01 §6.1) reach a router, the editor's own port or other local services; the response is stored and pushed publicly | A3, A6 | 1 | 3 | M | none | → M18 |
| T9.2 | D | Gzip bombs, endless bodies, huge DOMs | A9 | 2 | 1 | L | 10 s budget (02 J5) | Caps (M18) |
| T9.3 | I | **Iteration 2 (DEC-15).** Re-checks reveal the author's IP and activity to cited sites | A3 | 2 | 1 | L | Only entries in the save (02 J5) | Accept |
| T9.4 | S | **Iteration 2 (DEC-15).** Cloaking or forged citation metadata | A4 | 2 | 1 | L | Author review | Accept |

### TB10 · Capture extension (EX5; iteration 2 or later, DEC-15)

| ID | STRIDE | Scenario | Assets | L | I | R | Existing | Gap → action |
|---|---|---|---|---|---|---|---|---|
| T10.1 | E | **Iteration 2 (DEC-15).** A hijacked store account ships a malicious update (as with Cyberhaven, Dec 2024, which stole sessions); broad host permissions let it read the editor DOM (session token) and github.com sessions | A1–A3 | 1 | 3 | M | none | → M19 |
| T10.2 | S | **Iteration 2 (DEC-15).** Impersonating the extension at `/captures`; a loose Origin exception (`null`, `chrome-extension://*`) | A3 | 1 | 2 | L | Pairing + Origin | M19 |
| T10.3 | I | **Iteration 2 (DEC-15).** Page scripts reach the pairing token (content script, `externally_connectable`) | A2 | 1 | 2 | L | none | M19 |
| T10.4 | T | **Iteration 2 (DEC-15).** Page JS falsifies the selection or metadata | A4 | 2 | 1 | L | Sanitizer | Inbox review (M19) |

### TB11 · Installer and update channel

| ID | STRIDE | Scenario | Assets | L | I | R | Existing | Gap → action |
|---|---|---|---|---|---|---|---|---|
| T11.1 | T, E | Hijacked distribution: release CI or signing compromised, a fake page or tap, a tampered `curl \| sh`; Linux has only checksums and attestations that few users verify | A1, A6 | 1 | 3 | M | Immutable releases, attestations, OIDC signing, release environment; attested `.deb`/`.rpm` (02 §5.3) | Signed repositories later; attestation-verifying updater → M20 |
| T11.2 | E | Known wasmtime, sanitizer and KaTeX flaws persist because the author never hears about fixes | A4, A6 | 1 | 2 | L | **Re-rated (was M):** the security-release check is on by default (02 §5.4, 05 B4) | → M14 |
| T11.3 | E | DLL search order, writable install directory, PATH | A6 | 1 | 2 | L | Signed | Per-user install |

### TB12 · Supply chain: module packages and dependencies

| ID | STRIDE | Scenario | Assets | L | I | R | Existing | Gap → action |
|---|---|---|---|---|---|---|---|---|
| T12.1 | E | A typosquatted crate (faster_log and async_println, 2025) in a binary that holds tokens; `build.rs` and proc-macros run at build time | A1, A6 | 1 | 3 | M | cargo-deny/audit, `--locked` (02 §5.1) | cargo-vet for new crates → M21 |
| T12.2 | E | A compromised npm package in the UI (Vue 3, D2), Tiptap, Vite or page-runtime toolchain (Shai-Hulud, 2025) puts malicious JS in the UI realm or on every page. Audits only catch known advisories | A1–A7 | 2 | 3 | **H** | Frozen lockfile, `pnpm audit`, Dependabot cooldown (framework repo) | → M21 |
| T12.3 | E | Module editor JS and libraries (M1b) are **unsandboxed JS**: the wasm sandbox covers renderers only. `.sitemod` files are unsigned | A1–A7 | 1 | 3 | M [H] | Import approval; sha256; lockfile; plan in 02 §5.6 | → M11 (before third parties) |
| T12.4 | T | A changed `modules.lock` prompts installing an unexpected module | A8 | 1 | 2 | L | Install prompt with hash and source (01 §2.2) | M11 |

### TB13 · Other local processes and OS users

| ID | STRIDE | Scenario | Assets | L | I | R | Existing | Gap → action |
|---|---|---|---|---|---|---|---|---|
| T13.1 | E | Another OS user asks the instance socket or pipe for a **fresh boot token**. Windows' default pipe DACL grants read to Everyone and anonymous; pipes accept SMB clients | A1–A5 | 1 | 3 | M | Research A.3 | → M1 |
| T13.2 | S | Squatting the socket path in a shared temp directory | A2 | 1 | 2 | L | none | Owner check (M1) *DEC-31 (2026-12-19): the socket sits in `<data>/run/` (0700), not a shared temp folder; a stale socket file is replaced only by the lock's holder. On Windows the server takes the pipe with first-instance, and the client refuses a pipe served or owned by another account.* |

### TB14 · LAN

| ID | STRIDE | Scenario | Assets | L | I | R | Existing | Gap → action |
|---|---|---|---|---|---|---|---|---|
| T14.1 | E | A non-loopback bind (misconfiguration, the E6 advanced mode) exposes the API over cleartext | A1–A5 | 1 | 3 | M | "Refuse other binds" | Enforce in code → M1 |
| T14.2 | T | **Iteration 2 (DEC-15).** `http://` excerpt sources tampered in transit | A4 | 1 | 1 | L | Sanitizer | HTTPS upgrade (M18) |

## 3. Risk summary

68 threats in iteration 1 (T4.10 moved to §5.5 with composites; T6.9 is new). DEC-15 defers external excerpts, so 8 excerpt-only threats (T8.7, T9.3, T9.4, T14.2 and the extension threats T10.1–T10.4) are tagged **Iteration 2** and no longer counted here; no rating changed. T4.5's excerpt vector is iteration 2, but the threat stays (SVG, and the `module` profile, remain).

| Rating | Count | IDs |
|---|---|---|
| **High** | 3 | T3.2, T5.1, T12.2 |
| **Medium** | 28 | T1.1–1.3, T2.2, T3.1, T4.1–4.4, T5.2–5.4, T6.1–6.5, T7.1, T8.1, T8.2, T8.4, T8.5, T9.1, T11.1, T12.1, T12.3, T13.1, T14.1 |
| **Low** | 37 | the rest, minus the iteration 2 threats |

Of the 28 Medium threats, 5 score 4 (L2 × I2: T2.2, T3.1, T6.4, T8.1, T8.2) and 23 score 3 (L1 × I3).

**What changed in the resolution pass** (previously 5 High / 32 Medium / 39 Low): T6.4 (failed saves; drafts resolved by D9, the rest accepted) and T6.5 (metadata warning, D10) drop from High to Medium. T4.5 (sanitizer profiles), T4.6 (render-core under wasmtime limits, D1), T4.7 (drafts excluded, D9), T8.3 (`svg` profile) and T11.2 (update check on by default) drop from Medium to Low. Doc 02's GitHub controls had already lowered T6.6, T7.1–T7.5 and T9.3. With malicious third-party modules, T2.1, T4.1–4.4 and T12.3 become High, and T2.4, T4.5, T4.8 and T7.8 become Medium.

**Top 10** (unchanged by DEC-15; by score, then impact, then bracketed rating, then ID):

1. T3.2 (H, 6): a top-level `/p/` SVG, `frame.html` or pre-flight page runs at the editor's origin.
2. T5.1 (H, 6): tokens leak through logs, dumps, the UI or the change feed.
3. T12.2 (H, 6): a compromised npm package in the UI or page runtime.
4. T2.2 (M, 4): a buggy module editor mutates host state or saves into another entry.
5. T3.1 (M, 4): draft HTML is posted to a navigated preview frame.
6. T6.4 (M, 4): a failed save is public in its PR and survives Discard (accepted, RR2).
7. T8.1 (M, 4): DOM XSS in `list-search.js`, `cite-popup.js` or `tx-refresh.js`.
8. T8.2 (M, 4): no CSP or other defense in depth on Pages.
9. T4.1 (M [H], 3): wasmtime sandbox escape.
10. T4.2 (M [H], 3): path traversal publishes private files.

**Impact-3 watch list** (score 3, among the 23): T4.3/T5.3 (writes or reads outside the workspace), T6.5 (location data, if the warning is dismissed), T6.1 (stolen token during a re-grant window), T4.4 (sanitizer bypass) and T7.1 (compromised action).

## 4. Prioritized mitigation actions (all High and Medium risks)

"When": **It1** = iteration 1; **Pre-3P** = before any third-party module; **Later** = with EX5 or auto-update. "Status": **Adopted** = now specified in 01/02 by DEC-14 (verification still to be built); **Open** = still an action for the implementation; **Reduced** = scope narrowed by DEC-14. Ordered by the highest risk each action addresses.

| # | Addresses | Action | Where | Trace | When | Status | Verification |
|---|---|---|---|---|---|---|---|
| **M4** | T3.2, T3.1 | **Preview containment.** Every `/p/` response (preview resources, media, pre-flight build pages) sends `CSP: sandbox`, `nosniff` and `no-referrer`. `frame.html` and pre-flight pages add `allow-scripts` and `default-src 'none'`, with sources limited to the capability prefix, `blob:` and `data:`. Host and frames talk over a `MessageChannel` set up by nonce handshake, never `"*"`. A second `load` re-creates the frame; links open in a `noopener` tab. Pre-flight build pages only: the route adds `crossorigin="anonymous"` to the page's `<script src>` tags and the capability origin next to `'self'` in the page's meta CSP, so in-page error signals work in the opaque-origin frame (DEC-19, spike S08; the published page is never rewritten) *DEC-31 (2026-12-19): the route is built: a per-session 256-bit capability, ended at logout; GET and HEAD only; render-core's wasm under its own hash and workspace media by content hash, never `.md` files, `_source/_…` paths or API data; the headers on every response, errors included, and a handler's CSP must start with `sandbox` and may add only `allow-scripts`; one 404 for an unknown capability, a wrong hash or a missing file. The editor gets its capability only from `/api/v1/preview/bundle` (cookie and header token). `frame.html` and the MessageChannel are phase 15's (DEC-32), the pre-flight pages phase 24's.* *DEC-35 (2026-12-25), one exception to "never `_source/_…` paths": the media in a draft's folder, `_source/_drafts/<id>/`, are served, since the draft's preview shows them. The draft's `.md` files, names directly in that folder that start with `_`, and every other `_source/_…` path still aren't.* *DEC-32 (2026-12-19): the frame CSP also allows `style-src-attr 'unsafe-inline'` (module and KaTeX style attributes, as the site's CSP does) and `media-src {prefix} blob:`, with `base-uri {prefix}`, `form-action 'none'` and `frame-ancestors` the editor's origin; no inline script. Inbound messages are checked against a schema and `event.source`; a link with any scheme but http(s) is cancelled in the frame. Playwright covers the navigated frame, the forged hello and the cancelled link in Chromium, Firefox and WebKit; the top-level pre-flight page waits for phase 24.* | `api` `/p/`, `ui/preview-worker` | E5, DEC-10, D11, 01 §7.4, §7.6 | It1 | Open | Playwright: a top-level SVG or build page runs with origin `"null"` and its API calls fail; after a link click, no message is delivered. *DEC-31, DEC-32: `m4_frame_csp`, `m4_handler_csp_keeps_the_sandbox`, `m4_p_headers_even_on_errors`, `m4_capability_never_in_a_ui_response`; the e2e tests "m4: frame.html opened top-level…" and "m4: a /p/ SVG opened top-level runs no script" in Chromium, Firefox and WebKit; the top-level pre-flight page waits for phase 24* |
| **M2** | T5.1, T5.2, T6.2 | **Credential hygiene.** `secrecy`/`zeroize` types with no `Serialize` or `Display`; a tracing redaction layer; a panic hook that scrubs secrets; `PR_SET_DUMPABLE=0`, no core dumps; the PEM type can't be persisted; one-shot callback listeners. Redaction also covers GitHub profile fields and the signed query strings of artifact download redirects (DEC-18, spikes S02, S07) *DEC-31 (2026-12-19): built in the editor service. Every log line to stderr and `<data>/logs/editor.log` (0600, 10 MiB plus one older file) passes a redacting writer (token prefixes, hex runs of 32 or more, the rule's header values, OAuth's and the boot fragment's URL keys), and so does a panic's text. `PR_SET_DUMPABLE` 0 on Linux and `RLIMIT_CORE` 0 on unix, first thing at start; nothing yet on Windows (open: a candidate for phase 31, in `prompts/PROGRESS.md` Notes). Tokens are 256-bit `SecretString`s compared in constant time. The end-to-end canary puts a fake token in the config and in refused requests, and greps `editor.log`, stderr, stdout, `state/`, the change feed and `doctor`'s report; unit tests check that a panic's text is redacted; the opener's argv holds only the boot file's path. `open` and `serve` refuse an elevation the user chose (`sudo`, `doas`, `pkexec`, setuid; Windows "Run as administrator") unless `CAMILLA_ALLOW_ADMIN=1`, and warn when there is no ordinary way to run; `build` only warns. Open (phase 23): PEM blocks in the redaction, the OAuth callback, `.git/config`.* | `github`, `api` | DEC-2, DEC-3, R1 | It1 | Open | Canary-token end-to-end run, then grep logs, `state/`, `.git/config`, dumps, argv and the change feed |
| **M21** | T12.1, T12.2 | **Dependency hygiene** (adds to 02 §5.1). pnpm: dependency build scripts allowlisted (`allowBuilds`, with `strictDepBuilds`), `minimumReleaseAge` ≥ 1 day, `blockExoticSubdeps`, `trustPolicy: no-downgrade`. cargo-vet for new crates. UI builds in CI only; developers install inside a container. The site-repo harness is built under these rules in `ui/site-checks` and vendored with an npm lockfile (02 §4.1, 05 B21) *DEC-23 (2026-12-14): `fuzz/` (`libfuzzer-sys` =0.4.13, licensed `(MIT OR Apache-2.0) AND NCSA`, whose build script compiles C++ when CI checks `fuzz/`) is outside the workspace and so outside `cargo deny`; covering it, and the NCSA licence, is deferred to phase 30.* *DEC-26 (2026-12-17): html5ever =0.40.1 and roxmltree =0.21.3 (18 crates); `tests/sanitizer-differential/` (playwright =1.66.0) gets the pnpm settings above before CI runs it (phase 30). DEC-27: hayagriva =0.10.1 in render-core (about 55 crates). `deny.toml` ignores four advisories in code render-core never reaches, kept so by clippy `disallowed-methods` (Hayagriva's YAML and citationberg's XML readers) and cargo-deny wrapper bans on quick-xml, serde_yaml and unsafe-libyaml; 0BSD is allowed for roman-numerals-rs only; cargo vet for its build scripts and proc-macros waits for phase 30. DEC-28: sha2 =0.11.3 in render-core, already in the workspace.* *DEC-30 (2026-12-19): two downloads, imagesize =0.15.0 and sha1 =0.11.0 (git ids, so git2 waits for phase 24), both in `engine`. Already in the lock and now used directly: roxmltree =0.21.3 and flate2 =1.1.11 (zlib-rs backend) in `engine` and `media-meta`; tokio, anyhow and tempfile in the CLI, xtask and tests.* *DEC-31 (2026-12-19): axum =0.8.9 without default features (`http1`, `json`, `query`, `tokio`), rust-embed =8.14.0, secrecy =0.10.3, tracing =0.1.45 and tracing-subscriber =0.3.24 (`fmt` and `std`) in `api`; no tower-http, cookie crate, reqwest or opener. wasmtime moved to 48.0.12 (M14).* *DEC-32 (2026-12-19): the `ui/` dev packages are exact pins at least a day old (pnpm 12.29.0, TypeScript 6.0.3, Vite 8.4.4, Vitest 5.1.2, ESLint 10.17.0, @eslint/js 10.0.1, typescript-eslint 8.76.0, @playwright/test 1.66.0), installed and run only in containers pinned by digest; `js-component-bindgen` =2.11.0 in `module-host` and `xtask`. The `ui` and `preview-e2e` jobs are required checks.* | `ui/`, workspace | G5, SEC3 | It1 | Open | An unapproved build script fails the install; CI fails on an unvetted crate |
| **M5** | T2.2 (T2.1, T2.4) | **Editor containment.** Now: the session token sits in a closure; `services` is instance-scoped and passes cloned values; the server checks the module on `PUT`; tags carry a module prefix; `editor-api` messages are postMessage-serializable. Pre-3P: the `isolation = "frame"` shim is mandatory for non-built-ins, with server-side checks of each module's scope | `editor-kit`, `ui/host`, `api` | M1a, DEC-4, SEC1 | It1; Pre-3P | Open | A test module calling `/api/v1/publish` fails; shim conformance suite |
| **M12** | T6.4, T6.5, T4.7, T6.9 | **Confidentiality gate.** (a) `draft = true` entries stay local: absent from the publish view, the SiteIndex and the commit (D9). *DEC-21: the publish view fails closed on E-ENV or E-HEADER-TYPE, and carries media only from a published entry's own directory.* *DEC-24: it also fails closed on E-BUDGET of an entry that isn't a draft, which can't be rendered and whose media aren't read.* (b) A warning on GPS/location metadata and serials, with a lossless strip (D10); field-level, in all four formats, HEIC included (DEC-19, S12). (c) The Save dialog says the version is public on GitHub at once, even if checks fail, and that Discard can't erase it (D11). (d) Local pre-flight responsive checks before the push (D11); the runner pauses while its tab is hidden (DEC-19, S08) *DEC-27 (2026-12-17): the publish view also carries the `copy` files a placed excerpt's stored HTML uses; `omit` items, unused items and captures that aren't placed stay local. DEC-28: no profile gives a draft's copies or `fragments.json`, and `W-TX-MISSING` doesn't reveal a draft (T4.7); other build diagnostics still name drafts' files, so they stay local. Open (phase 13): a copy's pictures and excerpt media must never be resolved against the embedding entry's folder, which could publish a local-only file.* *DEC-30 (2026-12-19): closed. A copy's relative `img src` points at the source page's published file, and assembly never sizes a copy's pictures against the embedding entry. The copy plan resolves media as the publish view does, and the commit carries the publish view's files plus the `_source/` files copies published. `build.json` and `check-plan.json` hold no diagnostics. For (b), the `media-meta` crate scans and strips; the build warns `W-MEDIA-METADATA`, and `engine::strip_metadata` rewrites one image only when called, never over a changed file.* *DEC-31 (2026-12-19): (b) an upload reports the findings by field, never by value, and `POST /entries/{id}/assets/{name}/strip-metadata` strips one file; it takes no `If-Match` yet (open).* *DEC-35 (2026-12-25): (a) a file under `_source/_drafts/` is a draft whatever its header says, and nothing from that folder is carried. A draft's `aliases` stay with it, so the repo has no list of posts that were taken down. The commit is composed from live versions plus the entries the author named, so unfinished edits in other posts stay local. (c) Unpublish and Delete say that earlier versions stay in the public history.* | `engine`, `publish`, `ui/host` | R3, R7, DEC-13, D9–D11 | It1 | **Adopted** (01 §3.1, §3.4, §5.1, §7.6; 02 J5, §2.3) | Draft fixture absent from the tree, `index.json` and `feed.xml`; a GPS image in each format (JPEG, PNG, WebP, HEIC) raises the warning and strips losslessly: pixel hash and coded data equal, orientation kept, no residual field (DEC-19, S12); no draft file or discarded ref on the remote. *DEC-35: a file in `_drafts/` without `draft = true`, an edit in a post the publish doesn't name, and a draft's `aliases` are all absent from the commit.* *DEC-30: `m12a_drafts_and_draft_only_media_stay_local`, `m12_copy_pictures_point_at_the_source_page`, `d10_photo_metadata_is_reported`* |
| **M7** | T8.1, T8.2 (T4.5) | **Runtime and site CSP.** The runtime writes DOM via `textContent`; `cite-popup.js` clones endnote nodes; `tx-refresh.js` resolves `data-tx-src` against `location` and requires the same origin (adopted, 01 §3.3, 05 B9). Every page carries a meta CSP: `default-src 'self'; script-src 'self'; style-src-elem 'self' 'sha256-…'; style-src-attr 'unsafe-inline'` (KaTeX); `img-src 'self' data:; object-src 'none'; base-uri 'none'; form-action 'none'`. **PROPOSAL:** add `require-trusted-types-for 'script'`, after checking that the meta form works in all three engines. *DEC-25 (2026-12-17): the CSP is the same string on every page, the noscript style's hash included. On a page whose module requires JavaScript, a slot `link` item that needs it carries `data-requires-js`, so it is hidden when JavaScript is off. `.xml` aux files, which no CSP covers, are checked under M8. Open (runtime phase): on a `<login>.github.io/<repo>/` site, same origin also admits the user's other project sites, so `tx-refresh.js` should confine `data-tx-src` to the site's root.* *DEC-34 (2026-12-24): the light/dark script reads one stored value, accepts only `light` or `dark`, and writes only the root's `data-theme` attribute.* *DEC-35 (2026-12-25): forward pages have the CSP and no script. Their target is a page-relative URL that render-core makes from an entry's path, never text from an entry, so they can't lead to another site.* | `page-runtime`, `render-core` | DEC-7, TR3, TR5, A3, B5 | It1 | Open (URL part adopted) | A CSP violation fails check 12; tests with a hostile `index.json` and `fragments.json` |
| **M1** | T1.1, T1.2, T13.1, T14.1 | **Ingress hardening.** Exact `host:port` on all routes; mutations need exact Origin, the session header and a JSON body (adopted, 01 §6.4); `frame-ancestors 'none'`. A non-loopback bind is a hard error. The socket sits in a per-user 0700 directory with a peer-UID check; the Windows pipe gets an explicit DACL and `PIPE_REJECT_REMOTE_CLIENTS` *DEC-31 (2026-12-19): built in phase 14. `Host` is exactly `127.0.0.1:<port>`; `/api` takes `Sec-Fetch-Site: same-origin` or none, so other local ports are refused too; `OPTIONS` is refused outside `/p/`. The two upload routes take `application/octet-stream` instead of JSON, still with the exact Origin, the cookie and the header token. The instance is per data folder: `<data>/run/instance.lock` and `api.sock` (0600 in a 0700 folder; each end checks the other's uid), or on Windows a pipe with an owner-only DACL, `PIPE_REJECT_REMOTE_CLIENTS` and first-instance, whose client refuses a pipe served or owned by another account. A boot file named by a running instance is opened only as `<run>/boot-<16 hex>.html`. Tests: `crates/api/tests/ingress.rs` and `instance.rs`; the Linux `test` job runs the second-OS-user probe as `nobody`; on Windows, tests read the pipe's and the run folder's DACL back. No second account runs on Windows CI: the DACL read-back tests and `m1_pipe_of_another_user_is_refused` stand in for it (phase 14 plan M), and a second-account run there is open.* | `api`, `camilla` | E6, research A.1–A.3 | It1 | Open | Matrix test: rebinding `Host`, form POST, `Origin: null`, `text/plain`, a second OS user (Linux and Windows CI) |
| **M3** | T1.3 | **Host UI XSS.** `vue/no-v-html` set to error; module strings rendered as text; excerpt previews only in the frame. UI `script-src` limited to `/ui/` and `/modules/`, plus `object-src 'none'` and `base-uri 'none'`; Trusted Types in report-only mode. No GET returns the session token *DEC-31 (2026-12-19): the UI CSP is built with these, plus `connect-src 'self'`, `form-action 'none'` and `frame-ancestors 'none'`. `frame-src` is the preview route `<origin>/p/`, never a session's capability, as no response that needs only the cookie may carry it (T1.4; user decision 2026-12-18; revisit for a hosted mode). Only `POST /api/v1/boot` returns the header token; tests check that no GET does, and that no header or body of a UI response carries the capability.* *DEC-32 (2026-12-19): `'wasm-unsafe-eval'` is only in the CSP of the worker's script, `/ui/worker/preview.js`, never on a UI document. The `<img onerror>` test waits for the UI (phase 16).* | `ui/host`, `api` | 01 §6.4, DEC-5, D2 | It1 | Open | Lint; Playwright injection of `<img onerror>`. *DEC-31, DEC-32: `m3_ui_csp_and_frame_ancestors`, `m3_wasm_only_in_the_worker_csp`, `m3_no_get_returns_the_session_token`; the `<img onerror>` test waits for the UI (phase 16)* |
| **M8** | T4.2, T4.3, T5.3 | **Path confinement at read time.** A `SafePath` type: NFC, relative, no `..`, drives, UNC paths, ADS or reserved names, with case-fold checks. LocalFs refuses symlinks and junctions (`O_NOFOLLOW`). *DEC-20 D4, D5 (2026-12-13): every path component is checked on all six store operations and the last opened with `O_NOFOLLOW`; a name the file system resolves to another entry (a case or 8.3 alias) is a collision; refused on-disk names are reported; `.git` is refused in any spelling.* The host executes render-core's copy plan only within the entry directory and the module chain. Aux files: one segment; `.xml`, `.json` or `.txt` only; reserved names refused. *DEC-22 (2026-12-14): the aux-name check also runs at the module host's boundary, reserved names compared after case folding; a `.sitemod` is read with escaping paths, `.git`, device names, case or Unicode twins (folders included), links and special files refused, and at most 4,096 files, 32 MiB per file and 128 MiB in total, counted while reading.* *DEC-25 (2026-12-17): page assembly checks aux names again, and refuses with `E-AUX-CONTENT` an `.xml` aux file a browser could run script from. It reads the file as XML (no DTD, the sanitizer's node cap) and refuses a declaration of the XHTML, SVG or MathML namespace in scope (used or not), a prefix bound to `""`, a processing instruction whose target starts with `xml`, a DOCTYPE, an encoding other than UTF-8 as Chromium sniffs it, a second byte order mark, a `>` inside the XML declaration, and XML that isn't well-formed. More than 32 `xmlns` attributes in start tags is `E-BUDGET`. Open: XLink and XUL attributes; module assets (`module:<path>`) that are `.xml` or `.svg`; the host writing aux files only after `assemble-page` succeeds and `fragments.json` through `SafePath`, and the served `Content-Type` (phase 13); a browser corpus (the CI phase).* *DEC-27 (2026-12-17): an excerpt's `copy` file is a SafePath with no `#` or `%`, and may still be a name the build writes, as a Markdown image may; phase 13's copy plan refuses those names for both, and decides whether only media extensions are copied: a file a browser renders as a document (`.html`, `.htm`, `.xhtml`, `.xml`, or an `.svg` the `svg` profile hasn't cleaned) copied next to a page would run script on the site's origin.* *DEC-30 (2026-12-19): closes the phase 13 items above. Only media are copied (images, video, audio and `pdf`; else `E-MEDIA-TYPE`), so no name the build writes and no `.html`, `.js` or `.xml` file can be a copy, and an `.xml` module asset is refused; every `.svg` the build publishes passes the `svg` profile. Two sources on one case-folded name are `E-MEDIA-COLLISION`. The host checks each copy again (`E-MEDIA-COPY`) and writes every output as a SafePath in one tree that refuses case twins and a file and a folder of one name (`E-OUTPUT-COLLISION`). Aux files and `index.json` are written only after `assemble-page` succeeds, and `fragments.json` in the page folder it returned. GitHub Pages serves `.xml` as `application/xml` with no charset; no byte order mark is added, since `E-AUX-CONTENT` refuses any encoding but UTF-8. `camilla build` reads a plain workspace folder with the store's confinement; `--out` must be empty or marked `.camilla-build` and may not overlap the workspace or the data folder. Still open: XLink and XUL attributes; the browser corpus; Windows junction tests (phase 30).* *DEC-31 (2026-12-19): an upload's name is one `SafePath` segment, not `_`-prefixed and not `.md`, with an extension on the media copy allowlist; a case-fold twin is 409, and an upload never replaces a file.* *DEC-35 (2026-12-25): each `aliases` value is parsed as an entry path before a forward page is written there, and a page of an entry is never replaced by one. Media that move with an entry go through the same path checks and never overwrite a different file.* | `store`, `module-host`, `engine` | R4, R6, M2, E4 | It1 | Open | Traversal corpus, Windows included; a symlinked clone fixture. *DEC-25: `t4_3_xml_aux_files_that_could_run_script_refused`* *DEC-30: `m8_copy_plan_collisions_are_case_folded`, `m8_parent_folder_and_html_media_fail_the_build`, `m8_linked_media_fails_the_build`, `m8_out_may_not_overlap_the_workspace_or_data`* |
| **M6** | T4.4 (T4.5, T8.3, T8.7) | **Sanitizer profiles.** One sanitizer with profiles applied at ingestion (05 S6): `module` (manifest custom elements; *DEC-20 D8: valid HTML custom element names only, the eight reserved names refused at install*); `excerpt` (no custom elements, `svg`, `math`, forms, `id`/`name` or `data-*`; media only from copies; http(s) and mailto links only); `svg` (uploads; captured SVG refused). Reserved runtime vocabulary (`data-tx-*`, `data-ann*`, `data-requires-js`, `data-field`, classes `tx`, `ann-*`, `math`) is stripped by `excerpt` and `svg`; the final pass asserts policy. Pre-3P: host markup moves to placeholders and `module` strips the vocabulary too. *DEC-26 (2026-12-17): built in render-core (ARCHITECTURE_NOTES DEC-26). No profile allows MathML or `style`; a disallowed HTML element is unwrapped (`form`, `select` and `option` too), as are SVG `a` and `switch`, and any other disallowed SVG or MathML element goes with its contents; every profile refuses `//` and root-relative URLs; `<a rel>` loses `opener`. `sanitize` keeps the first of duplicate ids, which `assert_policy` refuses; `assert_policy` also refuses markup that changes when written out and read back. html5ever's `annotation-xml` breakout is a known difference (T4.4).* *DEC-30 (2026-12-19): `editor.sanitize-svg` exposes the `svg` profile; the build applies it to every `.svg` it publishes, and phase 14 to uploads.* *DEC-31 (2026-12-19): uploads pass `editor.sanitize-svg`, and the sanitized text is stored; a file it can't read is refused with `E-SVG`.* | `render-core`, harness | SEC5, EX4, A5, P5e | It1; Pre-3P | **Adopted** (01 §3.1–3.2); verification open | Gadget corpus; idempotence; a DOMParser reparse differential in three engines. *DEC-26: the corpus (166 gadgets) and the idempotence property run in CI; the differential runs locally until phase 30* *DEC-30: `m6_published_svg_is_cleaned`* |
| **M14** | T4.1 (T11.2) | **Wasmtime posture.** Cranelift only (no Winch); a supported LTS line; a daily RustSec gate; a release within 7 days of an advisory; no unused proposals; a `.cwasm` built under a different `Config` (compatibility hash) or wasmtime version is never loaded (DEC-16, S15). *DEC-22 (2026-12-14): wasmtime 48.0.11, then 48.0.12 (DEC-31), the 48 LTS line; a test requires every wasm feature flag to be enabled on purpose, core Wasm 2.0, or listed as unused and off; `max_wasm_stack` is explicit; test-only constructors exist only behind module-host's `test-support` feature; a component from another engine is refused. The daily RustSec gate stays in phase 30 for now (open).* *DEC-31 (2026-12-19): wasmtime =48.0.12, with cranelift 0.135.12 and pulley 48.0.12, for RUSTSEC-2026-0691, -0692 and -0693 (asked by the user, 2026-12-18). The features are unchanged. `WASMTIME_VERSION`, and so every cache key, follows, so artifacts made by 48.0.11 are compiled again, never loaded.* | `module-host`, releases | DEC-1, D1, SEC1 | It1 | Open | CI gate; a `Config` assertion test, which also checks that a `.cwasm` with a different compatibility hash is rejected |
| **M13** | T6.1, T5.4 | **Permission step-down.** After setup, remove Administration, Workflows and Pages (removal is immediate, needs no approval and applies to the token already in use; spike S02, DEC-18); request them again through J7 for template upgrades, domain or settings changes, then drop them again | setup, `doctor`, `ui/host` | DEC-2, DEC-3, R5, D14 | It1 | **Adopted** (02 J1.5.9, J7; 03 Design 27) | `doctor` flags elevated permissions; publish end-to-end test with the reduced set |
| **M10** | T6.3 | **Auto-merge head guard.** Send `expectedHeadOid` (on `enablePullRequestAutoMerge` and `mergePullRequest` on github.com) on every enable, including after each force-push; test that a mismatched head is refused (github.com answers a GraphQL `UNPROCESSABLE` error, spike S06, DEC-18) | `github` | P3, DEC-13, D12 | It1 | **Adopted** (02 §2.4, §4.7) | Mock GitHub: a concurrent push and a same-named fork PR |
| **M15** | T7.1 (T7.2, T7.8) | **Actions deltas.** A **workflow lockfile** (`.github/workflows/actions.lock`) shipped with each template, plus the "Require lockfile" policy, because SHA pins give immutability but not provenance and `sha_pinning_required` only checks that the ref is a 40-character SHA. GitHub's lockfile adds provenance, though GitHub notes that locking does not determine whether a dependency is safe. The digest-pinned Playwright image instead of `actions/cache`. (The earlier "deploy refuses non-PR commits" is dropped: the ruleset with no bypass actors already enforces it, 05 B36) *DEC-23 (2026-12-14): the annotation-oracle job pins `actions/setup-python` by SHA (Python 3.11, with an `actions.lock` row) and fails unless Python's Unicode version equals render-core's generated tables.* | templates | P3, R5, DEC-11 | It1 | **Adopted** (02 §4.2, §4.8, §4.9) | zizmor and actionlint clean; a lockfile-stale check in framework CI |
| **M16** | T8.4 | **KaTeX.** Pinned at **0.18.10** (DEC-17; fixes all six KaTeX advisories) with vendored checksums; options `trust: false`, `maxExpand: 1000`, `maxSize: 10`, `strict: "error"`, `throwOnError: false`, `output: "htmlAndMathml"`, `displayMode` per formula, no shared `macros` object; render-core's formula budget on nesting depth and length (`E-MATH-BUDGET`; *DEC-21: 8,192 bytes, 64 levels*); math pre-rendered at build, so no KaTeX script on published pages; upgrades by reviewed diff | `xtask`, `page-runtime`, `render-core` | DEC-7, DEC-17, EX1 | It1 | Open | The advisory macro corpus renders within budget; the S11 nesting corpus is refused by the formula budget |
| **M17** | T8.5 | **Domain.** Require verification before `PUT /pages {cname}`; warn on wildcard DNS; remove DNS records before disabling Pages | setup, `doctor` | G2, DEC-11 | It1 | Open | `doctor` checks DNS and verification |
| **M18** | T9.1 | **Safe fetcher** for excerpts and DOI/URL reference imports. http(s) only; connect to the pinned resolved IP; refuse private, loopback, link-local, CGNAT and metadata ranges (including IPv4-mapped) on every redirect (at most 5); no cookies; size and DOM caps | `excerpts` | EX2, EX3, EX5, B4 | It1 | Open | SSRF suite (rebinding DNS, `0x7f000001`, `[::ffff:127.0.0.1]`); bomb fixtures |
| **M20** | T11.1 (T11.2) | **Updates.** The security-release check on by default: one unauthenticated GET a day, no telemetry (adopted, 02 §5.4). v1 ships attested `.deb`/`.rpm` files; signed repositories and winget later (05 B22); auto-update later verifies the attestation | `camilla`, release CI | E6 | It1; Later | **Adopted** (check); Later (repos, updater) | Banner test; `gh attestation verify` smoke test |
| **M11** | T12.3 (T4.8, T7.8, T12.4) | **Module identity and JS policy.** Now: `core.*` reserved for built-ins served from the binary; sha256 re-checked at every load; lock changes need confirmation showing hash and source. *DEC-22 (2026-12-14): the package is stored unchanged and re-hashed at every load; the start-up scan skips any package that claims `core.*`.* *DEC-31 (2026-12-19): module install and delete write audit records that name the package's sha256 as well as its id and version (T1.5).* *DEC-32 (2026-12-19): install refuses a renderer it can't transpile, an import outside `site:module/` and a core name jco would write into the glue unsafely (`E-MODULE-TRANSPILE`). The editor makes the glue in memory from the hash-checked package.* Pre-3P: 02 §5.6 (attestations, capability diffs, vetting), plus module probes run in a separate browser context from the baseline, and a policy for third-party **libraries** on the site: vetted only, sandboxed iframes, or none (SEC2) | `module-host`, harness | SEC1–SEC3, SEC5, D8 | It1; Pre-3P | Open | A tampered file is refused; a probe can't alter baseline results. *DEC-32: `m11_core_names_must_be_quotable`, `m4_imports_outside_site_module_are_refused`, `d_untranspilable_renderer_is_e_module_transpile`* |
| **M19** | T10.1 | (Iteration 2, DEC-15.) **Least-privilege extension.** `activeTab` and `scripting`; host permission for `http://127.0.0.1/*` only; no `externally_connectable`; the token only in the service worker; code-confirmed, revocable pairing; captures go to an inbox; MFA on store accounts. **PROPOSAL:** native messaging (`allowed_origins` pins the ID, so there is no HTTP ingress) | extension, `api` | EX5, EX6 | Later | Open | Manifest lint; a hostile page can't message the extension |
| **M9** | T4.6 (now Low) | **Host budgets, reduced by D1.** render-core's loops run under the epoch deadline and `StoreLimits`, so no in-code deadline is needed. What remains: depth and annotation caps per entry (`E-BUDGET`), a per-call cap on bytes returned to the guest, and a per-build time limit. A memory limiter records when the cap is hit, so the host reports `E-BUDGET-MEMORY` (DEC-16, S04). *DEC-22 (2026-12-14): 64 MiB returned to a module per top-level call (`E-BUDGET-RETURN`); 300 s per build (`E-BUDGET-BUILD`), waiting for another call included; 100 diagnostics reported and 100 returned per module call; at most 32 instances, 2 memories and 8 tables per Store; a 100 ms deadline for render-core's bookkeeping around a module frame; call-pool workers sized for a full chain; render-core fails closed after a failed replay. The 16 MiB output cap comes with page assembly (phase 12) and a cap on kept deltas with phase 08.* *DEC-23 (2026-12-14): entry caps: source ≤ 4 MiB, ≤ 1,000 annotations and ≤ 1,000 anchors, block and inline nesting ≤ 32 (`E-BUDGET`); the envelope is read before the size check, so the publish view still fails closed on an oversized entry (M12(a)), and the editor calls refuse it unread. At most 256 kept deltas or 32 MiB (`E-SNAPSHOT`). Every top-level module call runs on the call pool; a full queue is refused at once (`E-HOST-BUSY` at install), and a pool worker never waits for a busy host. The model and block-anchor checks are linear. Open: a cap on inline elements per entry, since dense markup near 4 MiB ends in `E-BUDGET-MEMORY` at `snapshot.load` (follow-up).* *DEC-24 (2026-12-14): source ≤ 1 MiB, not 4, and no element cap: at 4 MiB the Markdown parser's first pass and the per-line structures could exhaust the memory budget before any element was counted. At the cap, prose and every dense pattern measured in the budget corpus fit every editor call, Save included (at most 179 MiB at `snapshot.load`), and a dense entry over the cap leaves the site loadable, its calls `E-BUDGET`; the publish view fails closed on it (M12(a)). Known limit: annotations overlapping dense markup can still exhaust memory in one editor call, a contained trap.* *DEC-24 follow-up (2026-12-14): the known limit is closed. Model items share one list of annotation IDs per cover set, and `parse-entry` stops writing a model at 16 MiB (`E-MODEL`). render-core enforces the 16 MiB `main` cap on an entry's article as it writes it, ahead of page assembly (phase 12): `render-preview`'s `main`, and `content.annotated`'s parts together, are `E-BUDGET` past it. The budget corpus ends 4 to 1,000 nested annotations over dense markup at the cap in a result, never a trap.* *DEC-24 follow-up (2026-12-15): a body whose tables could hold more than 262,144 (2^18) cells is `E-BUDGET`, counted by a linear pre-scan before it is parsed, since padded tables cost cells, not bytes (six of 49 KiB exhausted memory at `snapshot.load`, so the site couldn't load).* *DEC-25 (2026-12-17): page assembly refuses an assembled page or aux file over 16 MiB (`E-BUDGET`), and the page part keeps the sanitizer's 16 MiB cap. `build.fragments(id)` makes one entry's `fragments.json` per call, so its cost is bounded by one entry, though one entry with about 15 overlapping anchors over 1 MiB of raw HTML still takes more than 10 s. No tighter cap was added for page parts, and none on the number of slot items. Open (phase 13): the deadline for `build.*` calls, and the module host's caps on `main`, each aux file and their count at the render boundary.* *DEC-26 (2026-12-17): the sanitizer refuses (`E-BUDGET`, no output) more than 16 MiB in or out, nesting past 128, 500,000 nodes with each attribute counted, 1,000 attributes on a tag, attribute names over 256 bytes and 256 `xmlns` in an SVG file, counted by a linear pre-scan before parsing (worst measured: 114 MiB, 4.1 s). DEC-27: more than 250 references per entry, `refs` value or bibliography, 500 citations per body or `content.markdown` call, 100 per group, or 1 MiB of `refs` is `E-BUDGET` before the CSL engine runs; the publish view fails closed on it. DEC-28: copies are cached for one top-level call, a page's body embeds analyse each source once per call while the cache has room; `fragments.json` is `E-BUDGET` past 16 MiB; there is no embed cap, since the page's 16 MiB bounds the work (16 whole-source anchors of dense raw HTML take 3.4 s and fail closed at the default deadline).* *DEC-30 (2026-12-19): closes DEC-25's phase 13 items. At the render boundary, `main` and each aux file ≤ 16 MiB, ≤ 64 aux files and ≤ 64 MiB per output (`E-BUDGET` naming the module and the instance; render-core never sees the output). Each `build.*` call gets 10 s inside the build's 300 s (`E-BUDGET-DEADLINE` naming the call and the entry), so the slow page part and the entry with about 15 anchors fail by name. `index.json` is `E-BUDGET` past 16 MiB. The build never reads a `_source/` file of 100 MiB or more, and `media-meta` bounds every container. Open: the snapshot load runs under its own 10 s deadline, outside the build's per-call accounting; `_source/` files under 100 MiB are read whole, with no total cap.* *DEC-32 (2026-12-19): the preview worker enforces the same budget: its module's deadline per render, 10 s per snapshot load and replayed delta, 2 s per live delta, 60 s to compile, 256 MiB per memory after each call, and a respawn backoff of 250 ms to 8 s (T3.6). A core module with a memory it doesn't export is refused at install, so every memory can be measured.* | `render-core`, `module-host` | SEC5, D1 | It1 | Reduced | The quadratic corpus is interrupted by the deadline or returns `E-BUDGET`. *DEC-30: `m9_output_main_over_cap_refused`, `m9_output_aux_caps_refused`, `m9_build_call_stops_at_its_own_deadline`, `m9_oversized_files_are_never_read`* *DEC-32: `t3_6_runaway_render_respawns`, `t3_6_memory_over_budget`, `m9_a_memory_must_be_exported_to_be_measured`* |

### 4.1 Cheap now, expensive to retrofit

Build these in iteration 1 even where the current risk is Low:

- The separate sanitizer profiles and reserved vocabulary (M6, adopted).
- `SafePath` (M8).
- Depth and annotation caps (M9, reduced).
- Serializable `editor-api` messages and instance-scoped `services` (M5).
- The MessageChannel preview protocol (M4).
- The `core.*` reservation and per-load hashes (M11).
- The audit log (T1.5) and 0700 directories (T5.5). The header secret on GETs (T1.4) is adopted. *DEC-31 (2026-12-19): both built in phase 14, the audit log as one create-only object per event; its publish, setup and permission events come with those phases.*

The import-list capabilities (01 §4.2) are already the right hook for SEC1.

### 4.2 Low risks accepted

- **T1.5, T2.4, T4.8, T5.5, T13.2:** fixed anyway by the cheap items in §4.1.
- **T1.4, T4.5, T4.6, T4.7, T8.3, T11.2:** lowered by controls DEC-14 put into 01/02; their remaining actions are verification (M6, M9, M12).
- **T6.9:** handled by the one-ref push and the publish view; M12 adds the test.
- **T1.6, T3.3–T3.6, T8.7, T9.2, T10.2–T10.4, T12.4, T14.2:** fixed as side effects of M1, M4, M6, M11, M18 and M19.
- **T6.6, T7.2–T7.7, T9.3:** already handled by 02's controls.
- **T2.1, T2.3, T7.8:** modules are author-written (SEC5); fixed before third-party modules.
- **T4.9, T5.6, T11.3:** the attacker would already hold the author's account; disk use is bounded.
- **T1.7, T6.7, T6.8, T8.6, T8.8, T9.4:** bounded impact, covered by validation, review or git history.

## 5. Assumptions, residual risks and conflicts

### 5.1 Assumptions

1. The author's OS account, browser and extensions are trusted. An extension with access to 127.0.0.1 can drive the editor, so a **dedicated browser profile** is recommended.
2. The GitHub, registrar and extension-store accounts use phishing-resistant MFA.
3. The repo is public (Pages on a free plan).
4. GitHub's infrastructure and GitHub-owned actions are trusted.
5. **External content is hostile from day one** (EX4). SEC5 relaxes the threat from modules, not from content.
6. LNA and SameSite are bonuses, not controls.
7. Drafts and discarded saves exist only on the author's machine (D9, D13); their protection is the machine's (T5.5), and their backup is the author's.

### 5.2 Residual risks to accept explicitly

- **RR1:** same-user malware can steal tokens and drive the editor (T5.4); a stolen token can still publish through the PR path (T6.1). Only the blast radius is limited (M13, adopted).
- **RR2 (accepted by the user, DEC-14 D11):** **Save makes content public at once**, before checks pass. Discard can't erase it: PR refs persist, and purging them needs GitHub Support. Reduced by drafts staying local (D9), the local pre-flight checks and the Save dialog notice. The alternative, a private repo, needs a paid plan for Pages.
- **RR3:** wasmtime zero-days. Patch speed (M14) is the main defense.
- **RR4:** `verify.mjs` (02 §3.3) proves that `site/` matches `build.json`, which the editor also writes. That is consistency, not authenticity. There is no CI rebuild check in iteration 1 (DEC-14 D18); a later rebuild check would close the gap only for sites that use built-in modules alone.
- **RR5:** Pages can't send security headers, so the site has no `frame-ancestors` or CSP reporting.
- **RR6:** until the Pre-3P parts of M5, M6 and M11 ship, module JS has full privileges and module output may carry runtime vocabulary. **Install no third-party modules until then** (SEC2).
- **RR7:** excerpts, including paywalled ones (EX5), go into a public repo. That is a copyright decision.
- **RR8:** a hijacked store account can ship a malicious extension, bounded only by its permissions (M19).

### 5.3 Hosted editor (SEC4): where risks differ

- **Authentication:** real web auth (OIDC, MFA); the preview needs its own sandbox domain. *DEC-31 (2026-12-19): in local mode the per-session `/p/` capability is the preview's only access control, so the UI CSP names `<origin>/p/` instead of it; a hosted mode replaces it with server-side access control and revisits that choice (M3, M4).*
- **SSRF** reaches cloud metadata: M18 plus an egress proxy are mandatory.
- **Modules** from other tenants are malicious (SEC1): wasm escapes become cross-tenant, isolation is per tenant (process or microVM), and resource exhaustion (T4.6) becomes a cross-tenant DoS, Medium or worse even under epoch deadlines.
- **`.cwasm` from S3** is unsafe deserialization (T4.9 becomes High): sign or recompile.
- **GitHub credentials** for many users: KMS, installation tokens, the app key in an HSM.
- **Drafts** live in a shared object store instead of one machine (D9 assumes a single owner).
- **E2:** RBAC and tenant-prefixed storage keys.

### 5.4 Conflicts

All three conflicts of the first draft are resolved by DEC-14:

- **R3:** drafts are never committed (D9; R3 amended to published content).
- **R7:** the editor warns about location/camera metadata and offers a lossless strip (D10; R7 amended).
- **DEC-13:** failed saves visible in the PR are accepted, with local pre-flight checks (D11; RR2).

**Findings against 01 and 02**, status after the resolution pass:

| Finding | Status |
|---|---|
| cookie-only GET/SSE (T1.4) | fixed: session header on every request; long-polling (01 §6.3–6.4) |
| `data-*` allowed through the sanitizer (T4.5) | fixed for excerpts and SVG (01 §3.1); modules Pre-3P (M6) |
| no host budget (T4.6) | fixed by D1: render-core under wasmtime limits; caps remain (M9) |
| no `CSP: sandbox` on `/p/` (T3.2) | open (M4) |
| posting to `"*"` (T3.1) | open (M4) |
| SHA pins without a workflow lockfile (T7.1) | fixed: `actions.lock` + "Require lockfile" (02 §4.8) |
| draft entries in the composed tree (T6.4) | fixed: publish view (02 §2.3) |
| update notice opt-in (T11.2) | fixed: security check on by default (02 §5.4) |

### 5.5 Iteration 2: composite modules (D4)

| ID | STRIDE | Scenario | Assets | L | I | R | Existing | Gap → action |
|---|---|---|---|---|---|---|---|---|
| T4.10 | T | `org-write` used out of scope (01 §10) | A3 | 1 | 2 | L | Re-validated server-side (`PATCH /org`) | Accept; re-rate when composites are built |

Also to revisit then: site-unique annotation IDs or per-member DOM prefixes (01 §10), since duplicate IDs across stitched entries would break focus scripts.

## Sources

- Inputs: REQUIREMENTS.md, ARCHITECTURE_NOTES.md (DEC-1 to DEC-14), design/01, design/02, design/03, design/05-simplifications.md, design/06-fact-check.md, design/annotation-syntax.md, research/localhost-security.md, wasm-modules.md, module-editor-ui.md.
- LNA:
  - Chrome: https://developer.chrome.com/docs/modern-web-guidance/guides/security/local-network-access and https://groups.google.com/a/chromium.org/g/blink-dev/c/Zl3P6NHhMBw
  - Firefox: https://support.mozilla.org/en-US/kb/control-personal-device-local-network-permissions-firefox
  - WebKit: https://bugs.webkit.org/show_bug.cgi?id=250607
- Wasmtime:
  - https://docs.wasmtime.dev/security.html
  - https://bytecodealliance.org/articles/wasmtime-security-advisories
  - https://bytecodealliance.org/articles/wasmtime-lts
  - https://thehackernews.com/2026/10/two-critical-wasmtime-flaws-could-let.html
  - https://docs.rs/wasmtime/latest/wasmtime/struct.Config.html (epochs affect only running wasm)
- Actions:
  - https://docs.github.com/en/actions/reference/security/secure-use
  - https://github.blog/changelog/2025-08-15-github-actions-policy-now-supports-blocking-and-sha-pinning-actions/
  - https://github.blog/changelog/2026-10-28-github-actions-workflow-lockfiles-are-generally-available
  - https://thehackernews.com/2026/11/hackers-found-way-around-github-sha.html
  - https://github.blog/changelog/2026-11-02-pull_request_target-blocked-by-default-december-2
  - https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/enabling-features-for-your-repository/managing-github-actions-settings-for-a-repository
  - https://docs.github.com/en/pull-requests/how-tos/merge-and-close-pull-requests/troubleshooting-required-status-checks
  - https://docs.github.com/en/pages/getting-started-with-github-pages/using-custom-workflows-with-github-pages
- GitHub:
  - https://docs.github.com/en/graphql/reference/pulls (`expectedHeadOid` on `EnablePullRequestAutoMergeInput` and `MergePullRequestInput`; 05 B2, 06 #5)
  - https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/removing-sensitive-data-from-a-repository
  - https://docs.github.com/en/pages/configuring-a-custom-domain-for-your-github-pages-site/verifying-your-custom-domain-for-github-pages
  - https://docs.github.com/en/apps/sharing-github-apps/registering-a-github-app-from-a-manifest
  - https://docs.github.com/en/apps/maintaining-github-apps/modifying-a-github-app-registration
- Content:
  - KaTeX https://advisories.gitlab.com/npm/katex/CVE-2024-28244/ and https://nvd.nist.gov/vuln/detail/CVE-2024-28243
  - ammonia https://rustsec.org/advisories/RUSTSEC-2025-0071
  - comrak https://securitylab.github.com/advisories/GHSL-2023-047_GHSL-2023-049_comrak
  - MDN `frame-ancestors` https://developer.mozilla.org/en-US/docs/Web/HTTP/Headers/Content-Security-Policy/frame-ancestors
  - Trusted Types https://developer.mozilla.org/docs/Web/API/Trusted_Types_API
- Platform: https://learn.microsoft.com/windows/win32/ipc/named-pipe-security-and-access-rights · https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging
- Supply chain:
  - https://techcrunch.com/2024/12/27/cyberhaven-says-it-was-hacked-to-publish-a-malicious-update-to-its-chrome-extension
  - https://blog.rust-lang.org/2025/09/24/crates.io-malicious-crates-fasterlog-and-asyncprintln
  - https://github.blog/security/supply-chain-security/strengthening-supply-chain-security-preparing-for-the-next-malware-campaign/
  - https://pnpm.io/supply-chain-security

## Revision 2026-12-11: fact-check corrections

- T6.3, M10, §5.4: `expectedHeadOid` exists on `EnablePullRequestAutoMergeInput` on github.com; spike/unverified framing removed, M10 is now a normal test. T6.3 stays M (1x3), so the counts (5 High / 32 Medium / 39 Low) and the top-10 list are unchanged; the "Findings against 02" bullet was removed.
- T7.1, M15: "defeated" softened: SHA pins give immutability, not provenance; incidents are from an industry report; the lockfile (`.github/workflows/actions.lock`, GA 2026-10-28) adds provenance; recommendation kept.
- §1 LNA and Sources: WebKit bug 250607 (NEW) cited instead of 295048; navigations point marked unverified.
- M21: pnpm allowlist named `allowBuilds`.
- T4.6: comrak CVE marked unverified.

## Revision 2026-12-11 (resolution pass)

Applies DEC-14 and 05 Part B.

- **Counts:** 5 High / 32 Medium / 39 Low → **3 High / 29 Medium / 44 Low** (76 threats). Re-rated: T6.4 H→M (drafts resolved by D9; failed saves accepted as RR2, D11); T6.5 H→M (D10); T4.5 M→L (sanitizer profiles, same-origin runtime, no `data-check-exempt`); T4.6 M→L (render-core under wasmtime limits, D1); T4.7 M→L (D9); T8.3 M→L (`svg` profile); T11.2 M→L (update check on by default). T4.10 moved to §5.5 (composites, D4). T6.9 added (local-only data pushed). T4.5 gains a `[M]` future rating.
- **Ranking rule** made explicit (score, impact, bracketed rating, ID) and the top 10 recomputed in that order (05 B36). Top 5: T3.2, T5.1, T12.2, T2.2, T3.1.
- **§4:** Status column added. Adopted by DEC-14: M12 (D9–D11), M13 (D14), M10 (05 B2), M15 (lockfile, image; the deploy-side check dropped per 05 B36), M20 (update check; repos later per B22), M6 (profiles at ingestion; verification open). M9 reduced by D1. M7's URL part adopted (B9). Rows reordered by priority.
- **Boundaries:** TB1 long-polling with the session header on every request (05 S9, B23); TB4 render-core.wasm under the same limits; TB6 step-down and publish view; TB7 lockfile and digest-pinned image; TB8 page-relative URLs. Pre-flight frames added to TB3 (T3.2, T3.5).
- **§5:** all three conflicts resolved (R3, R7, DEC-13); findings table updated; RR2 accepted; RR4 notes D18; RR6 includes M6 Pre-3P; assumption 7 (drafts are local) added; Sources: the GHES 3.7 link replaced by the github.com reference (05 B2).

## Revision 2026-12-11 (DEC-15)

- External excerpts (EX1–EX6) deferred to iteration 2: T8.7, T9.3, T9.4, T14.2 and T10.1–T10.4 (extension) tagged Iteration 2, TB9 and TB10 headers updated, M19 marked. T9.1/T9.2 stay (reference import shares the safe fetcher).
- No rating changed. Counts recomputed: **3 High / 28 Medium / 37 Low** (68 in iteration 1, 8 in iteration 2); 23 Medium at score 3; top 10 unchanged.

## Revision 2026-12-12 (DEC-16)

- Phase 01 spike results applied. T4.6: the comrak CVE is not in the RustSec database, pulldown-cmark is chosen and its DoS advisories don't apply, and the §1.8 math scan is linear (S13). T4.9: deserialization risk confirmed; cache key and atomic writes (S15). M14: `.cwasm` compatibility check added to the posture and its test (S15). M9: memory limiter reports `E-BUDGET-MEMORY` (S04).
- No rating changed; counts unchanged.

## Revision 2026-12-12 (DEC-17)

- Phase 02 spike results applied (S11). T8.4 adds deep formula nesting, which `maxExpand` doesn't cover. M16 pins KaTeX 0.18.10 with the full option set, adds render-core's formula budget (`E-MATH-BUDGET`) and records that math is pre-rendered at build time; its verification adds the S11 nesting corpus.
- No rating changed; counts unchanged.

## Revision 2026-12-12 (DEC-18)

- Phase 03 spike results applied. T6.1 and M13: Repository creation is no longer requested, because the user creates new repos on github.com (S01); a permission step-down applies at once to the token in use (S02). M2: redaction covers profile fields and signed artifact-redirect URLs (S02, S07). M10: github.com refuses a mismatched head with `UNPROCESSABLE` (S06). Dropping `required_signatures` (S16) changes no threat: no action relied on it, and GitHub signs API-made commits for any token holder.
- No rating changed; counts unchanged.

## Revision 2026-12-13 (DEC-19)

- Phase 04 spike results applied. T6.5 and M12(b): the lossless strip is field-level and works in JPEG, PNG, WebP and HEIC, and M12's verification covers all four formats (S12). M4: pre-flight build pages get `crossorigin` on scripts and the capability origin in their meta CSP, on that route only (S08); a 🔒 review covers it in phases 14, 15 and 25. M12(d): the pre-flight runner pauses while its tab is hidden (S08).
- No rating changed; counts unchanged.

## Revision 2026-12-13 (DEC-20)

- Phase 05 doc review and PR proposals applied (DEC-20 D4, D5, D8). M8: links are checked on every path component in all six store operations, file-system aliases count as collisions, refused on-disk names are reported, and `.git` is refused in any spelling. M6: the `module` profile's custom elements must be valid, unreserved HTML custom element names.
- No rating changed; counts unchanged.

## Revision 2026-12-13 (DEC-21)

- Phase 06 decisions applied (DEC-21). M12: the publish view fails closed on E-ENV and E-HEADER-TYPE and carries media only from a published entry's own directory. M16: the formula budget's limits, 8,192 bytes and 64 levels.
- No rating changed; counts unchanged.

## Revision 2026-12-14 (DEC-22)

- Phase 07 decisions applied (DEC-22). M8: aux names at the host boundary and strict package reading. M9: the per-call, per-build and per-Store limit values, the bookkeeping deadline and fail-closed recovery; the output and delta caps deferred. M11: packages stored unchanged and re-hashed at every load. M14: wasmtime 48 LTS, every feature flag classified, explicit stack size, test-only constructors behind a feature; the RustSec gate's timing left open.
- No rating changed; counts unchanged.

## Revision 2026-12-14 (DEC-23)

- Phase 08 decisions applied (DEC-23). M9: the entry caps and their order with the envelope, the kept-delta cap, the call pool and `E-HOST-BUSY`; the inline-element cap left open. T4.6: the property test and the fuzz target. M15: the oracle's pinned Python. M21: `fuzz/` outside `cargo deny` until phase 30.
- No rating changed; counts unchanged.

## Revision 2026-12-14 (DEC-24)

- Phase 08 follow-up applied (DEC-24). M9: the entry source cap is 1 MiB, closing the gap DEC-23 left open; no element cap. Save reads models without buffering. M12(a): the publish view fails closed on `E-BUDGET` of a published entry. The known limit (overlapping annotations over dense markup) is recorded in DEC-24.
- No rating changed; counts unchanged.

## Revision 2026-12-14 (DEC-24 follow-up)

- DEC-24's known limit closed, as the user chose. M9: model items share their cover lists; `parse-entry` stops writing a model at 16 MiB; the 16 MiB `main` cap is enforced on an entry's article in render-core, ahead of phase 12.
- No rating changed; counts unchanged.

## Revision 2026-12-15 (DEC-24 follow-up, tables)

- M9: the table-cell cap, 262,144 per body (`E-BUDGET`), checked before the body is parsed; found by the security review of the cover-sharing follow-up.
- No rating changed; counts unchanged.

## Revision 2026-12-17 (DEC-25)

- Phase 12 decisions applied (DEC-25). T4.3 and M8: `.xml` aux files a browser could run script from are refused at page assembly (`E-AUX-CONTENT`). M7: one CSP string on every page; items that need JavaScript are hidden when it is off. M9: the 16 MiB cap on pages and aux files is enforced, and `build.fragments` is bounded by one entry.
- No rating changed; counts unchanged.

## Revision 2026-12-17 (DEC-26 to DEC-28)

- Phase 09, 10 and 11 decisions applied (DEC-26, DEC-27, DEC-28), folded after DEC-25. T4.4 and M6: the sanitizer as built, its tests, and html5ever's `annotation-xml` breakout as a known difference. T4.5: the citation pop-up's vocabulary isn't reserved; raw HTML in copies is sanitized. T4.7 and M12: drafts stay out of copies, `fragments.json` and build warnings; excerpt copies are carried. T8.3: SVG files read as XML. T8.6, T8.7: stored excerpts render, never hotlinked, without `id` or `name`. M8: excerpt copy names wait for phase 13. M9: sanitizer, citation and transclusion budgets. M21: html5ever, roxmltree, Hayagriva and sha2.
- No rating changed; counts unchanged.

## Revision 2026-12-17 (DEC-29)

The binary and its names are `camilla`, not `site-editor` (DEC-29, asked by the user): T6.9's local refs are `refs/camilla/discarded/*`, and M1 and M20 name the `camilla` crate.

## Revision 2026-12-19 (DEC-30)

- Phase 13 decisions applied (DEC-30). M6 and T8.3: the build cleans every `.svg` it publishes. M8: only media are copied; collisions; the host's copy check and output tree; aux files after assembly; `.xml` without a byte order mark; `camilla build --out`. M9: output caps at the render boundary, 10 s per build call, unread large files. M12: copies' pictures point at the source page; `media-meta` and the strip. M21: imagesize and sha1.
- No rating changed; counts unchanged.

## Revision 2026-12-19 (DEC-31)

- Phase 14 decisions applied (DEC-31). M1: exact Host, `Sec-Fetch-Site` per route, `application/octet-stream` on the two upload routes, the instance in `<data>/run/`, the tests. M2: the redacting log and panic hook, process hardening, runs as root or administrator. M3: the UI CSP as built; `frame-src` is `<origin>/p/` (user decision 1). M4: the capability route as built. M6, M8, M12: uploads. M11: audit records name the package sha256. M14, M21: the service's crates and wasmtime 48.0.12. T1.2, T1.4, T1.5, T3.3, T5.5, T13.2: updated to match, with T5.5's accepted residuals. §4.1 and §5.3: notes.
- No rating changed; counts unchanged.

## Revision 2026-12-19 (DEC-32)

- Phase 15 decisions applied (DEC-32). M3: `'wasm-unsafe-eval'` only on the worker's script. M4: the frame CSP as built, schema checks, cancelled links, and what Playwright covers. M9: the worker's budget. M11: transpile refusals at install. M21: the `ui/` packages, containers and `js-component-bindgen`.
- No rating changed; counts unchanged.

## Revision 2026-12-24 (DEC-34)

- M7: what the light/dark script on published pages may read and write.

## Revision 2026-12-25 (DEC-35)

- T6.9 and M12: the drafts folder, deleted entries, remembered addresses, and commits composed from the entries the author named.
- M7, M8: forward pages and media that move with their entry.
- M4: the preview serves the media in a draft's folder.
- No rating changed; counts unchanged.

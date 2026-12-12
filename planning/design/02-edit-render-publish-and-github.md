# 02 · Edit → render → publish, user journeys, GitHub storage and CI/CD

Status: design draft for review, 2026-12-11. This doc builds on `01-system-architecture.md` (01) and stays within its interfaces (01 §8). **PROPOSAL** marks my own ideas; **CONFLICT** marks a tension with a requirement, a decision or 01. GitHub facts were checked against docs.github.com in December 2026 (see Sources).

**Working defaults.** 01's open questions are still with the user, so this doc assumes 01's proposals. In particular, Q6 is a per-user module install with only a lockfile in the repo. CI therefore can't rebuild a site that uses user modules, and verifies integrity instead (§3.3).

**Key decisions**
1. **One open save per site.** A re-save appends a commit to the same `save/*` branch (DEC-13).
2. **Squash-only merges into a protected `main`.** Auto-merge is enabled when the PR is opened. One stable required check, `site-checks`, comes from GitHub Actions.
3. **The tree is composed in memory:** `_source/` from the workspace, `site/` and `.site/` from the build, all other paths from the base commit (R3, R4, R6).
4. **Playwright** checks Chromium, Firefox and WebKit (P8). It is vendored into the repo as an editor-owned, versioned file.
5. **Deploys are convergent.** Each deploy publishes all of `site/`, so the next deploy heals a failed one (DEC-11).

---

## 1. User journeys

These steps describe behaviour only. The screens are Figma requests 9 and 10 (G6).

### J1 · First run (R1, R2, R5, DEC-2, DEC-3, DEC-11)

1. **Install and launch** the signed installer (§5.3). `site-editor open` binds `127.0.0.1:0` and opens the boot page (01 §6.4). Setup is a resumable state machine (`state/setup.json`). Each step reads GitHub's current state and applies only what is missing.
2. **Register the GitHub App (DEC-3).** The UI lists each permission with its reason. A page then auto-POSTs `manifest` + `state` to `https://github.com/settings/apps/new?state=…`. The manifest:
   - `name: site-editor-<login>-<rand4>`, `public: false`
   - `redirect_url` on this session's port
   - `callback_urls: ["http://127.0.0.1/api/v1/oauth/callback"]`
   - inactive webhook
   - permissions: metadata read; contents, pull requests, workflows, administration, pages and repository creation write; checks and statuses read; **PROPOSAL:** actions read (§4.5)

   On return, the editor checks `state` and calls `POST /app-manifests/{code}/conversions`, within one hour of starting. `client_id`/`client_secret` go to the keychain; `pem` and `webhook_secret` are zeroized (DEC-3). **Spike:** does GitHub accept a loopback `redirect_url`? If not, the user pastes the code manually.
3. **Sign in (DEC-2):** web flow with `state` and PKCE `S256` to loopback. The refresh token goes to the keychain; the access token stays in memory. `GET /user` confirms the connection (R2).
4. **Repo (R2).**
   - **Existing:** the user installs the app on the repo at `github.com/apps/<slug>/installations/new`. **PROPOSAL:** no `setup_url`, since its port would be stale; the editor polls `GET /user/installations/{id}/repositories`. The repo must be empty, be an earlier editor site (`.site/build.json`), or have no conflicting paths and the user's confirmation.
   - **New:** a name and visibility (public by default). Choosing private triggers a warning: Pages needs a paid plan, attestations need Enterprise Cloud, push protection needs Secret Protection. Install the app, then `POST /user/repos` with the app user token; GitHub states that an app gets access to repos it creates only for the new **Repository creation** permission (`repository_creation:write`). **Spike, test early (unconfirmed):** can an app user token create a repo on a personal account, and can an installation start with zero repos? Manual fallback: the user creates the repo on github.com (a prefilled `github.com/new` link) and adds it to the installation, then continue as *Existing*.
5. **Bootstrap (R5)**, one progress row per step:
   1. **Commit A**, pushed to `main` before any ruleset exists: `.github/` (workflows, harness, `dependabot.yml`), `.gitattributes`, `README.md`, `_source/_site/config.toml`. Deploy finds no `.site/build.json` and does nothing.
   2. **Repo:** squash merges only, `allow_auto_merge`, `delete_branch_on_merge`, squash title and body from the PR.
   3. **Actions:**
      - only GitHub-owned actions, with `sha_pinning_required` on;
      - read-only default token, and Actions can't approve PRs;
      - fork-PR approval for all external contributors.
   4. **Security:** secret scanning and push protection (default-on for new public personal repos); Dependabot alerts and security updates.
   5. **Pages:** `POST …/pages {build_type: "workflow"}` (DEC-11). The `github-pages` environment is restricted to `main`.
   6. **Ruleset** `site-main` (§4.7).
   7. **Seed (W1):** `_source/index.md` (`core.spa`) and the lock, published by a normal Save (J5). **PROPOSAL:** this first Save is the pipeline's end-to-end test; setup ends when the page is live.
   8. **Custom domain (G2, optional):**
      - Domain verification has no API, so the editor shows the `_github-pages-challenge-<login>` TXT record and links to the profile settings.
      - It shows the DNS records, then calls `PUT /pages {cname}`.
      - It polls `GET /pages/health` and `GET /pages` until the certificate is approved, then sets `https_enforced`.
      - A domain change triggers a full rebuild.

**PROPOSAL (interface to 01 §3.2 step 5):** render-core emits **page-relative URLs** (`../../shared/…`). The same `site/` then works under `https://<login>.github.io/<repo>/` before the domain is live. Only canonical and Open Graph URLs use the configured origin.

### J2 · Building the site from the default SPA (W1, S1, D1–D3)

After setup, the editor opens the root entry in the `core.spa` WYSIWYG editor (hero, layout, footer), and the worker renders the preview (E5). Site settings (title, `lang`, domain, citation style B4) are written to `_source/_site/config.toml`. Saving (J5) replaces the seed page. After that, the user can create entries (J3) and install modules (J4).

### J3 · Creating and editing entries with live preview (E5, DEC-10)

1. **New entry:** choose a module and a path. Paths are lowercase, unique, with no leading `_`. `POST /entries` mints the ULID and writes `_source/<path>.md`.
2. **Edit:** each change goes to the worker as `apply-delta` and renders into the frame; the server is not involved (DEC-10).
3. **Autosave:** a debounced `PUT /entries/{id}` with `If-Match` (§2.1). A 412 (the file changed on disk) asks: mine, theirs, or a text merge.
4. **Media** go next to the entry (R6). Files over 1 MB get a warning (R7 suggestion); files over 100 MB are refused because GitHub rejects them.
5. **Move:** the ID is kept, and dependent anchors are warned about (TR6). Entries that differ from `main` show as **unpublished**.

### J4 · Installing a module (M2, P5, SEC5)

1. **Install** a `.sitemod` (or `module link`). Validation (01 §2.1) shows id, version, parent chain, `requires-js`, imports, header keys, checks and waivers with reasons. The author approves (SEC5). The editor installs, precompiles and transpiles it, and the worker reloads.
2. **Instance:** for contributing or singleton modules (e.g. `core.feed`), the editor offers to create the instance; contributions come only from instances (A5).
3. **Lock:** when an entry first uses the module, `modules.lock` records its id, version and sha256, with parents. The next Save rebuilds the affected pages (§2.2) and carries the module's check probes to CI (§4.4).

### J5 · Save and publish (P2, P3, EX3, DEC-11)

1. **Pre-flight:** `POST /publish` runs an incremental build, validation (any E- diagnostic blocks), policy checks (§2.6) and the excerpt re-check.
2. **EX3 re-check (PROPOSAL):**
   - covers excerpts in the entries this Save changes: parallel, rate-limited per host, 10 s budget, with the rest queued for "check sources";
   - each excerpt comes back *changed* (diff; Update/Keep), *disappeared* (Keep/Remove) or *fetch error*;
   - never blocks; Update edits the entry before the commit.

   **CONFLICT (minor, 01 §5.1):** a `last-checked`/`status` stored in the entry would change the source on every save. Proposal: keep `captured-at` (the "as of" label) in the entry and put check status in local `state/excerpts/`.
3. **Dialog:** changed entries, warnings and excerpt results. `job.progress` then streams build → push → pr → checks (per engine and shard) → merged → deployed → **live**. **PROPOSAL:** "live" means each changed page fetched with `?v=<hash>` returns the built bytes.
4. **After the merge,** the drafts it covers are cleared and GitHub deletes the branch.

### J6 · Failed checks (DEC-13)

1. **Panel:** failing viewports × criteria × engine × page, each marked waivable or not, with the run link (§4.5). The live site is untouched.
2. **Keep editing:** the PR stays open with auto-merge on. Each finding links to its entry (through `.site/build.json`) and its P6 preview preset.
3. **Save again:** a new commit on the same branch. The concurrency group cancels the stale run, and auto-merge completes once the checks pass.
4. **Discard:** closes the PR and deletes the branch. **PROPOSAL:** the entries also revert to their live versions; the pre-discard versions stay in `drafts/trash/` for 30 days (open question 2).
5. **Couldn't complete** (`cancelled` or `timed_out`) is a separate state, not a failure. "Run again" pushes an empty commit (needs only Contents: write).

### J7 · Permissions change (R5)

1. **Detect:** each editor release declares a versioned permission set. The editor compares it with the installation's `permissions` (`GET /user/installations`) and reads `X-Accepted-GitHub-Permissions` on any 403.
2. **Guided path:** a banner says what is missing and why. The user adds it at `github.com/settings/apps/<slug>/permissions`, then accepts it on the installation (until then, installations keep the old permissions). The editor polls, then refreshes the token.
3. **Script path:** `site-editor doctor --permissions` prints and verifies those steps. **PROPOSAL:** `doctor --re-register` reruns the manifest flow with the new set and installs the new app on the repo; the user deletes the old one. No API edits an app's registration (unverified; confirm in spike).
4. **PROPOSAL (DEC-2 mitigation):** drop Administration after setup and ask for it again only for settings, ruleset or template changes (§4.9).

### J8 · Recovery after a crash or restart

1. **Process:** a lock file plus a socket keep one instance; a stale lock is taken over. `LocalFs` writes are atomic, and leftover temp files are deleted.
2. **Drafts:** `drafts/<id>/meta.json` is reconciled with the workspace, and newer snapshots are restored ("recovered N entries"). At most one autosave interval (about 1 s) of typing is lost; an optional OPFS cache could cover it (DEC-13).
3. **Git, jobs, auth:** fetch `origin` and reconcile `main` (§2.4). Unfinished jobs resume from their journal (§2.5). A dead refresh token reruns only sign-in.
4. **New machine:** "Connect existing site" re-registers the app (secrets can't be recovered), clones the repo and installs the locked modules. An open `save/*` PR is offered as "continue the unfinished save", with its `_source/` checked out into the workspace; this is DEC-13's cross-machine store.

---

## 2. Pipeline

### 2.1 Local draft store (DEC-13, E4)

| Store namespace (01 §5.3) | Holds | Written |
|---|---|---|
| `workspace/` | git working tree: `main` plus the author's `_source/` edits | autosave |
| `drafts/<entry-id>/` | `meta.json` (path, base blob, workspace ETag, `in_job`); zstd snapshot ring (20 versions or 7 days) | autosave, **before** the workspace write |
| `drafts/trash/` | versions removed by Discard (30 days) | discard |
| `state/jobs/<job>.json` | publish journal (§2.5) | each stage |
| `cache/build/` | dependency graph and output hashes of the last published build | build |

```mermaid
sequenceDiagram
  participant E as Module editor
  participant UI as Host UI
  participant W as Preview worker
  participant S as Service
  participant St as Store
  E->>UI: module-change
  UI->>W: apply-delta (gen n)
  W-->>UI: html, diagnostics (stale gens dropped)
  UI->>S: PUT /entries/{id} If-Match (debounced)
  S->>St: drafts/{id}: append snapshot (write-ahead)
  S->>St: workspace/_source/...: temp + rename
  S-->>UI: 200 + ETag; SSE snapshot.delta (own echo ignored)
```

### 2.2 Builds: incremental by default, full when needed

`engine::build(&Store, Profile::Publish)` (01 §8) starts from the **dirty set**: entries whose blob differs from the base commit, plus media, config and the lock. It re-renders everything reachable through reverse edges recorded during rendering. Propagation stops at any re-render whose value didn't change (**early cutoff**).

| Edge (recorded by) | Re-render when |
|---|---|
| page → own entry | entry changed |
| page → (entry, anchor) (`transclusion.embed`, TR5) | that fragment's hash changed |
| page → query (`site.find`/`get`, A2) | the result summaries changed |
| composite → member (`member-main`, phase 2) | the member's rendered `main` changed |
| page → asset | bytes changed |
| targeted page → contributing instance (A5) | contributions changed |
| instance → module chain | the locked version of the module or an ancestor changed |

A **full build** runs after a version change (editor, render-core, KaTeX), a change to `config.toml`, a missing graph, or on request. `site/` is always the exact output map, so moved or deleted entries leave no orphans. **Invariant (CI, §5.1):** incremental == full, byte for byte.

### 2.3 Commit composition (R3, R4, R6)

`publish::save(tree, message)` writes git objects and builds the tree in memory, without touching the index or the working tree.

| Path | Source |
|---|---|
| `_source/**` | workspace (keys validated; OS junk dropped) |
| `site/**`, `.site/build.json`, `.site/check-plan.json`, `.site/checks/**` | build |
| `.github/**`, `.site/templates.json` | base commit, except in template-upgrade PRs (§4.9) |
| anything else | base commit (the user's own files) |

An unchanged tree produces no commit. The message is `Save: <n> entries (<paths>)` with trailers `Site-Editor:`, `Render-Core:`, `Source-Tree:` and `Job:`. The author is the user's noreply identity, and GitHub signs the squash merge.

**CONFLICT (01 §1.2, "git (gix)"):** gitoxide doesn't push yet. **Proposal:** gix for objects, fetch and checkout; `git2` for push only, using an in-process credential callback so the token is never in a URL or argv. Revisit when gix supports push. The Git Data API is no substitute, because content creation is limited to about 80 requests per minute.

### 2.4 Branch → PR → auto-merge → deploy → cleanup

**Branches:** `save/<yyyymmdd-hhmmss>-<rand4>`; template upgrades use `site-editor/templates-v<N>` (§4.9). **The parent of a save commit:**
- with no open save: a freshly fetched `origin/main`;
- with an open save: the branch tip (DEC-13);
- if `main` has also moved: both the branch tip and the new `main` (**PROPOSAL**). The tree is composed anyway, so nothing needs conflict resolution.

Remote `_source/` edits (from github.com, or later E3) are merged into the workspace file by file first, and the author resolves any conflicts.

```mermaid
sequenceDiagram
  autonumber
  actor A as Author
  participant S as Editor service
  participant G as GitHub (git + REST/GraphQL)
  participant C as Actions: site-checks
  participant D as Actions: site-deploy
  participant P as Pages
  A->>S: Save
  S->>S: pre-flight build, validate, policy, EX3
  S->>S: compose tree, commit, journal
  S->>G: push save/... (lease: expected old ref)
  S->>G: find-or-create PR
  S->>G: enablePullRequestAutoMerge(SQUASH, expectedHeadOid)
  G->>C: pull_request opened/synchronize
  loop until conclusion (conditional polling)
    S->>G: GET commits/{head}/check-runs
    S-->>A: job.progress (engine, shard)
  end
  C->>G: site-checks success + report check run
  G->>G: squash-merge, delete branch
  G->>D: push to main
  D->>P: verify, upload, attest, deploy-pages
  S->>G: PR merged? deploy job on merge SHA done?
  S->>S: move local main, clear covered drafts
  S->>P: GET changed pages ?v=hash until bytes match
  S-->>A: job.progress live
```

**After the merge,** local `main` and the index move to the squash commit (its tree equals the save tree). Only `site/`, `.site/` and `.github/` are checked out, so later `_source/` edits stay dirty. **Cleanup:** `delete_branch_on_merge` handles merged branches; Discard deletes the ref. At start, the editor prunes `save/*` branches whose PRs closed more than 7 days ago, never one with an open PR.

### 2.5 Idempotency, concurrency, partial failure, retries

**Concurrency:** one publish job per repo (mutex plus `state/publish.lock`; all tabs share the server). A Save during a job:
- before the PR opens: coalesces (at most one queued, using the latest workspace);
- during checks or after a failure: becomes the next commit on the branch;
- between merge and deploy: waits, then branches from the new `main`.

| Step | Idempotency guard | On failure |
|---|---|---|
| commit | commit id journaled before the push; reused on resume | recompose |
| push | lease on the expected old ref (a new branch must not exist) | non-fast-forward: fetch, recompose. GH013 (push protection; code unverified, confirm in spike): stop and show the secret |
| PR | `GET /pulls?head=<owner>:<branch>&state=open` first | retry |
| auto-merge | `expectedHeadOid`; no-op if already on | PR already mergeable: `PUT /pulls/{n}/merge`, squash, `sha` guard |
| checks | read-only polling | `failure` → J6; `cancelled`/`timed_out` → "couldn't complete" |
| deploy | convergent | show the run link; the next deploy heals it; `workflow_dispatch` re-runs manually |
| discard | an already-closed PR or a 404 on the ref counts as success | retry |

**Retries:**
- network errors and 5xx: backoff with jitter, at most 5 times;
- secondary rate limit: wait for `retry-after`;
- 401: refresh once, then ask the user to sign in again;
- 422: shown to the user, not retried.

**Polling:** conditional requests every 10 s during checks, 30 s otherwise. The user token's budget is 5,000 requests per hour.

### 2.6 Local pre-flight vs Actions

| Check | Local pre-flight (blocks the push) | Actions (authoritative) |
|---|---|---|
| render-core and module diagnostics, annotation spec, sanitizer, duplicate IDs | yes | no (needs the modules) |
| links and assets resolve; check plan valid (every waiver has a reason; no waiver of non-waivable checks) | yes | re-checked (§3.3, §4.4) |
| secret patterns (`ghu_`, `ghr_`, `github_pat_`, private keys) | yes (localhost-security C.3) | GitHub push protection |
| file sizes (≤ 100 MB, warning at 50 MB; `site/` < 1 GB); paths (no symlinks; dotfiles only in `site/.well-known/`) | yes | lint |
| responsive checks (P3–P8, DEC-12) | **PROPOSAL:** the same in-page probes as advisory hints in the preview frame | **required** (§4.2) |
| EX3 source re-check | yes, never blocking | no |

---

## 3. What's stored in GitHub

### 3.1 Repo tree

```text
<repo>/
├── README.md                    # written once at setup, then user-owned
├── .gitattributes               # site/** -text -diff linguist-generated; _source/**/*.md eol=lf
├── _source/                     # R4: source, versioned with the output (R3)
│   ├── _site/config.toml        # domain, title, lang, citation style, slot overrides
│   ├── _site/modules.lock       # id, exact version, sha256 per module (+ parents)
│   ├── index.md                 # root SPA entry (core.spa, W1)
│   └── blog/on-margins.md, blog/fig-1.png    # entry file + its media (R6)
├── site/                        # Pages artifact root (DEC-11)
│   ├── index.html
│   ├── blog/index.html, blog/index.json      # aggregator + search index (A3)
│   ├── blog/on-margins/index.html, fig-1.png, fragments.json   # R6, TR5
│   └── shared/                  # rt/ runtime, katex/<ver>/, lib/<module>/, m/<module>/<ver>/ (hashed)
├── .site/                       # build metadata, never served
│   ├── build.json, check-plan.json, templates.json
│   └── checks/<module>/<version>/*.js        # module check probes (§4.4)
└── .github/
    ├── workflows/site-checks.yml, workflows/site-deploy.yml
    ├── site-checks/             # vendored harness: package.json, lockfile, harness.mjs, verify.mjs
    └── dependabot.yml
```

Media that R6 copies from `_source/` into `site/` are **the same git blobs**, so the copy costs no repo space. Pages limits: the repo is recommended to stay under 1 GB, the published site must be under 1 GB, and a deployment times out after 10 minutes.

### 3.2 Not stored

| What | Where it lives instead |
|---|---|
| tokens, client secret | memory or the keychain (DEC-2) |
| app private key, webhook secret | discarded at registration (DEC-3) |
| drafts, trash, job journal, excerpt check status | local Store (§2.1) |
| module packages, `.cwasm`, browser transpiles | per-user `modules/` and `cache/` (01 Q6 working default) |
| preview snapshot, session | memory only |
| raw HTML of other sites | never stored; only the sanitized copy (EX4) |
| screenshots, traces, full reports | Actions artifacts, kept 14 days |

### 3.3 How CI verifies `site/` without the editor

`verify.mjs` needs only Node built-ins and `git`. Both workflows run it.

1. **Provenance:** `git rev-parse HEAD:_source` = `build.json.source_tree` and `HEAD:site` = `site_tree`. So the output was built from exactly this source, and nobody edited `site/` by hand.
2. **Integrity:** the sha256 of `modules.lock` and `check-plan.json` match; plan entries and pages correspond one to one.
3. **Policy lint:**
   - scripts only from hashed `shared/` files and the runtime; no `on*` or `javascript:`;
   - internal URLs resolve; no subresources from other origins;
   - file types, sizes and dotfiles as in §2.6.
4. **PROPOSAL, rebuild check (open question 5):** when every locked module is built-in or vendored (01 Q6), CI downloads the pinned `site-editor` release and verifies its attestation (§5.3). It then runs `build --verify` and diffs the result against `site/`, relying on byte-determinism (01 §1.2).

### 3.4 Reproducibility

`.site/build.json` is deterministic itself: no timestamps, and no record of whether the build was full or incremental.

```json
{ "schema": 1, "editor": "0.4.1", "render_core": "0.4.1", "host_api": "site:module@0.1.0",
  "katex": "0.16.x", "source_tree": "<git tree id>", "site_tree": "<git tree id>",
  "modules_lock_sha256": "…", "check_plan_sha256": "…",
  "pages": { "blog/on-margins/": { "entry": "01jfz3…", "module": "core.blog@1.2.0",
             "resources": ["shared/rt/ann-focus.ab12cd.js"] } } }
```

The lock pins each module's exact version and package sha256 (parents included; built-ins as `builtin@<editor version>`). **PROPOSAL:** pages carry `<meta name="generator" content="site-editor 0.4">` (major.minor only, so patch releases don't rewrite every page). The same source tree, lock and editor version always produce the same `site/` tree id, and CI checks this on three OSes (§5.1).

---

## 4. GitHub workflows and repo settings

### 4.1 Check harness: Playwright (TypeScript)

| Option | Chromium | Firefox | WebKit on Linux runners |
|---|---|---|---|
| **Playwright** | yes | yes (Playwright-built Firefox) | yes (Playwright-built WebKit) |
| chromiumoxide (Rust, CDP) | yes | no | no |
| fantoccini/thirtyfour (Rust, WebDriver) | yes | geckodriver | no (`safaridriver` needs macOS runners) |

**Decision: Playwright.** It is the only option that meets P8 on Linux runners, with one API for viewport, DPR, touch, network interception, screenshots and video. G5 (Rust) targets the framework; the harness is a small TS package in `ui/`, and its in-page probes are plain JS that the preview reuses. Playwright ships its own builds of Firefox (which "relies on patches") and WebKit (derived from WebKit main), which meets P8's "each browser's engine". Reports record exact engine versions, and template releases track Playwright releases.

### 4.2 `site-checks.yml` (PRs into `main`)

```yaml
name: site-checks
on:
  pull_request: { branches: [main] }
permissions: {}
concurrency:
  group: site-checks-${{ github.event.pull_request.number }}
  cancel-in-progress: true            # a re-save supersedes the stale run (DEC-13)
jobs:
  plan:
    runs-on: ubuntu-24.04
    timeout-minutes: 10
    permissions: { contents: read }
    outputs: { matrix: "${{ steps.plan.outputs.matrix }}" }
    steps:
      - uses: actions/checkout@<40-char-sha> # v6
        with: { fetch-depth: 0, persist-credentials: false }
      - run: node .github/site-checks/verify.mjs --base "$BASE"
        env: { BASE: "${{ github.event.pull_request.base.sha }}" }
      - id: plan
        run: node .github/site-checks/harness.mjs plan --base "$BASE" >> "$GITHUB_OUTPUT"
        env: { BASE: "${{ github.event.pull_request.base.sha }}" }
  responsive:
    needs: plan
    if: needs.plan.outputs.matrix != '[]'
    strategy: { fail-fast: false, matrix: { include: "${{ fromJSON(needs.plan.outputs.matrix) }}" } }
    runs-on: ubuntu-24.04
    timeout-minutes: 30
    permissions: { contents: read }
    defaults: { run: { working-directory: .github/site-checks } }
    steps:
      - uses: actions/checkout@<sha> # v6
        with: { persist-credentials: false }
      - uses: actions/setup-node@<sha> # v7
        with: { node-version-file: .github/site-checks/.nvmrc }
      - run: npm ci --ignore-scripts
      - uses: actions/cache@<sha> # v5
        with: { path: ~/.cache/ms-playwright, key: "pw-${{ hashFiles('.github/site-checks/package-lock.json') }}-${{ matrix.engine }}" }
      - run: npx playwright install --with-deps "$ENGINE"     # skips the download on a cache hit
        env: { ENGINE: "${{ matrix.engine }}" }
      - run: node harness.mjs run --engine "$ENGINE" --shard "$SHARD"
        env: { ENGINE: "${{ matrix.engine }}", SHARD: "${{ matrix.shard }}" }
      - uses: actions/upload-artifact@<sha> # v7
        if: always()
        with: { name: "results-${{ matrix.engine }}-${{ matrix.shard }}", path: .github/site-checks/out/, retention-days: 14 }
  site-checks:                         # the only required check; its name is a stable contract
    needs: [plan, responsive]
    if: always()
    runs-on: ubuntu-24.04
    timeout-minutes: 10
    permissions: { contents: read, checks: write }
    steps:
      - uses: actions/checkout@<sha> # v6
        with: { persist-credentials: false }
      - uses: actions/download-artifact@<sha> # v8
        with: { pattern: "results-*", path: results/ }
      - run: node .github/site-checks/harness.mjs report --results results/
        env:
          PLAN: "${{ needs.plan.result }}"
          RUN: "${{ needs.responsive.result }}"
          HEAD_SHA: "${{ github.event.pull_request.head.sha }}"
          GH_TOKEN: "${{ github.token }}"   # creates the report check run only
```

- **Aggregator with `if: always()`:** without it, a skipped required job could let a failure through. It fails unless `plan` succeeded and `responsive` succeeded (or was skipped because nothing changed). There are no path filters: a skipped workflow leaves its required check pending.
- **Browser cache:** Playwright advises against caching browsers (a restore takes about as long as a download, and OS dependencies can't be cached). Keep the cache only if measurements show a gain. The alternative is the digest-pinned `mcr.microsoft.com/playwright:v<ver>-noble` image.
- **Affected set (`plan`, PROPOSAL, open question 3):**
  - pages whose HTML, whose `resources` (a changed `shared/` file) or whose plan entry changed, plus the root page;
  - the whole site after any `.github/**` or `.site/checks/**` change, or when more than 200 pages are affected;
  - 3 engines × up to 6 shards of about 60 page-viewport pairs;
  - a weekly full run on `main` that reports engine drift without blocking.
- **Static server:** the harness serves `site/` like Pages does (`dir/` → `index.html`, `dir` → 301, 404s, MIME types). Requests to other origins are aborted and recorded.

### 4.3 Measuring the DEC-12 criteria (P4, P6, P7)

**Per page and P6 viewport:** a fresh context with viewport, `deviceScaleFactor` and, on tablets and phones, `hasTouch` (per-engine mobile emulation is a spike). Load, then wait for fonts, KaTeX-ready and tx-refresh, then a scripted scroll, a resize and an orientation swap, then measure. A failure is retried twice: 2 of 3 failing fails; 1 of 3 is reported as *flaky*.

| # | Criterion | Method |
|---|---|---|
| 1 | layout shift ≤ 0.1 | Chromium: `layout-shift` session windows (load, scroll, resize). Firefox/WebKit: probe computing impact × distance from rAF-sampled rects |
| 2 | blank/unstyled (**non-waivable**) | frames during load: near-uniform after first paint; sentinel CSS property missing at first paint; font-swap reflow |
| 3 | overlap | intersecting text `Range` rects and replaced-element boxes (excluding ancestors, exemptions, declared overlays), at several scroll positions |
| 4 | horizontal overflow | `scrollWidth > innerWidth`; culprit = outermost protruding element outside `overflow-x: auto/scroll` |
| 5 | clipped content | `overflow: hidden/clip` text boxes whose scroll size exceeds the client size |
| 6 | small text | computed size < 12 CSS px on phones (configurable) |
| 7 | tap targets | < 24×24 CSS px without WCAG 2.2 SC 2.5.8 spacing; inline links exempt |
| 8 | media | no width/height or aspect ratio; ratio > 1% off natural without `object-fit` |
| 9 | resize/rotation | swap w↔h and back; re-run 1, 3, 4 |
| 10 | under fixed/sticky | navigate to each `#id` target (incl. AN19 notes); `elementFromPoint` at the target's top |
| 11 | jank > 50 ms | Chromium: Long Animation Frames. Firefox/WebKit: probe on gaps between rAF callbacks |
| 12 | broken resources (**non-waivable**) | `requestfailed`, HTTP ≥ 400, console errors, `pageerror`, `naturalWidth == 0`, blocked off-origin requests |
| 13–16 | blog checks | `core.blog` probes (§4.4); for 16, a perturbed `fragments.json` forces a swap |

**CONFLICT (fidelity, P8 vs DEC-12 1 and 11):** only Chromium implements Layout Instability and Long Animation Frames. In Firefox and WebKit, criteria 1 and 11 are approximations: calibrated against Chromium in the harness suite (§5.1) and labelled "approx." in reports.

### 4.4 Module checks, waivers, non-waivable checks (P5)

- **Module checks (P5b, PROPOSAL).** A module package may ship `checks/<name>.js`, a pure in-page probe `(ctx) => Finding[]` with no Node access. The build copies the probes of every locked module into `.site/checks/<module>/<version>/`, so CI can run them without the editor. Checks 13–16 ship this way. Under SEC5, a probe is trusted as much as its module.
- **Plan (01 §3.2 step 8).** For each page: the checks, page-wide waivers `{check, module, reason}` and element exemptions `{check, selector, module, reason}`. Exempt elements also carry `data-check-exempt`.
- **Outcomes.** Each finding is *waived* (reported with module and reason), *exempt* (the element matches) or *failing*. Contributions can't waive page-wide (01 §3.2).
- **Non-waivable checks (P5e).** Checks 2 and 12 are hard-coded in the harness. A plan that waives either one fails as `invalid-waiver`, even though install-time validation should already have rejected it.

### 4.5 Reporting back to the editor (DEC-13)

The `site-checks` job creates a **`site-checks report`** check run on the PR head:

| Field | Content |
|---|---|
| `output.summary` | markdown grid of viewports × criteria |
| `output.text` | JSON (`site-checks-report/1`, ≤ 65,535 chars, `truncated` flag). Per finding: page, entry ID, engine, viewport, criterion, waivable, value, threshold, selector, screenshot names |
| annotations | at most 50 per request; one per failing entry, on `_source/<path>.md` |
| `details_url` | the run |

The editor reads it with **Checks: read**, which it already has (DEC-2), and polls `GET …/commits/{head}/check-runs` for per-job progress (e.g. `responsive (webkit, 2)`). **PROPOSAL (open question 1):** adding **Actions: read** would let it download screenshots, the full JSON and traces (unverified; confirm in spike). This extends DEC-2's list (via J7); without it, J6 shows the text report and the run link.

### 4.6 `site-deploy.yml` (push to `main`, DEC-11)

```yaml
name: site-deploy
on:
  push: { branches: [main] }
  workflow_dispatch: {}              # manual redeploy; the environment admits main only
permissions: {}
concurrency: { group: pages, cancel-in-progress: false }   # let a running deploy finish
jobs:
  package:
    runs-on: ubuntu-24.04
    timeout-minutes: 10
    permissions: { contents: read, id-token: write, attestations: write }
    outputs: { has_site: "${{ steps.verify.outputs.has_site }}" }
    steps:
      - uses: actions/checkout@<sha> # v6
        with: { persist-credentials: false }
      - id: verify                     # §3.3; has_site=false on bootstrap commit A
        run: node .github/site-checks/verify.mjs --deploy
      - uses: actions/upload-pages-artifact@<sha> # v5
        if: steps.verify.outputs.has_site == 'true'
        with: { path: site, include-hidden-files: "${{ steps.verify.outputs.well_known }}" }
      - uses: actions/attest@<sha> # v4; omitted from the private-repo template
        if: steps.verify.outputs.has_site == 'true'
        with: { subject-path: "${{ runner.temp }}/artifact.tar" }
  deploy:
    needs: package
    if: needs.package.outputs.has_site == 'true'
    runs-on: ubuntu-24.04
    timeout-minutes: 15
    permissions: { pages: write, id-token: write }
    environment: { name: github-pages, url: "${{ steps.deployment.outputs.page_url }}" }
    steps:
      - id: deployment
        uses: actions/deploy-pages@<sha> # v5
```

- **No build step:** no Jekyll (G3), no `configure-pages`. The domain is set by API, so a CNAME file wouldn't matter.
- **Dotfiles:** `upload-pages-artifact` v4 dropped dotfiles with no option; v5 adds `include-hidden-files` (default false), which this template sets when hidden files are needed (`.git` and `.github` are always dropped). Verify sets the flag only when `site/.well-known/` exists.
- **Attestation:** covers the exact tar that was deployed (`gh attestation verify artifact.tar -R <owner>/<repo>`). It works for public repos on all current plans; private repos need Enterprise Cloud. `actions/attest` v4 with `subject-path` is documented, but GitHub's docs don't describe attesting the Pages artifact specifically, and `deploy-pages` does not verify attestations. **Spike:** verify the artifact path (`${{ runner.temp }}/artifact.tar` is an implementation detail of `upload-pages-artifact`; pin it from the action's source or use the `artifact_id` output).
- **Environment:** `github-pages` is limited to `main`, with no reviewers or wait timer, so deploys stay automatic (P3).

### 4.7 Ruleset, merge method, settings

```json
{ "name": "site-main", "target": "branch", "enforcement": "active", "bypass_actors": [],
  "conditions": { "ref_name": { "include": ["~DEFAULT_BRANCH"], "exclude": [] } },
  "rules": [
    { "type": "deletion" }, { "type": "non_fast_forward" }, { "type": "required_linear_history" },
    { "type": "required_signatures" },
    { "type": "pull_request", "parameters": { "allowed_merge_methods": ["squash"],
        "required_approving_review_count": 0, "dismiss_stale_reviews_on_push": false,
        "require_code_owner_review": false, "require_last_push_approval": false,
        "required_review_thread_resolution": false } },
    { "type": "required_status_checks", "parameters": { "strict_required_status_checks_policy": true,
        "required_status_checks": [ { "context": "site-checks", "integration_id": "<GET /apps/github-actions → id>" } ] } } ] }
```

| Setting | Value and reason |
|---|---|
| merge method | squash only: one commit per Save, linear history |
| `required_signatures` | **PROPOSAL:** on. GitHub signs squash merges; commit A predates the ruleset. **Spike:** do auto-merge commits satisfy the rule? |
| strict checks | on: what was tested is exactly what lands; the editor handles branches that fall behind (§2.4) |
| `integration_id` | GitHub Actions' id, so a same-named commit status can't pass |
| bypass actors | none; recovery means editing the ruleset on github.com |
| auto-merge | `allow_auto_merge`; set per PR with `SQUASH` + `expectedHeadOid` (P3) |
| branches | `delete_branch_on_merge` (DEC-13); squash title and body from the PR (`Save: …`) |

### 4.8 Hardening (site repo)

| Job | Permissions |
|---|---|
| `plan`, `responsive` | `contents: read` |
| `site-checks` | `contents: read`, `checks: write` |
| `package` | `contents: read`, `id-token: write`, `attestations: write` |
| `deploy` | `pages: write`, `id-token: write` |

- **Permissions:** `permissions: {}` at the top level; per-job grants as in the table above.
- **Pinning:** full 40-character SHAs with version comments, enforced by `sha_pinning_required`; only GitHub-owned actions.
- **Credentials and inputs:** `persist-credentials: false`; untrusted values reach `run:` only through `env:`. Framework CI lints the templates with actionlint and zizmor (§5.1).
- **Runs:** a timeout on every job; concurrency groups.
- **Triggers and secrets:** no `pull_request_target`, no `workflow_run`, no repo secrets.
- **Defaults:** read-only default token; Actions can't approve PRs; external contributors need approval.
- **Secret leaks:** secret scanning and push protection, plus the editor's pre-push scan.
- **Dependencies:** Dependabot alerts and security updates. `dependabot.yml` covers `github-actions` and the harness's `npm`: weekly, grouped, default 3-day cooldown.
- **Provenance:** attestation of the deployed tar; artifacts kept 14 days.

### 4.9 Editor-owned files: install, upgrade, drift (R5)

- **Templates** ship in the editor binary (`templates/v<N>/`). Their parameters are visibility (the attest step), the harness version and the Playwright version.
- **Owned files** (both workflows, `.github/site-checks/**`, `dependabot.yml`, `.gitattributes`) start with `# Managed by site-editor (template <id> v<N>)`.
- **`.site/templates.json`** holds each file's template id, version and a **normalized hash**, which treats every `uses: x/y@<sha>` as `x/y@PIN`.

Drift is checked at start and before every Save, against `main`:

| State | Meaning | Action |
|---|---|---|
| in sync | hashes match | none |
| pins ahead | only action pins differ (Dependabot) | accept; upgrades keep the newer pin |
| modified | anything else differs | show the diff; *restore* (via PR) or *adopt as user-owned*. Adopted files get no more upgrades, and the editor warns that it can no longer vouch for DEC-12/P5 |
| missing | file was deleted | restore via PR |

**Upgrades (PROPOSAL)** go in **their own PR** (`site-editor/templates-v<N>`), never mixed with content. The PR runs the new checks on the current site and auto-merges when they pass. New permissions go through J7 first. Settings and ruleset changes are applied via the API after the merge (needs Administration). The required context `site-checks` never changes, so the ruleset never needs migrating.

---

## 5. DevSecOps for the framework repo

### 5.1 CI

| Job | Contents |
|---|---|
| lint | `cargo fmt --check`, `clippy -D warnings`, `tsc`, ESLint; actionlint + **zizmor** on the repo's workflows **and the site templates** |
| build | Linux, macOS, Windows; `render-core` for `wasm32-unknown-unknown`, asserting it imports only our WIT, no WASI (01 §1.2) |
| golden (DEC-1) | 01 §3.6 suites: native, WASM in Node, and WASM in a Playwright worker on all three engines, compared byte for byte; a meta-test checks that every WIT function has a fixture (DEC-10) |
| annotation conformance | `annref.py test` is the oracle (56/56); render-core must match its models and canonical output on the same `.case` files; `browser_check.mjs` covers AN10–AN19 |
| build properties | incremental == full after random edits; identical `tests/sites/*` tree ids on all three OSes |
| harness conformance | known-good and known-bad pages per criterion × engine × viewport; calibrates criteria 1 and 11 |
| templates | every variant rendered and linted; nightly end-to-end run on a sandbox repo, with credentials in an `e2e` environment |
| supply chain | `cargo deny check`, `cargo audit`, `pnpm audit --prod`, `--locked` / `--frozen-lockfile` |
| fuzz (nightly) | parser, sanitizer, TOML header, `.sitemod` unpacking |

The §4.8 rules apply here too, plus: Dependabot for `cargo`, `npm` and `github-actions` with cooldown; a ruleset on `main` (PR, CI, linear history); CODEOWNERS on `.github/`, `templates/`, `wit/` and `render-core/`; and a weekly OpenSSF Scorecard run.

### 5.2 SBOM and reproducible builds

- **SBOM:** CycloneDX for the Rust workspace and `ui/`, attached to each release and attested (`actions/attest` with `sbom-path`). `cargo auditable` embeds the dependency list, so `cargo audit bin` can scan an installed editor.
- **Reproducibility inputs:** pinned `rust-toolchain.toml`, `--locked`, `SOURCE_DATE_EPOCH` from the tagged commit, `--remap-path-prefix`, a deterministic Vite build, and pinned wasm-tools and jco.
- **Reproducibility check:** Linux release artifacts are built twice on separate runners and their hashes compared. macOS and Windows artifacts are compared before signing.

### 5.3 Signed releases and installers

| Platform | Signing |
|---|---|
| macOS | Developer ID codesign with hardened runtime; `notarytool` + staple (01 §1.4). Credentials live only in a `release` environment (required reviewer, `v*` tags only) |
| Windows | **Azure Artifact Signing** (formerly Trusted Signing) via OIDC, with RFC 3161 timestamps; no long-lived certificate. GA since January 2026, but individuals are limited to the USA and Canada (organizations: USA, Canada, EU, UK), a constraint on Windows signing. **Spike:** availability to an individual in the user's region; fallback is an OV certificate in a cloud HSM |
| Linux | checksums + Sigstore attestations; signed `.deb`/`.rpm` repos later |
| all | **immutable releases** (locked tag and assets, plus a release attestation), `actions/attest` per asset, `SHA256SUMS`; crates.io and npm via **trusted publishing** (OIDC, no registry tokens) |

### 5.4 Update channel

- **v1 has no auto-update** (01 §1.4). If the user opts in, the editor checks `releases/latest` (unauthenticated, at most daily) and shows a notice; security releases get a banner. Homebrew and winget update themselves. Channels: `stable` and `beta`.
- **PROPOSAL, later:** in-app updates via dist's updater (axoupdater), verifying attestations against the pinned signer (this repo and its release workflow).
- Editor updates also deliver new templates and harness versions to site repos, through the upgrade PR (§4.9).

### 5.5 Security policy

`SECURITY.md` covers:
- **Reporting:** GitHub private vulnerability reporting; acknowledgement within 7 days; coordinated disclosure within 90 days; advisories and CVEs through GitHub's CNA.
- **Supported versions:** the latest minor release.
- **Scope:** the editor, render-core, built-in modules, templates, the harness and the installers. Third-party modules are out of scope until SEC1.

### 5.6 Module supply chain, later (SEC1, SEC3)

- **Publisher identity:** a module is built and attested in its own repo's CI, and `module install` verifies the attestation's repo, workflow and ref.
- **Re-approval:** any upgrade that changes the module's imports, `requires-js`, waivers or probes needs approval again.
- **Vetting (SEC3):** a curated index with cargo-vet-style audit records, plus a revocation list that the editor checks.
- **Check probes** become a SEC1 attack surface once third-party modules exist.

---

## 6. Open questions for the user

1. **Actions: read.** May the GitHub App also get Actions: read, so the failed-check panel can show screenshots and the full report (§4.5)? Without it, the panel shows the text report and a link to the run.
2. **Discard.** Should Discard also revert the discarded entries to their live versions (recoverable for 30 days, as proposed), or only close the PR and keep the local edits?
3. **Check scope.** Should each Save check only the affected pages (plus pages that use changed shared files), with a weekly full-site run? Or should it check every page every time, which is slower?
4. **Dependabot in the site repo.** May it bump the action pins in editor-owned files (drift-tolerant, §4.9)? Or should workflows change only through editor releases?
5. **CI rebuild check.** When every module is built-in (or vendored, per 01 Q6), should CI's rebuild of `site/` be a *required* check, or only informational?

## Sources

- Inputs: REQUIREMENTS.md, ARCHITECTURE_NOTES.md (DEC-1 to DEC-13), design/01-system-architecture.md, design/03-figma-design-requests.md, design/annotation_ref/, research/localhost-security.md, research/failed-saves-and-viewports.md, research/wasm-modules.md.
- GitHub App manifest flow: https://docs.github.com/en/apps/sharing-github-apps/registering-a-github-app-from-a-manifest
- App permissions, `X-Accepted-GitHub-Permissions`, approving permission changes: https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/choosing-permissions-for-a-github-app
- Repository creation permission (2026-10-13): https://github.blog/changelog/2026-10-13-github-app-improvements-for-least-privilege-and-management
- Rulesets REST API: https://docs.github.com/en/rest/repos/rules
- Actions permissions REST API (`sha_pinning_required`, workflow permissions, fork-PR approval): https://docs.github.com/en/rest/actions/permissions ; https://github.blog/changelog/2025-08-15-github-actions-policy-now-supports-blocking-and-sha-pinning-actions/
- Auto-merge: https://docs.github.com/en/pull-requests/how-tos/merge-and-close-pull-requests/automatically-merging-a-pull-request ; `EnablePullRequestAutoMergeInput`: https://docs.github.com/en/graphql/reference/pulls
- Required status checks (skipped jobs, expected app): https://docs.github.com/en/pull-requests/how-tos/merge-and-close-pull-requests/troubleshooting-required-status-checks
- Check runs API: https://docs.github.com/en/rest/checks/runs
- `GITHUB_TOKEN`: https://docs.github.com/en/actions/concepts/security/github_token
- REST rate limits: https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api
- Pages: https://docs.github.com/en/pages/getting-started-with-github-pages/using-custom-workflows-with-github-pages ; https://docs.github.com/en/pages/getting-started-with-github-pages/configuring-a-publishing-source-for-your-github-pages-site ; https://docs.github.com/en/rest/pages/pages ; https://docs.github.com/en/pages/getting-started-with-github-pages/github-pages-limits ; https://docs.github.com/en/pages/configuring-a-custom-domain-for-your-github-pages-site/verifying-your-custom-domain-for-github-pages
- upload-pages-artifact: https://github.com/actions/upload-pages-artifact/releases ; https://raw.githubusercontent.com/actions/upload-pages-artifact/main/action.yml
- Artifact attestations: https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations ; https://github.com/actions/attest-build-provenance
- Secret scanning defaults: https://github.blog/changelog/2024-03-11-secret-scanning-and-push-protection-are-enabled-by-default-on-new-public-repositories/ ; https://docs.github.com/en/code-security/secret-scanning/enabling-secret-scanning-features/enabling-push-protection-for-your-repository
- Dependabot: https://docs.github.com/en/code-security/reference/supply-chain-security/dependabot-options-reference ; https://github.blog/changelog/2026-07-14-dependabot-version-updates-introduce-default-package-cooldown/
- Immutable releases: https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases ; https://github.blog/changelog/2025-10-28-immutable-releases-are-now-generally-available/
- Playwright: https://playwright.dev/docs/ci ; https://playwright.dev/docs/emulation ; https://playwright.dev/docs/api/class-browser
- Browser support: https://web-platform-dx.github.io/web-features-explorer/features/layout-instability ; https://web-platform-dx.github.io/web-features-explorer/features/long-animation-frames ; https://www.debugbear.com/blog/firefox-safari-web-vitals
- gitoxide status: https://raw.githubusercontent.com/GitoxideLabs/gitoxide/main/README.md
- zizmor: https://docs.zizmor.sh/
- Trusted publishing: https://github.com/rust-lang/crates-io-auth-action ; https://docs.npmjs.com/trusted-publishers
- Azure Artifact Signing: https://github.com/Azure/artifact-signing-action

## Revision 2026-12-11: fact-check corrections

- J1 step 4: repo creation by an app user token on a personal account is unconfirmed; framed as an early spike with the manual fallback (create on github.com, add to the installation); permission named "Repository creation".
- §4.1: Playwright wording changed to "Playwright-built Firefox/WebKit" (Firefox relies on patches, WebKit derived from main).
- §4.2 and §4.6: action majors updated (setup-node v7, upload-artifact v7, download-artifact v8, deploy-pages v5).
- §4.6: dotfiles note corrected (v4 dropped them; v5 adds `include-hidden-files`); attestation note added (Pages artifact not described in GitHub docs; artifact path to verify in a spike).
- §5.3: Azure Artifact Signing is GA but individuals are limited to the USA and Canada.
- Unverified notes added: Actions: read for artifact download (§4.5), GH013 code (§2.5), no API for app registration (J7).

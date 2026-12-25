# 02 · Edit → render → publish, user journeys, GitHub storage and CI/CD

Status: design draft, revised 2026-12-11 in the resolution pass: DEC-14 (D1–D18 and the accepted technical choices) and the fixes from 05 Part B are applied. Revised 2026-12-12 with the phase 02 spike results (DEC-17). This doc builds on `01-system-architecture.md` (01) and stays within its interfaces (01 §8). **PROPOSAL** marks my own ideas; **CONFLICT** marks a tension with a requirement, a decision or 01. GitHub facts were checked against docs.github.com in December 2026 (see Sources and 06).

**Key decisions**
1. **One open save per site; each Save is one fresh commit.** The commit is composed on a freshly fetched `origin/main` and force-pushed with lease to the open `save/*` branch (DEC-14 D12, amending DEC-13 step 3).
2. **Squash-only merges into a protected `main`.** Auto-merge is enabled for each pushed head. One stable required check, `site-checks`, comes from GitHub Actions.
3. **Only published content is committed.** `_source/` in the commit is the **publish view**: published entries, the media they use and `_source/_site/`. Draft entries never leave the machine (D9, R3 as amended).
4. **Pre-flight runs locally before anything is pushed:** full build (D5), validation, policy, location/camera metadata warnings (D10), and the responsive probes in the author's own browser (D11).
5. **Playwright checks every page on every Save** in Chromium, Firefox and WebKit (P8, D16), inside the digest-pinned Playwright image. The harness is an editor-owned, versioned file set, shipped with a workflow lockfile.
6. **Setup-only permissions are dropped after setup** and requested again when needed (D14).
7. **Deploys are convergent.** Each deploy publishes all of `site/`, so the next deploy heals a failed one (DEC-11).

---

## 1. User journeys

These steps describe behaviour only. The screens are Figma requests 9, 10 and 27 (G6).

### J1 · First run (R1, R2, R5, DEC-2, DEC-3, DEC-11, D14)

1. **Install and launch** the signed installer (§5.3). `camilla open` binds `127.0.0.1:0` and opens the boot page (01 §6.4). Setup is a resumable state machine (`state/setup.json`). Each step reads GitHub's current state and applies only what is missing.
2. **Register the GitHub App (DEC-3).** The UI lists each permission with its reason and marks the setup-only ones (J7). A page then auto-POSTs `manifest` + `state` to `https://github.com/settings/apps/new?state=…`. The manifest:
   - `name: camilla-<login>-<rand4>`, `public: false`
   - `redirect_url` on this session's port
   - `callback_urls: ["http://127.0.0.1/api/v1/oauth/callback"]`
   - inactive webhook
   - permissions kept: metadata read; contents and pull requests write; checks, statuses and **actions read** (D15, §4.5)
   - permissions for setup only: administration, workflows and pages write. *Amended by DEC-18 (2026-12-12): Repository creation is no longer requested, because the user creates new repos on github.com (step 4, spike S01).*

   On return, the editor checks `state` and calls `POST /app-manifests/{code}/conversions`, within one hour of starting. `client_id`/`client_secret` go to the keychain; `pem` and `webhook_secret` are zeroized (DEC-3). *Updated by DEC-18 (2026-12-12): spike S02 confirmed that GitHub accepts a loopback `redirect_url` and that the conversion needs no authentication; no manual code paste. GitHub's app creation and authorize pages don't list the requested permissions, so this step's list is the only place the user sees them before approving.*
3. **Sign in (DEC-2):** web flow with `state` and PKCE `S256` to loopback. The refresh token goes to the keychain; the access token stays in memory. `GET /user` confirms the connection (R2). *Amended by DEC-18 (2026-12-12), spike S02:*
   - the callback carries `iss=https://github.com/login/oauth` (RFC 9207); the editor checks it as well as `state`;
   - GitHub accepts the loopback `redirect_uri` on any port, with the registered callback URL written without a port;
   - refresh tokens are single-use: the editor writes the new refresh token to the keychain before it uses the new access token;
   - the token endpoint reports errors such as `bad_refresh_token` with HTTP 200 and an `error` field, so the editor reads the body, not the status.
4. **Repo (R2).**
   - **Existing:** the user installs the app on the repo at `github.com/apps/<slug>/installations/new`. **PROPOSAL:** no `setup_url`, since its port would be stale; the editor polls `GET /user/installations/{id}/repositories`. The repo must be empty, be an earlier editor site (`.site/build.json`), or have no conflicting paths and the user's confirmation.
   - **New:** a name and visibility (public by default). Choosing private triggers a warning: Pages needs a paid plan, attestations need Enterprise Cloud, push protection needs Secret Protection. *Amended by DEC-18 (2026-12-12), spike S01:* the editor opens a prefilled `github.com/new` link (name, visibility); the user creates the repo there and installs the app on that repo only, then setup continues as *Existing*. The editor never creates repos itself and doesn't request Repository creation. (S01 found that an app user token with Repository creation can create a repo, but an installation can't be saved with zero repos, so the API path would need "All repositories" first.)
5. **Bootstrap (R5)**, one progress row per step, in this order (03 Design 9 follows it, 05 B19):
   1. **Commit A**, pushed to `main` before any ruleset exists: `.github/` (both workflows, `workflows/actions.lock`, the harness), `.gitattributes`, `README.md`, `_source/_site/config.toml`. No `site/` yet: deploy finds no `.site/build.json` and does nothing.
   2. **Repo:** squash merges only, `allow_auto_merge`, `delete_branch_on_merge`, squash title and body from the PR.
   3. **Actions:**
      - only GitHub-owned actions, with `sha_pinning_required` on;
      - **"Require lockfile"** on, so runs use `actions.lock` (05 B3, 04 M15);
      - read-only default token, and Actions can't approve PRs;
      - fork-PR approval for all external contributors.
   4. **Security:** secret scanning and push protection (default-on for new public personal repos); Dependabot alerts on. No `dependabot.yml` and no Dependabot security updates: every dependency in the site repo sits in an editor-owned file, and the editor ships fixes through template upgrades (D17, §4.9).
   5. **Pages:** `POST …/pages {build_type: "workflow"}` (DEC-11). The `github-pages` environment is restricted to `main`. *Updated by DEC-18 (2026-12-12), spike S09: GitHub creates `github-pages` with a `main`-only branch policy when Pages is turned on; the editor verifies it (`GET …/environments/github-pages/deployment-branch-policies`) rather than setting it.*
   6. **Ruleset** `site-main` (§4.7).
   7. **First Save (W1):** the seed `_source/index.md` (`core.spa`) and the lock go through a normal Save (J5), which builds `site/` for the first time. **PROPOSAL:** this Save is the pipeline's end-to-end test; the page must go live before setup continues.
   8. **Custom domain (G2, optional):**
      - Domain verification has no API, so the editor shows the `_github-pages-challenge-<login>` TXT record and links to the profile settings (04 M17 asks for verification first).
      - It shows the DNS records, then calls `PUT /pages {cname}`.
      - It polls `GET /pages/health` and `GET /pages` until the certificate is approved, then sets `https_enforced`.
      - A domain changes only canonical and Open Graph URLs (page-relative URLs elsewhere); the next Save rebuilds the site anyway (D5).
   9. **Drop the setup-only permissions (D14, J7).** The editor guides the user to remove Administration, Workflows and Pages, and verifies the result. Setup ends here. *Amended by DEC-18 (2026-12-12): no Repository creation to remove; no token refresh needed (J7.2).*

**Page-relative URLs (DEC-14 technical choice):** render-core emits page-relative URLs (`../../shared/…`, 01 §3.2 step 5). The same `site/` then works under `https://<login>.github.io/<repo>/` before the domain is live. Only canonical and Open Graph URLs use the configured origin.

### J2 · Building the site from the default SPA (W1, S1, D1–D3)

After setup, the editor opens the root entry in the `core.spa` WYSIWYG editor (hero, layout, footer), and the worker renders the preview (E5). The page works without JavaScript and is enhanced when it runs (D7). Site settings (title, `lang`, domain, citation style B4) are written to `_source/_site/config.toml`. Saving (J5) replaces the seed page. After that, the user can create entries (J3) and install modules (J4).

### J3 · Creating and editing entries with live preview (E5, DEC-10)

1. **New entry:** choose a module and a path. Paths are lowercase, unique, with no leading `_` (*DEC-20 D3: segments of lowercase letters, digits, `-` and `_`; `index` refused at any depth and `shared` at the top level; unique on the case-folded NFC form; at most 200 bytes; 01 §5.1*). `POST /entries` mints the ULID and writes `_source/<path>.md`. *DEC-31 (2026-12-19): render-core's `serialize-entry` writes the new file. An older file without an `id` is listed without one until the author adopts it and picks its module (`POST /entries/adopt`); the editor never guesses the module.* *DEC-35 (2026-12-25): "New entry" opens a blank draft at once: no path is asked for, and the file is `_source/_drafts/<id>/entry.md` (01 §5.1). The author chooses the path in the publish window, under the same rules.*
2. **Edit:** each change goes to the worker as `apply-delta` and renders into the frame; the server is not involved (DEC-10).
3. **Autosave:** a debounced `PUT /entries/{id}` with `If-Match` writes the workspace atomically (§2.1). A 412 (the file changed on disk) asks: mine, theirs, or a text merge against the `main` version.
4. **Media** go next to the entry (R6). Files over 1 MB get a warning (R7, confirmed in DEC-15); files over 100 MB are refused because GitHub rejects them. *DEC-31 (2026-12-19): 100 MiB or more is refused (413), before the body is read when its size is sent. A name that differs from an existing file's only in case is refused, and an upload never replaces a file. An SVG is stored as `editor.sanitize-svg` cleaned it, and the findings name fields, never values.* **Location and camera metadata (D10):** a photo with GPS/location data, owner name or device serials raises a warning at upload with **Strip location and camera data** (lossless; pixels untouched, 01 §3.4). The warning comes back at pre-flight if the author keeps the data.
5. **Draft (D9):** `draft = true` keeps the entry on this machine; it is never committed. Media used only by draft entries stay local too. Marking a live entry as draft takes it offline at the next save (DEC-15). *DEC-35 (2026-12-25): the writer uses **Unpublish** (item 9), which takes the entry offline right away.*
6. **Move:** the ID is kept, and dependent anchors are warned about (TR6). *DEC-31 (2026-12-19): a move carries only the `.md` file. Unless forced, it is refused with the entries that embed it, the media it uses that wouldn't resolve from the new folder, and the entries left under its old folder. Media and child entries don't move, and the old URL 404s on Pages (phases 17 and 19).* *DEC-35 (2026-12-25), replacing DEC-31: the entry's media move with it, nothing is refused for its dependents, and the old address forwards once the move is published (01 §3.2, §5.1). Until then the site keeps the old address.*
7. **Entry states (05 B6):** *unsaved*, *changed since live*, *in review* (in an open save PR), *draft*. *DEC-35 (2026-12-25): shown as two groups, drafts and posts, with a mark only for exceptions (01 §5.1).*
8. **Links to the author's own entries (DEC-35):** the link box stores `entry:ID` (spec §7.9), so the link follows the entry. While its target isn't on the site, readers see plain words. The link comes back with the entry, because every publish builds every page (D5).
9. **Unpublish and Delete (DEC-35):**
   - Both ask first and name the entries that link to the entry or show part of it, drafts included.
   - **Unpublish** moves the entry to the drafts and remembers its address. **Delete** moves the file, and the media only it used, to `state/deleted/<id>/` for 30 days. Restoring gives a draft with the same ID; its address is offered again if it is free.
   - Undo puts everything back for 8 seconds. For a live post the job waits for that time (01 §6.3); then a publish sends only this change.
   - If that publish doesn't finish, the post is still on the site. The entries page says so and offers Try again and Put it back (03 Design 10).
   - The former addresses of the entry stop forwarding. If the entry had taken over another post's old address, that address forwards to the other post again.

### J4 · Installing a module (M2, P5, SEC5)

1. **Install** a `.sitemod` (or `module link`). *DEC-31 (2026-12-19): the API takes the raw `.sitemod` bytes; `module link` answers 501 until phase 26.* Validation (01 §2.1) shows id, version, parent chain, `requires-js`, imports, header keys, contributions, checks and waivers with reasons. The author approves (SEC5). The editor installs, precompiles and transpiles it, and the worker reloads.
2. **Instance:** for contributing or singleton modules (e.g. `core.feed`), the editor offers to create the instance; contributions come only from instances (A5).
3. **Lock (D8):** when an entry first uses the module, `modules.lock` records its id, version, sha256 and source, with parents. The next Save rebuilds the whole site (§2.2) and carries the module's check probes to CI (§4.4).

### J5 · Save and publish (P2, P3, DEC-11, D11)

*Amended by DEC-34 (2026-12-24):* the interface says **Publish** where this document says Save. "Save" stays the name of the step in the documents, the code and the `save/*` branches.

*Amended by DEC-35 (2026-12-25):* a publish names its entries.
- **From the editor** it is the open entry. **Publish changes** on the entries page names every changed post, and the home page and site settings when they changed. **Unpublish** and **Delete** name one entry to remove.
- **Everything else is built from its live version** (§2.3), so unfinished edits in other posts stay on this computer.
- **A draft** gets its address in the publish window. The service checks the address again, moves the file and its media, and removes `draft`. If the publish is discarded, the entry goes back to the drafts.
- **An address that another post is leaving** in the workspace: that post's move goes along, with its live text and none of its other edits.

1. **Build and pre-flight (local; nothing leaves the machine).** `POST /publish` starts a job: a full build of the publish view (D5, D9), validation (any E- diagnostic blocks), policy checks (§2.6), the location/camera metadata scan (D10).
2. **EX3 re-check (iteration 2, DEC-15; not built in iteration 1, where entry files still parse and validate the `excerpts` part per the approved spec):**
   - covers excerpts in the entries this Save changes: parallel, rate-limited per host, 10 s budget, with the rest queued for "check sources";
   - each excerpt comes back *changed* (diff; Update/Keep), *disappeared* (Keep/Remove) or *fetch error*;
   - never blocks; Update edits the entry before the commit.

   The entry keeps `captured-at` (the "as of" label); check status lives in local `state/excerpts/`, so re-checks never change the source (05 B14).
3. **Local responsive checks (D11, 01 §7.6).** The host UI runs the in-page probes on every page whose output changed, at the seven P6 widths, in the author's browser. Findings stop the Save with **Keep editing** (the job ends `stopped-locally`) or **Push anyway**. **Push anyway** is never one click: it opens a confirmation (what was found, Confirm / Cancel), and only a confirmed push continues to the commit (DEC-15; CI's result stays authoritative).
4. **Dialog** (03 Designs 10 and 11): the entries this publish names (*DEC-35; it no longer counts drafts and unused files*); metadata warnings with Strip; size warnings; local check results; the confirmed Push anyway choice when local findings exist; and the notice: *"This version goes to your public GitHub repository right away, before the checks finish. If the checks fail, it stays visible in the pull request, even after Discard."* (D11, 04 M12c; the private-repo wording drops "public").
5. **Progress** (01 §6.3): commit → push → pr → checks (per engine and shard) → merged → deployed → **live**. **PROPOSAL:** "live" means each changed page fetched with `?v=<hash>` returns the built bytes.
6. **After the merge,** GitHub deletes the branch and local `main` moves to the squash commit.

### J6 · Failed checks (DEC-13, D12, D13, D15)

1. **Panel:** failing findings by page × engine × viewport × criterion, each marked waivable or not, with screenshots downloaded through Actions: read (D15, §4.5) and the run link. Without screenshots (artifact expired, download failed) the panel shows the text report. The live site is untouched.
2. **Keep editing:** the PR stays open with auto-merge on. Each finding links to its entry (through `.site/build.json`) and its P6 preview preset.
3. **Save again:** pre-flight runs again, then a fresh commit on `origin/main` is force-pushed with lease to the same branch (D12). The concurrency group cancels the stale run, auto-merge is re-enabled with the new `expectedHeadOid`, and it completes once the checks pass.
4. **Discard (DEC-13, D13):** closes the PR and deletes the branch. The entries the save covered **revert to their live versions**; entries that were new in the save are removed from the workspace (*DEC-35: they go back to the drafts instead*). The pre-discard versions are kept in the local ref `refs/camilla/discarded/<job>` for **30 days**. The confirmation says that the pushed version stays reachable through the closed PR (RR2, 05 B18).
5. **Recover (D13):** *Recently discarded* lists the discards of the last 30 days. Restore writes their entries back into the workspace as *changed since live*; an entry changed since the discard asks mine, theirs or merge. Restoring publishes nothing. *DEC-35 (2026-12-25): the list is called "Recently deleted" and also holds deleted entries (J3.9).*
6. **Couldn't complete** is a separate state, not a failure (§2.5 timeouts). **Run again** creates a fresh commit with the same tree and force-pushes it; this is the one exception to "an unchanged tree makes no commit" (05 B35). It needs only Contents: write.

### J7 · Permissions: step-down and re-request (R5, DEC-2, D14, D15)

One list for every doc (05 B11, as decided by D14):

| Permission | At setup | After setup | Requested again for |
|---|---|---|---|
| Metadata: read | yes | kept | — |
| Contents: write | yes | kept | — |
| Pull requests: write | yes | kept | — |
| Checks: read · Commit statuses: read | yes | kept | — |
| Actions: read | yes | kept (D15) | — |
| Administration: write | yes | **dropped** | repo settings and ruleset changes; with Pages, a domain change (the Pages API needs both) |
| Workflows: write | yes | **dropped** | template upgrades (§4.9) |
| Pages: write | yes | **dropped** | custom domain or Pages settings |

1. **Detect:** each editor release declares a versioned permission set (kept and per-task). The editor compares it with the installation's `permissions` (`GET /user/installations`) and reads `X-Accepted-GitHub-Permissions` on any 403. `GET /api/v1/github/permissions` exposes the result to the UI.
2. **Step-down:** at the end of setup, and after each task that needed a re-grant, the editor asks the user to set the dropped permissions to *No access* at `github.com/settings/apps/<slug>/permissions`. Removal takes effect immediately and needs no approval. The editor polls until the installation shows the reduced set. *Amended by DEC-18 (2026-12-12), spike S02 appendix B: the change also applies at once to the token already in use, so no refresh is needed.* If the user skips it, a persistent notice and `doctor` flag the elevated permissions (04 M13).
3. **Re-request:** when a task needs a dropped permission (template upgrade, domain change, settings change), a dialog says which permission, for what, and for how long. The user adds it on the app's settings page, then approves it on the installation (until then, installations keep the old permissions). The editor polls, runs the task, and returns to step 2. *Amended by DEC-18 (2026-12-12): confirmed by spike S02 appendix B; the approved permission applies to the token in use, so no refresh is needed. A git push that needs a missing permission is refused per ref (for Workflows: "refusing to allow a GitHub App to create or update workflow … without `workflows` permission"), which also starts this flow.*
4. **Script path:** `camilla doctor --permissions` prints and verifies those steps. **PROPOSAL:** `doctor --re-register` reruns the manifest flow with the new set and installs the new app on the repo; the user deletes the old one. No API edits an app's registration (confirmed from GitHub's docs, DEC-18, spike S02 appendix A).

### J8 · Recovery after a crash or restart

1. **Process:** a lock file plus a socket keep one instance; a stale lock is taken over. *DEC-31 (2026-12-19): the lock and socket are per data folder, in `<data>/run/`, so a `CAMILLA_DATA_DIR` run has its own instance. The OS releases the lock when the process exits, however it exits, so no lock is stale; a stale socket file is replaced, and boot files a crash left are deleted at the next start. A second process takes the lock before it opens the store, so it never deletes temp files under a running instance.* `LocalFs` writes are atomic, and leftover temp files are deleted (*DEC-20 D5, D6: temp files live only in `<data>/tmp/`, and only the store's own are deleted; a marker file claims the data folder, 01 §5.3*).
2. **Workspace:** autosave writes the workspace atomically, and it is the draft store (05 S7), so there is nothing to reconcile. At most one autosave interval (about 1 s) of typing is lost; an optional OPFS cache could cover it (DEC-13).
3. **Git, jobs, auth:** fetch `origin` and reconcile `main` (§2.4). Unfinished jobs resume from their journal (§2.5). Discarded-save refs older than 30 days are pruned. A dead refresh token reruns only sign-in.
4. **New machine:** "Connect existing site" re-registers the app (secrets can't be recovered), clones the repo and installs the locked modules. An open `save/*` PR is offered as "continue the unfinished save", with its `_source/` checked out into the workspace; this is DEC-13's cross-machine store. **Drafts and discarded saves stay on the machine that made them** (D9, D13); the editor says so and points to the data directory for backups.

---

## 2. Pipeline

### 2.1 Local state (DEC-13, E4)

| Where | Holds | Written |
|---|---|---|
| Store `workspace/` | git working tree: `main` plus the author's edits, drafts included; DEC-13's server-side draft store (05 S7) | autosave (temp + rename) |
| local refs `refs/camilla/discarded/<job>` | pre-discard versions of the entries a Discard reverted, on top of the save commit; never pushed | Discard; pruned after 30 days (D13) |
| `<data>/git/`, outside every namespace | the git directory; its working tree is `workspace/` (DEC-20 D5) | git2 |
| `state/jobs/<job>.json` | publish journal (§2.5) | each stage |
| `state/preferences.json` | *DEC-34:* the editor's light/dark choice, whether the Markdown pane is open, and (*DEC-35*) whether single-key shortcuts are on | when the author changes one |
| `state/deleted/<id>/` | *DEC-35:* a deleted entry, the media only it used, and the time | Delete; hidden after 30 days; removed once the editor has found it overdue on 7 more days |
| `state/excerpts/` | iteration 2: excerpt `last-checked` and status (B14) | re-check |
| `state/audit/<ulid>.json` | *DEC-31:* one audit record per event (04 T1.5): module install and delete, logout; publish, setup and permission events with their phases | once, create-only; never changed or deleted |
| `<data>/run/`, outside every namespace | *DEC-31:* `instance.lock`, the owner-only socket `api.sock`, and boot files `boot-<16 hex>.html` (0600) | `camilla open` and `serve`; boot files deleted when used or expired |
| `<data>/logs/`, outside every namespace | *DEC-31:* `editor.log`, redacted (0600, 10 MiB plus one older file) | the running service |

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
  S->>St: workspace/_source/...: temp + rename
  S-->>UI: 200 + ETag; change feed snapshot.delta (own echo ignored)
```

### 2.2 Builds: full rebuild on every Save (D5)

`engine::build(&Store, Profile::Publish)` (01 §8) serializes the publish snapshot (drafts absent, D9), loads it into a fresh `render-core.wasm` instance, renders **every** instance in the publish view, assembles each page, writes the host outputs (`index.json`, `fragments.json`) and executes the copy plan. `site/` is always the exact output map, so moved or deleted entries leave no orphans, and a module that fails to render fails the build (no stale page can reach the site). Estimated 2–4 s for 200 entries, to be measured; media are reused git blobs. *Amended by DEC-30 (2026-12-19):* built in `engine` (01 §8). Entries render in file order, one after another on one module host; parallelize only after measuring (D5). The host writes a page's aux files and `index.json` only after its assembly succeeded. Any error fails the build, and nothing is written. An `.svg` is published as the `svg` profile writes it, so it is a new blob. `camilla build <workspace> --out <dir>` runs the same build on a plain folder, with the modules in the data folder. `<dir>` must be empty or marked by `.camilla-build`, must not overlap the workspace or the data folder, and is replaced in whole by two renames.

*Amended by DEC-35 (2026-12-25):* the build reads a composed source: the live `_source/` with this publish's entries on top (§2.3), through the same `Store` interface. It also writes the forward pages (01 §3.2). They count as output like any page, so one that is no longer needed disappears with the next publish.

**Later: incremental builds** (only once a Save's build is measured above about 10 s). Start from a **dirty set** (entries whose blob differs from the base commit, plus media, config and the lock), re-render everything reachable through reverse edges recorded during rendering, and stop at any re-render whose value didn't change (early cutoff). Edges: page → own entry; page → (entry, anchor) for transclusion copies; page → query result summaries; page → asset bytes; page → contributing instance's manifest; instance → locked module chain; in iteration 2, composite → member `main`. A full build would still run after any version change, a `config.toml` change, or on request, and framework CI would assert incremental == full, byte for byte.

### 2.3 Commit composition (R3, R4, R6, D9, D12)

`publish::save` writes git objects with **git2** and builds the tree in memory, without touching the index or the working tree. The commit's only parent is a freshly fetched `origin/main` (D12).

| Path | Source |
|---|---|
| `_source/**` | the **publish view**: published entries, the media they use, and `_source/_site/**` (config, lock). Drafts, media only drafts use and unreferenced files stay local (D9) |
| `site/**`, `.site/build.json`, `.site/check-plan.json`, `.site/checks/**` | build |
| `.github/**`, `.site/templates.json` | `origin/main`, except in template-upgrade PRs (§4.9) |
| anything else | `origin/main` (the user's own files) |

A tree equal to `origin/main`'s produces no commit ("nothing to publish"), except for **Run again** (J6.6, 05 B35). The message is `Save: <n> entries (<paths>)` with trailers `Camilla:`, `Render-Core:`, `Source-Tree:` and `Job:`. The author is the user's noreply identity, and GitHub signs the squash merge. *Amended by DEC-30 (2026-12-19):* `_source/**` also carries every `_source/` file a page's copy plan published, such as media a module resolved through `assets.resolve` (01 §3.4).

*Amended by DEC-35 (2026-12-25):* `_source/**` is composed for each publish, in this order:
1. `origin/main`'s `_source/`: what is live.
2. The entries of a publish that is still being checked, as they were sent (§2.5).
3. This publish's entries from the workspace, with the media they use; a removed entry's file and the media only it used are left out.
4. For an address another post is leaving: that post's live text at its new path, with the new `aliases`.

`config.toml` comes from the workspace only with "Publish changes", or when nothing is live yet. `modules.lock` always comes from the workspace, because the editor renders with the modules installed there. The publish view then runs on the composed source, so its rules on drafts still decide what is carried.

**git2 for all git work (DEC-14 technical choice, 05 S13, B1):** fetch, objects, tree building and push, with an in-process credential callback so the token is never in a URL or argv. gitoxide can't push yet (06 #39); revisit when it can. The Git Data API is no substitute, because content creation is limited to about 80 requests per minute. The push names exactly one ref (`refs/heads/save/…`); `refs/camilla/*` are never pushed. *Amended by DEC-18 (2026-12-12), spike S06: git2 is built with its `https` and `vendored-openssl` features, so release binaries link OpenSSL statically (with `https` alone, macOS builds link Homebrew's `libssl` dynamically). The lease is enforced in git2's `push_negotiation` callback, which compares the remote tip with the expected one before any data is sent.*

### 2.4 Branch → PR → auto-merge → deploy → cleanup

**Branches:** `save/<yyyymmdd-hhmmss>-<rand4>`; template upgrades use `camilla/templates-v<N>` (§4.9). **Each Save (D12, 05 S8):**
1. Compose one commit on the freshly fetched `origin/main` (§2.3).
2. `push --force-with-lease`: to a new branch (the lease requires that it doesn't exist), or to the open save branch (the lease expects the tip the editor last pushed).
3. Find or create the PR.
4. Enable auto-merge with `SQUASH` and the new `expectedHeadOid` (re-enabled after every force-push). *Updated by DEC-18 (2026-12-12): spike S06 confirmed that auto-merge survives a writer's force-push; re-enabling for the current head is a no-op, so it stays as a guard.*

A PR that falls behind `main` under strict checks recovers the same way: the next Save (or Run again) composes on the new `main`. There are no two-parent commits and no recomposition rules. Remote `_source/` edits (from github.com, or later E3) are merged into the workspace file by file first, and the author resolves any conflicts.

```mermaid
sequenceDiagram
  autonumber
  actor A as Author
  participant UI as Host UI
  participant S as Editor service
  participant G as GitHub (git + REST/GraphQL)
  participant C as Actions: site-checks
  participant D as Actions: site-deploy
  participant P as Pages
  A->>UI: Save
  UI->>S: POST /publish
  S->>S: full build, validate, policy, metadata scan
  S-->>UI: job local-checks (build id, changed pages)
  UI->>UI: in-page probes at the P6 widths
  UI->>S: local-results (push)
  S->>S: fresh commit on origin/main, journal
  S->>G: push --force-with-lease save/...
  S->>G: find-or-create PR
  S->>G: enablePullRequestAutoMerge(SQUASH, expectedHeadOid)
  G->>C: pull_request opened/synchronize
  loop until conclusion or timeout (conditional polling)
    S->>G: GET commits/{head}/check-runs
    S-->>UI: job checks (engine, shard)
  end
  C->>G: site-checks success + report check run
  G->>G: squash-merge, delete branch
  G->>D: push to main
  D->>P: verify, upload, attest, deploy-pages
  S->>G: PR merged? deploy run on merge SHA done?
  S->>S: move local main
  S->>P: GET changed pages ?v=hash until bytes match
  S-->>UI: job live
```

**After the merge,** local `main` and the index move to the squash commit (its tree equals the save tree). Only `site/`, `.site/` and `.github/` are checked out, so later `_source/` edits and drafts stay in the workspace. **Cleanup:** `delete_branch_on_merge` handles merged branches; Discard deletes the ref. At start, the editor prunes `save/*` branches whose PRs closed more than 7 days ago, never one with an open PR, and local discarded refs older than 30 days.

*Amended by DEC-20 D5 (2026-12-13):* checkouts write the working tree outside the store's checks, so git2 opens the repo at `<data>/git/` without searching parent folders and sets `core.symlinks=false`, `core.protectNTFS=true` and `core.protectHFS=true`.

### 2.5 Idempotency, concurrency, partial failure, retries, timeouts

**Concurrency:** one publish job per repo (mutex plus `state/publish.lock`; all tabs share the server). A Save during a job:
- before the push: coalesces (at most one queued, using the latest workspace);
- during checks or after a failure: becomes the next fresh commit on the same branch; the old job ends `superseded`;
- between merge and deploy: waits, then starts a new branch from the new `main`.

*Amended by DEC-35 (2026-12-25):* the next commit on the same branch carries the entries of the publish being checked, as they were sent, and the new ones, so neither is lost. After a failure, the failed entries are left out unless they are published again: a post keeps its edits as *changed since live*, and an entry that was never live goes back to the drafts. A failing post therefore never holds up an Unpublish.

| Step | Idempotency guard | On failure |
|---|---|---|
| commit | commit id journaled before the push; reused on resume | recompose on a fresh `origin/main` |
| push | lease (new branch must not exist; open branch must be at the last pushed tip) | lease rejected: fetch, recompose, push again. GH013 (push protection): stop and show the secret. *DEC-18: not tested (GitHub documents no safe trigger); match `GH013` and the `Repository rule violations` line, not an exact layout* |
| PR | `GET /pulls?head=<owner>:<branch>&state=open` first | retry |
| auto-merge | `expectedHeadOid`; no-op if already on for this head | PR already mergeable: `PUT /pulls/{n}/merge`, squash, `sha` guard. *DEC-18 (spike S06): a stale `expectedHeadOid` returns a GraphQL `UNPROCESSABLE` error, handled like a lost lease; a stale `sha` returns 409. The direct merge also applies when a PR is `CLEAN` with auto-merge on and the head's checks have passed, but it hasn't merged* |
| checks | read-only polling | `failure` → J6; `cancelled`/`timed_out` → couldn't complete |
| deploy | convergent | show the run link (re-run on github.com); the next deploy heals it |
| discard | an already-closed PR or a 404 on the ref counts as success; the local revert and the discarded ref are written first | retry |

**Timeouts → couldn't complete (DEC-14 technical choice, 05 B3).** The job never waits forever:
- no `site-checks` check run on the head within 10 min of the push (for example a stale lockfile gives `startup_failure`, or Actions is down);
- checks not concluded within 60 min;
- no successful `site-deploy` run on the merge commit within 20 min of the merge;
- changed pages not serving the built bytes within 10 min of the deploy.

Each ends as `couldnt-complete {reason}` with the run link where there is one. Run again applies to the first two.

**Retries:**
- network errors and 5xx: backoff with jitter, at most 5 times;
- secondary rate limit: wait for `retry-after`;
- 401: refresh once, then ask the user to sign in again; a refresh answered with HTTP 200 and `error` (for example `bad_refresh_token`) also means signing in again (DEC-18);
- 403 with `X-Accepted-GitHub-Permissions`: start the re-request flow (J7);
- 422: shown to the user, not retried.

**Polling:** conditional requests every 10 s during checks, 30 s otherwise. The user token's budget is 5,000 requests per hour.

### 2.6 Local pre-flight vs Actions

| Check | Local pre-flight (before the push) | Actions (authoritative) |
|---|---|---|
| render-core and module diagnostics, annotation spec, sanitizer policy (E-POLICY), duplicate IDs | yes, blocks | no (needs the modules) |
| links and assets resolve; check plan valid (every waiver has a reason; no waiver of non-waivable checks) | yes, blocks (*DEC-35:* a link to an entry that isn't on the site is a warning, because the page shows plain words, spec §7.9) | re-checked (§3.3, §4.4) |
| drafts left out of the SiteIndex and the commit (D9) | by construction (publish view) | — |
| location/camera metadata in images (D10) | warning with a lossless strip (field-level, all four formats; DEC-19, S12) | — |
| secret patterns (`ghu_`, `ghr_`, `github_pat_`, private keys) | yes, blocks (localhost-security C.3) | GitHub push protection |
| file sizes (≤ 100 MB, warning at 50 MB; `site/` < 1 GB); paths (no symlinks; dotfiles only in `site/.well-known/`) | yes, blocks | lint |
| responsive checks (P3–P8, DEC-12) | in-page probes in the author's browser, on pages whose output changed, at the seven widths (01 §7.6). Criteria 3–10, 12 and module checks stop the Save (Keep editing / confirmed Push anyway); 1 and 11 advisory; 2 CI only (confirmed by DEC-19, S08) | **required**, every page, three engines (§4.2, D16) |
| EX3 source re-check (iteration 2) | not in iteration 1 | no |

*Amended by DEC-30 (2026-12-19):* the build checks sizes in MiB: `E-MEDIA-SIZE` for a file of 100 MiB or more, `W-MEDIA-VERY-LARGE` over 50 MiB, `W-MEDIA-LARGE` for an image in `site/` over 1 MiB, and `E-SITE-SIZE` when `site/` reaches 10⁹ bytes. It warns `W-MEDIA-METADATA` for each carried image with location, owner or camera metadata. Links and case twins under `_source/` are left out (`W-SOURCE-REFUSED`), and a page that uses one fails the build.

---

## 3. What's stored in GitHub

### 3.1 Repo tree

```text
<repo>/
├── README.md                    # written once at setup, then user-owned
├── .gitattributes               # site/** -text -diff linguist-generated; _source/**/*.md eol=lf
├── _source/                     # R4: published source only (R3 as amended by D9)
│   ├── _site/config.toml        # url (DEC-20 D10), title, lang, citation style, default image, slot overrides
│   ├── _site/modules.lock       # D8: id, exact version, sha256, source per module (+ parents)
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
    ├── workflows/actions.lock   # workflow lockfile, shipped with the templates (05 B3)
    └── site-checks/             # vendored harness: package.json, package-lock.json, harness.mjs, verify.mjs, probes/
```

Media that R6 copies from `_source/` into `site/` are **the same git blobs**, so the copy costs no repo space. *Amended by DEC-30 (2026-12-19):* except an `.svg`, which is published as the `svg` profile writes it. `site/shared/` also holds `media/`, with the default image as `<name>.<hash12>.<ext>`; module assets under `m/<module>/<ver>/` keep their names, and library files are `lib/<module>/<name>.<hash12>.<ext>`. Pages limits: the repo is recommended to stay under 1 GB, the published site must be under 1 GB, and a deployment times out after 10 minutes.

### 3.2 Not stored

| What | Where it lives instead |
|---|---|
| tokens, client secret | memory or the keychain (DEC-2) |
| app private key, webhook secret | discarded at registration (DEC-3) |
| draft entries, media only drafts use, unreferenced files under `_source/` | the local workspace (D9) |
| discarded saves | local refs, 30 days (D13) |
| deleted entries | local `state/deleted/`, 30 days (DEC-35) |
| job journal, excerpt check status (iteration 2) | local `state/` (§2.1) |
| module packages, `.cwasm`, browser transpiles | per-user `modules/` and `cache/`; the repo has only the lock (D8) |
| preview snapshot, session | memory only |
| raw HTML of other sites | iteration 2: never stored; only the sanitized copy (EX4) |
| screenshots, traces, full reports | Actions artifacts, kept 14 days |

### 3.3 How CI verifies `site/` without the editor

`verify.mjs` needs only Node built-ins and `git`. Both workflows run it.

1. **Provenance:** `git rev-parse HEAD:_source` = `build.json.source_tree` and `HEAD:site` = `site_tree`. So the output was built from exactly this source, and nobody edited `site/` by hand.
2. **Integrity:** the sha256 of `modules.lock` and `check-plan.json` match; plan entries and pages correspond one to one.
3. **Policy lint:**
   - scripts only from hashed `shared/` files and the runtime; no `on*` or `javascript:`;
   - internal URLs resolve (page-relative); no subresources from other origins;
   - file types, sizes and dotfiles as in §2.6.

*Amended by DEC-35 (2026-12-25):* forward pages aren't in the check plan. `build.json` lists them under `forwards`, and `verify.mjs` checks that each is in that list, has no script, and points with a page-relative URL to a page of the site. The harness doesn't open them, since they leave at once (amends D16). The framework's CI checks the template at the seven P6 sizes.

**No CI rebuild check in iteration 1 (DEC-14 D18).** Hash verification is all CI does. Later option: when every locked module is built-in, CI could download the pinned `camilla` release, verify its attestation (§5.3), run `build --verify` and diff against `site/`, relying on byte-determinism (01 §3.6). The gap it would close is 04 RR4.

### 3.4 Reproducibility

`.site/build.json` is deterministic itself: no timestamps.

```json
{ "schema": 1, "editor": "0.4.1", "render_core": "0.4.1", "host_api": "site:module@0.1.0",
  "katex": "0.18.10", "source_tree": "<git tree id>", "site_tree": "<git tree id>",
  "modules_lock_sha256": "…", "check_plan_sha256": "…",
  "pages": { "blog/on-margins/": { "entry": "01jfz3…", "module": "core.blog@1.2.0",
             "resources": ["shared/rt/ann-focus.ab12cd.js"] } } }
```

The lock pins each module's exact version and package sha256, parents included. Built-ins keep their own semver and record the editor that ships them: `{id = "core.blog", version = "1.2.0", source = "builtin", editor = "0.4.1"}` (05 B20). **PROPOSAL:** pages carry `<meta name="generator" content="camilla 0.4">` (major.minor only, so patch releases don't rewrite every page). The same source tree, lock and editor version always produce the same `site/` tree id; framework CI checks this on three OSes (01 §3.6).

*Amended by DEC-20 D9 (2026-12-13):* built-in rows keep `sha256` too, the embedded package's hash, as 01 §2.2 has it. A Save is refused while any entry uses a dev-linked module, which has no lock row.

*Amended by DEC-30 (2026-12-19):* built with this shape. `source_tree` is the git tree id of the carried `_source/` files and `site_tree` that of `site/`, both computed with `sha1` (git2 comes with phase 24); `render_core` is the editor's version. `.site/check-plan.json` is `{"schema": 1, "pages": […]}`. Neither file holds diagnostics. Framework CI's `determinism` job builds the site fixtures on three OSes (01 §3.6). *Amended by DEC-35 (2026-12-25):* `build.json` also has `"forwards": {"posts/year-end-pictures/": "posts/2025-year-end-pictures/"}`.

---

## 4. GitHub workflows and repo settings

### 4.1 Check harness: Playwright (TypeScript)

| Option | Chromium | Firefox | WebKit on Linux runners |
|---|---|---|---|
| **Playwright** | yes | yes (Playwright-built Firefox) | yes (Playwright-built WebKit) |
| chromiumoxide (Rust, CDP) | yes | no | no |
| fantoccini/thirtyfour (Rust, WebDriver) | yes | geckodriver | no (`safaridriver` needs macOS runners) |

**Decision: Playwright.** It is the only option that meets P8 on Linux runners, with one API for viewport, DPR, touch, network interception, screenshots and video. G5 (Rust) targets the framework. Playwright ships its own builds of Firefox (which "relies on patches") and WebKit (derived from WebKit main), which meets P8's "each browser's engine". Reports record exact engine versions, and template releases track Playwright releases.

**Where it lives (05 B21).** The harness is the `ui/site-checks` package in the framework repo (01 §1.2), built and locked there, where the pnpm policies of 04 M21 apply. Each template version vendors the compiled `harness.mjs`, `verify.mjs`, the in-page probes and an npm `package-lock.json` whose only dependency is `playwright`. Site CI runs `npm ci --ignore-scripts` inside the digest-pinned Playwright image of the same version. The probes are plain in-page JS: CI injects them with `addInitScript`, and the local pre-flight runner reuses them (01 §7.6).

### 4.2 `site-checks.yml` (PRs into `main`)

```yaml
# Managed by camilla (template site-checks v<N>)
name: site-checks
on:
  pull_request: { branches: [main] }
permissions: {}
concurrency:
  group: site-checks-${{ github.event.pull_request.number }}
  cancel-in-progress: true            # a re-save supersedes the stale run (DEC-13, D12)
jobs:
  plan:
    runs-on: ubuntu-24.04
    timeout-minutes: 10
    permissions: { contents: read }
    outputs: { matrix: "${{ steps.plan.outputs.matrix }}" }
    steps:
      - uses: actions/checkout@<40-char-sha> # v7
        with: { fetch-depth: 0, persist-credentials: false }
      - run: node .github/site-checks/verify.mjs --base "$BASE"
        env: { BASE: "${{ github.event.pull_request.base.sha }}" }
      - id: plan                      # every page × 7 viewports, split into shards (D16)
        run: node .github/site-checks/harness.mjs plan >> "$GITHUB_OUTPUT"
  responsive:
    needs: plan
    if: needs.plan.outputs.matrix != '[]'
    strategy: { fail-fast: false, matrix: { include: "${{ fromJSON(needs.plan.outputs.matrix) }}" } }
    runs-on: ubuntu-24.04
    container:
      image: mcr.microsoft.com/playwright:v<ver>-noble@sha256:<digest>   # digest-pinned (B21, 04 M15)
      options: --user 1001
    timeout-minutes: 30
    permissions: { contents: read }
    defaults: { run: { working-directory: .github/site-checks } }
    steps:
      - uses: actions/checkout@<sha> # v7
        with: { persist-credentials: false }
      - run: npm ci --ignore-scripts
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
      - uses: actions/checkout@<sha> # v7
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

- **Aggregator with `if: always()`:** without it, a skipped required job could let a failure through. It fails unless `plan` succeeded and `responsive` succeeded (or was skipped because the site has no pages). There are no path filters: a skipped workflow leaves its required check pending.
- **Pinning:** action SHAs plus `.github/workflows/actions.lock` with "Require lockfile" (§4.8). A stale lockfile makes the run fail to start; the editor's 10-minute timeout turns that into *couldn't complete* (§2.5).
- **Browsers:** the digest-pinned image replaces `setup-node`, the browser cache and `playwright install --with-deps` (05 B21, S12). The image's Playwright version matches the lockfile's.
- **Scope (D16): every page, every Save, while the site is small.** 3 engines × shards of about 100 page-viewport pairs, at most 10 shards per engine; jobs beyond the plan's concurrency limit queue. **Revisit** when a Save's checks take more than about 15 minutes (estimate: around 150–200 pages). The fallback, which needs the user's sign-off, is the former affected-set plan: pages whose HTML, `resources` or plan entry changed, plus the root page, the whole site after any `.github/**` or `.site/checks/**` change, and a scheduled full run.
- **Static server:** the harness serves `site/` like Pages does (`dir/` → `index.html`, `dir` → 301, 404s, MIME types). Requests to other origins are aborted and recorded.

### 4.3 Measuring the DEC-12 criteria (P4, P6, P7)

**Per page and P6 viewport:** a fresh context with viewport, `deviceScaleFactor` and, on tablets and phones, `hasTouch`. *Settled by DEC-19 (2026-12-13), spike S17: the same settings in all three engines, with `isMobile` off (it suppresses Chromium's layout-shift entries and hangs Firefox's rotation swap on wide pages); a page without a meta viewport is caught by the criterion 6 lint instead.* Load, then wait for fonts and tx-refresh (math is pre-rendered at build, DEC-17, so there is no KaTeX-ready wait), then a scripted scroll, a resize and an orientation swap, then measure. A failure is retried twice: 2 of 3 failing fails; 1 of 3 is reported as *flaky*.

**One number ↔ id table (05 B12).** Manifests, check plans and reports use the id; the UI shows both.

| # | id | Criterion | Method (CI) | Local pre-flight |
|---|---|---|---|---|
| 1 | `layout-shift` | layout shift ≤ 0.1 | Chromium: `layout-shift` session windows (load, scroll, resize). Firefox/WebKit: probe computing impact × distance from rAF-sampled rects, with the same session windows; threshold CLS > 0.11 "approx." (DEC-19, S10) | advisory (one frame at a time; Chromium's native value counts only when the approximation agrees, DEC-19) |
| 2 | `blank-screen` (**non-waivable**) | blank or unstyled frames | frames during load: near-uniform after first paint; sentinel CSS property missing at first paint; font-swap reflow | CI only |
| 3 | `overlap` | unintended overlap | intersecting text `Range` rects and replaced-element boxes (excluding ancestors, exemptions, declared overlays), at several scroll positions | yes |
| 4 | `horizontal-overflow` | page wider than viewport | `scrollWidth > innerWidth`; culprit = outermost protruding element outside `overflow-x: auto/scroll` | yes |
| 5 | `clipped-content` | clipped content | `overflow: hidden/clip` text boxes whose scroll size exceeds the client size | yes |
| 6 | `small-text` | text too small on phones | computed size < 12 CSS px on phones (configurable); lint: no `<meta name="viewport" content="width=device-width">` (DEC-19, S08, S17) | yes |
| 7 | `tap-targets` | tap targets | < 24×24 CSS px without WCAG 2.2 SC 2.5.8 spacing; inline links exempt | yes |
| 8 | `media-size` | distorted or unsized media | no width/height or aspect ratio; ratio > 1% off natural without `object-fit` | yes |
| 9 | `resize-rotation` | breaks after resize or rotation | swap w↔h and back; re-run 1, 3, 4. A swap whose `resize` event never arrives is inconclusive, not a pass; `resize` events with no size change are ignored (DEC-19) | yes (width swap) |
| 10 | `hidden-under-fixed` | content under fixed/sticky elements | navigate to each `#id` target (incl. AN19 notes); `elementFromPoint` at the target's top | yes |
| 11 | `jank` | main-thread tasks > 50 ms | Chromium: `longtask` entries over 50 ms; Long Animation Frames only to attribute the script. Firefox/WebKit: a 10 ms timer heartbeat, gap > 60 ms "approx." (rAF gaps miss tasks before first paint; DEC-19, S10) | advisory (one frame at a time) |
| 12 | `broken-resources` (**non-waivable**) | broken resources | `requestfailed`, HTTP ≥ 400, console errors, `pageerror`, `naturalWidth == 0`, blocked off-origin requests; lint: off-origin URLs in the built page (DEC-19, S08) | yes (in-page signals, with the pre-flight route's `crossorigin` and CSP changes, 01 §7.6, plus the off-origin lint) |
| 13 | `blog-wide-math` | wide formulas scroll in their own box | `core.blog` probe (§4.4) | yes |
| 14 | `blog-margin-notes` | notes aligned, not overlapping, reachable on narrow screens | `core.blog` probe | yes |
| 15 | `blog-focus-shift` | focus causes no layout shift | `core.blog` probe | yes |
| 16 | `blog-render-complete` | no raw LaTeX left after the build's KaTeX pre-render, counting `.katex-error` elements as raw LaTeX (DEC-17); transcluded fragments fill reserved space | `core.blog` probe; a perturbed `fragments.json` forces a swap | yes |

**CONFLICT (fidelity, P8 vs DEC-12 1 and 11):** only Chromium implements Layout Instability and Long Animation Frames. In Firefox and WebKit, criteria 1 and 11 are approximations: calibrated against Chromium in the harness suite (§5.1) and labelled "approx." in reports. *Updated by DEC-19 (2026-12-13), spike S10: on the calibration pages the layout-shift approximation is within −0.002 to +0.032 of Chromium's value, and the timer heartbeat agrees with Chromium's long tasks on 45 of 45 runs; the S10 calibration pages seed the harness suite.*

### 4.4 Module checks, waivers, non-waivable checks (P5)

- **Module checks (P5b, PROPOSAL).** A module package may ship `checks/<id>.js`, a pure in-page probe `(ctx) => Finding[]` with no Node access. The build copies the probes of every locked module into `.site/checks/<module>/<version>/`, so CI can run them without the editor. Checks 13–16 ship this way. Under SEC5, a probe is trusted as much as its module. *Added by DEC-19 (2026-12-13), spike S17: probes detect touch devices with `matchMedia('(pointer: coarse)')`, not `navigator.maxTouchPoints`, which stays 0 in Firefox and WebKit under emulation.*
- **Plan (01 §3.2 step 8).** For each page: the checks by id, page-wide waivers `{check, module, reason}` and element exemptions `{check, selector, module, reason}`. Exemptions exist **only in the plan**; no attribute marks exempt elements (05 B13).
- *Amended by DEC-20 D8 (2026-12-13):* the baseline is criteria 1–12; 13–16 are `core.blog`'s probes. A module's added check ids match `[a-z][a-z0-9-]{0,63}`, don't reuse 1–16 and are unique in its chain, so a probe file under `.site/checks/` can't pose as a baseline check. A waiver without `scope` is page-wide; `scope = { selector }` is an element exemption.
- **Outcomes.** Each finding is *waived* (reported with module and reason), *exempt* (the element matches a plan selector) or *failing*. Contributions can't waive page-wide (01 §3.2).
- **Non-waivable checks (P5e).** Checks 2 and 12 are hard-coded in the harness. A plan that waives either one fails as `invalid-waiver`, even though install-time validation should already have rejected it.

### 4.5 Reporting back to the editor (DEC-13, D15)

The `site-checks` job creates a **`site-checks report`** check run on the PR head:

| Field | Content |
|---|---|
| `output.summary` | markdown grid per engine: viewports × criteria, with failing page counts (05 B17) |
| `output.text` | JSON (`site-checks-report/1`, ≤ 65,535 chars, `truncated` flag). Per finding: page, entry ID, engine, viewport, criterion id and number, waivable, value, threshold, selector, screenshot names |
| annotations | at most 50 per request; one per failing entry, on `_source/<path>.md` |
| `details_url` | the run |

The editor reads it with **Checks: read** and polls `GET …/commits/{head}/check-runs` for per-job progress (e.g. `responsive (webkit, 2)`). With **Actions: read** (DEC-14 D15, kept after setup, J7) it downloads the `results-*` artifacts: screenshots, the full JSON and traces, for the failed-check panel. *Updated by DEC-18 (2026-12-12), spike S07: Actions: read suffices. The editor lists `GET …/actions/runs/{run_id}/artifacts` and downloads `GET …/actions/artifacts/{id}/zip`, which answers 302 to a blob-storage host with a signed URL valid for 1 minute. The editor follows it without the token, redacts its query string in logs (04 M2), checks the zip's sha256 against the artifact's `digest`, and unpacks it with path checks (04 M8).* Without the artifacts (expired after 14 days, or the download fails) the panel shows the text report and the run link.

### 4.6 `site-deploy.yml` (push to `main`, DEC-11)

```yaml
# Managed by camilla (template site-deploy v<N>)
name: site-deploy
on:
  push: { branches: [main] }
  workflow_dispatch: {}              # manual redeploy on github.com; the environment admits main only
permissions: {}
concurrency: { group: pages, cancel-in-progress: false }   # let a running deploy finish
jobs:
  package:
    runs-on: ubuntu-24.04
    timeout-minutes: 10
    permissions: { contents: read, id-token: write, attestations: write }
    outputs: { has_site: "${{ steps.verify.outputs.has_site }}" }
    steps:
      - uses: actions/checkout@<sha> # v7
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
- **Attestation:** covers the exact tar that was deployed (`gh attestation verify artifact.tar -R <owner>/<repo>`). It works for public repos on all current plans; private repos need Enterprise Cloud. `actions/attest` v4 with `subject-path` is documented, but GitHub's docs don't describe attesting the Pages artifact specifically, and `deploy-pages` does not verify attestations. *Updated by DEC-18 (2026-12-12), spike S09:* `${{ runner.temp }}/artifact.tar` is where the pinned `upload-pages-artifact` v5.0.0 writes the tar (its `action.yml`), and `gh attestation verify` on the deployed tar passes. The `artifact_id` output is not a digest and can't be the subject. A template upgrade that bumps `upload-pages-artifact` re-checks the path; if it moved, `attest` fails loudly.
- **Environment:** `github-pages` is limited to `main`, with no reviewers or wait timer, so deploys stay automatic (P3). The ruleset (no bypass actors) already ensures that `main` only receives PR merges.

### 4.7 Ruleset, merge method, settings

```json
{ "name": "site-main", "target": "branch", "enforcement": "active", "bypass_actors": [],
  "conditions": { "ref_name": { "include": ["~DEFAULT_BRANCH"], "exclude": [] } },
  "rules": [
    { "type": "deletion" }, { "type": "non_fast_forward" }, { "type": "required_linear_history" },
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
| `required_signatures` | *Dropped by DEC-18 (2026-12-12), spike S16.* The rule also requires signed commits on the PR branch, so git2-pushed Saves would never merge. `main` still receives only squash commits that GitHub makes and signs, and the PR rule, no bypass actors and the Actions-bound required check guard it. Revisit for the hosted editor (E2, SEC4) |
| strict checks | on: what was tested is exactly what lands; a branch that falls behind gets a fresh commit on the new `main` (§2.4) |
| `integration_id` | GitHub Actions' id, so a same-named commit status can't pass |
| bypass actors | none; recovery means editing the ruleset on github.com |
| auto-merge | `allow_auto_merge`; set per pushed head with `SQUASH` + `expectedHeadOid` (P3); a mock-GitHub test checks that a mismatched head is refused (04 M10, 05 B2) |
| branches | `delete_branch_on_merge` (DEC-13); squash title and body from the PR (`Save: …`) |

Changing these later needs Administration: write, which the editor requests again for the task (J7).

### 4.8 Hardening (site repo)

| Job | Permissions |
|---|---|
| `plan`, `responsive` | `contents: read` |
| `site-checks` | `contents: read`, `checks: write` |
| `package` | `contents: read`, `id-token: write`, `attestations: write` |
| `deploy` | `pages: write`, `id-token: write` |

- **Permissions:** `permissions: {}` at the top level; per-job grants as in the table above.
- **Pinning:** full 40-character SHAs with version comments, enforced by `sha_pinning_required`, **plus the workflow lockfile** `.github/workflows/actions.lock` with "Require lockfile" (05 B3, 04 M15): SHA pins give immutability, the lockfile adds provenance for transitive actions. Only GitHub-owned actions. The Playwright image is pinned by digest.
- **Credentials and inputs:** `persist-credentials: false`; untrusted values reach `run:` only through `env:`. Framework CI lints the templates with actionlint and zizmor (§5.1).
- **Runs:** a timeout on every job; concurrency groups; the editor's job timeouts on top (§2.5).
- **Triggers and secrets:** no `pull_request_target`, no `workflow_run`, no repo secrets.
- **Defaults:** read-only default token; Actions can't approve PRs; external contributors need approval.
- **Secret leaks:** secret scanning and push protection, plus the editor's pre-push scan.
- **Dependencies (D17):** Dependabot alerts on; no Dependabot version or security updates in the site repo, because every dependency there is editor-owned. Fixes arrive as template upgrades (§4.9), which the framework repo's own Dependabot and release process produce (§5.1).
- **Provenance:** attestation of the deployed tar; artifacts kept 14 days.

### 4.9 Editor-owned files: install, upgrade, drift (R5, D17)

- **Templates** ship in the editor binary (`templates/v<N>/`), each with its `actions.lock` (05 B3). Their parameters are visibility (the attest step), the harness version and the Playwright version and image digest.
- **Owned files** (both workflows, `workflows/actions.lock`, `.github/site-checks/**`, `.gitattributes`) start with `# Managed by camilla (template <id> v<N>)` where the format allows comments.
- **`.site/templates.json`** holds each owned file's template id, version and exact sha256. Nothing else edits pins (D17), so there is no normalization.

Drift is checked at start and before every Save, against `main`:

| State | Meaning | Action |
|---|---|---|
| in sync | hashes match | none |
| behind | `main` has an older template version than this editor ships | offer an upgrade PR |
| modified | anything else differs | show the diff; *restore* (via PR) or *adopt as user-owned*. Adopted files get no more upgrades, and the editor warns that it can no longer vouch for DEC-12/P5 |
| missing | file was deleted | restore via PR |

**Upgrades (PROPOSAL)** go in **their own PR** (`camilla/templates-v<N>`), never mixed with content. Pushing workflow changes needs Workflows: write, and settings or ruleset changes need Administration: write, so the editor requests them first and asks to drop them afterwards (J7). The PR runs the new checks on the current site and auto-merges when they pass. The required context `site-checks` never changes, so the ruleset never needs migrating.

---

## 5. DevSecOps for the framework repo

### 5.1 CI

| Job | Contents |
|---|---|
| lint | `cargo fmt --check`, `clippy -D warnings`, `tsc`, ESLint; actionlint + **zizmor** on the repo's workflows **and the site templates** |
| build | Linux, macOS, Windows; `render-core.wasm` for `wasm32-unknown-unknown`, asserting that the component imports nothing (01 §1.2) |
| golden (D1) | 01 §3.6 suites against `render-core.wasm` in wasmtime; a meta-test checks that every WIT function has a fixture (DEC-10) |
| determinism (D1) | 01 §3.6: repeated builds and three OSes give identical `tests/sites/*` tree ids; a jco smoke subset in Chromium, Firefox and WebKit matches wasmtime byte for byte |
| annotation conformance | `annref.py test` is the oracle (56/56 today; draft-3 cases once approved); render-core must match its models and canonical output on the same `.case` files; `browser_check.mjs` covers AN10–AN19 |
| harness conformance | known-good and known-bad pages per criterion × engine × viewport; calibrates criteria 1 and 11; the same probes run in the pre-flight runner |
| templates | every variant rendered and linted; each template's `actions.lock` regenerated and verified (`gh actions-lock`), a stale lock fails; nightly end-to-end run on a sandbox repo, with credentials in an `e2e` environment |
| supply chain | `cargo deny check`, `cargo audit`, `pnpm audit --prod`, `--locked` / `--frozen-lockfile` |
| fuzz (nightly) | parser, sanitizer profiles, TOML header, `.sitemod` unpacking, image metadata stripper |

The §4.8 rules apply here too, plus: Dependabot for `cargo`, `npm` and `github-actions` with cooldown (this is where template pins and the harness lockfile get updated); a ruleset on `main` (PR, CI, linear history); CODEOWNERS on `.github/`, `templates/`, `wit/` and `render-core/`; and a weekly OpenSSF Scorecard run. *DEC-31 (2026-12-19): the `test` job also runs the instance socket test as a second OS user (`nobody`, through sudo), and the macOS and Windows `determinism` legs run clippy and `cargo test -p api -p camilla` for the editor service's platform code.*

### 5.2 SBOM and reproducible builds

- **SBOM:** CycloneDX for the Rust workspace and `ui/`, attached to each release and attested (`actions/attest` with `sbom-path`). `cargo auditable` embeds the dependency list, so `cargo audit bin` can scan an installed editor.
- **Reproducibility inputs:** pinned `rust-toolchain.toml`, `--locked`, `SOURCE_DATE_EPOCH` from the tagged commit, `--remap-path-prefix`, a deterministic Vite build, and pinned wasm-tools and jco.
- **Reproducibility check:** Linux release artifacts are built twice on separate runners and their hashes compared. macOS and Windows artifacts are compared before signing.

### 5.3 Signed releases and installers

| Platform | Signing |
|---|---|
| macOS | Developer ID codesign with hardened runtime; `notarytool` + staple (01 §1.4). Credentials live only in a `release` environment (required reviewer, `v*` tags only) |
| Windows | **Azure Artifact Signing** (formerly Trusted Signing) via OIDC, with RFC 3161 timestamps; no long-lived certificate. GA since January 2026, but individuals are limited to the USA and Canada (organizations: USA, Canada, EU, UK), a constraint on Windows signing. **Spike:** availability to an individual in the user's region; fallback is an OV certificate in a cloud HSM |
| Linux | checksums + Sigstore attestations; **attested `.deb` and `.rpm` files in v1**; signed apt/rpm repositories later (05 B22) |
| all | **immutable releases** (locked tag and assets, plus a release attestation), `actions/attest` per asset, `SHA256SUMS`; crates.io and npm via **trusted publishing** (OIDC, no registry tokens) |

### 5.4 Update channel (05 B4)

- **v1 has no auto-update** (01 §1.4).
- **Security-release check, on by default:** one unauthenticated GET a day to the releases API; no telemetry; a banner when a release fixing a security issue is out. The user can turn it off.
- **Other release notices are opt-in.** Homebrew updates itself; winget comes later (B22). Channels: `stable` and `beta`.
- **PROPOSAL, later:** in-app updates via dist's updater (axoupdater), verifying attestations against the pinned signer (this repo and its release workflow).
- Editor updates also deliver new templates and harness versions to site repos, through the upgrade PR (§4.9).

### 5.5 Security policy

`SECURITY.md` covers:
- **Reporting:** GitHub private vulnerability reporting; acknowledgement within 7 days; coordinated disclosure within 90 days; advisories and CVEs through GitHub's CNA.
- **Supported versions:** the latest minor release.
- **Scope:** the editor, render-core, built-in modules, templates, the harness and the installers. Third-party modules are out of scope until SEC1.

### 5.6 Module supply chain, later (SEC1, SEC3)

- **Publisher identity:** a module is built and attested in its own repo's CI, and `module install` verifies the attestation's repo, workflow and ref.
- **Re-approval:** any upgrade that changes the module's imports, `requires-js`, contributions, waivers or probes needs approval again.
- **Vetting (SEC3):** a curated index with cargo-vet-style audit records, plus a revocation list that the editor checks.
- **Check probes** become a SEC1 attack surface once third-party modules exist.

---

## 6. Decisions taken and remaining questions

The five questions of the first draft were answered by DEC-14: Actions: read (D15, §4.5); Discard reverts local edits, recoverable for 30 days (D13, J6); every page on every Save while the site is small (D16, §4.2); no Dependabot on editor-owned files (D17, §4.8); no CI rebuild check in iteration 1 (D18, §3.3).

Decided (DEC-15): external excerpts (fetch, sanitizing, selectors, re-check, editor UI) are iteration 2; spec draft 3 is approved. Spikes: loopback `redirect_url`; repo creation with a user token; auto-merge after a force-push; Actions: read for artifact download; the Pages artifact path for attestation; `required_signatures` with auto-merge; per-engine mobile emulation; Azure Artifact Signing availability.

## Sources

- Inputs: REQUIREMENTS.md, ARCHITECTURE_NOTES.md (DEC-1 to DEC-14), design/01-system-architecture.md, design/03-figma-design-requests.md, design/05-simplifications.md, design/06-fact-check.md, design/annotation_ref/, research/localhost-security.md, research/failed-saves-and-viewports.md, research/wasm-modules.md.
- GitHub App manifest flow: https://docs.github.com/en/apps/sharing-github-apps/registering-a-github-app-from-a-manifest
- App permissions, `X-Accepted-GitHub-Permissions`, approving permission changes: https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/choosing-permissions-for-a-github-app ; removing permissions takes effect immediately: https://docs.github.com/en/apps/maintaining-github-apps/modifying-a-github-app-registration
- Repository creation permission (2026-10-13): https://github.blog/changelog/2026-10-13-github-app-improvements-for-least-privilege-and-management
- Rulesets REST API: https://docs.github.com/en/rest/repos/rules
- Actions permissions REST API (`sha_pinning_required`, workflow permissions, fork-PR approval): https://docs.github.com/en/rest/actions/permissions ; https://github.blog/changelog/2025-08-15-github-actions-policy-now-supports-blocking-and-sha-pinning-actions/
- Workflow lockfiles (`.github/workflows/actions.lock`, "Require lockfile"): https://github.blog/changelog/2026-10-28-github-actions-workflow-lockfiles-are-generally-available ; operational notes (`startup_failure` on a stale lock): https://dev.classmethod.jp/en/articles/github-actions-lockfile-ga-operations/
- Auto-merge: https://docs.github.com/en/pull-requests/how-tos/merge-and-close-pull-requests/automatically-merging-a-pull-request ; `EnablePullRequestAutoMergeInput`: https://docs.github.com/en/graphql/reference/pulls
- Required status checks (skipped jobs, expected app): https://docs.github.com/en/pull-requests/how-tos/merge-and-close-pull-requests/troubleshooting-required-status-checks
- Check runs API: https://docs.github.com/en/rest/checks/runs ; Actions artifacts API: https://docs.github.com/en/rest/actions/artifacts
- `GITHUB_TOKEN`: https://docs.github.com/en/actions/concepts/security/github_token
- REST rate limits: https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api
- Pages: https://docs.github.com/en/pages/getting-started-with-github-pages/using-custom-workflows-with-github-pages ; https://docs.github.com/en/pages/getting-started-with-github-pages/configuring-a-publishing-source-for-your-github-pages-site ; https://docs.github.com/en/rest/pages/pages ; https://docs.github.com/en/pages/getting-started-with-github-pages/github-pages-limits ; https://docs.github.com/en/pages/configuring-a-custom-domain-for-your-github-pages-site/verifying-your-custom-domain-for-github-pages
- upload-pages-artifact: https://github.com/actions/upload-pages-artifact/releases ; https://raw.githubusercontent.com/actions/upload-pages-artifact/main/action.yml
- Artifact attestations: https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations ; https://github.com/actions/attest-build-provenance
- Secret scanning defaults: https://github.blog/changelog/2024-03-11-secret-scanning-and-push-protection-are-enabled-by-default-on-new-public-repositories/ ; https://docs.github.com/en/code-security/secret-scanning/enabling-secret-scanning-features/enabling-push-protection-for-your-repository
- Dependabot: https://docs.github.com/en/code-security/reference/supply-chain-security/dependabot-options-reference ; https://github.blog/changelog/2026-07-14-dependabot-version-updates-introduce-default-package-cooldown/
- Immutable releases: https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases ; https://github.blog/changelog/2025-10-28-immutable-releases-are-now-generally-available/
- Playwright: https://playwright.dev/docs/ci ; https://playwright.dev/docs/docker ; https://playwright.dev/docs/emulation ; https://playwright.dev/docs/api/class-browser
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

## Revision 2026-12-11 (resolution pass)

Applies DEC-14 and 05 Part B.

- **Key decisions** rewritten. "Working defaults" removed: the defaults became decisions (D8, D18).
- **D5:** §2.2 is a full rebuild on every Save; the incremental design (dirty set, edges, early cutoff, incremental == full) moved to a "Later" note. `cache/build/` removed.
- **D9:** the commit's `_source/` is the publish view; drafts, media only drafts use and unreferenced files stay local (§2.3, §3.1, §3.2, J3.5, J8.4).
- **D10:** metadata warning and lossless strip at upload and pre-flight (J3.4, J5, §2.6).
- **D11:** local pre-flight with in-browser responsive probes before any push (J5.3, §2.6, §4.3 column); the Save dialog's public notice (J5.4). Failed saves visible in the PR are accepted (04 RR2).
- **D12:** one fresh commit on `origin/main`, force-pushed with lease; the three parent rules, two-parent commits and the behind-branch handling removed (§2.3–§2.5).
- **D13:** Discard reverts the save's entries, keeps pre-discard versions in local refs for 30 days; Recover flow (J6.4–J6.5, §2.1).
- **D14/D15:** one permission list with step-down and re-request (J7, J1.5.9); Actions: read used for screenshots (§4.5).
- **D16:** every page on every Save with sharding; affected-set plan kept only as a fallback note (§4.2). **D17:** no `dependabot.yml`, no "pins ahead" drift state (a "behind" state offers the upgrade PR instead), exact hashes in `templates.json` (§4.8, §4.9). Of 05 S12, the lockfile, the image and dropping the deploy-side check are applied; `actions/attest` and the `required_signatures` proposal are kept, since DEC-14 doesn't cover them. **D18:** rebuild check removed from iteration 1 (§3.3).
- Technical choices: git2 only (§2.3, B1); page-relative URLs decided (J1); `actions.lock` in commit A, owned files and templates, "Require lockfile" in J1.5.3, job timeouts ending in *couldn't complete* (§2.5, B3); security-release check on by default (§5.4, B4); long-poll change feed instead of SSE (diagrams).
- Other 05 Part B fixes: B2 (`expectedHeadOid` test, §4.7); B6 entry states; B11 one permission list; B12 number ↔ id table (§4.3); B13 exemptions only in the plan; B14 excerpt status local; B16 job states (01 §6.3); B17 report grid by engine; B18 Discard warning; B19 bootstrap order; B20 built-in lock rows; B21 harness in `ui/site-checks`, `npm ci --ignore-scripts`, digest-pinned image; B22 attested `.deb`/`.rpm` in v1, repos and winget later; B35 Run again exception. B33 (excerpts) remains open (§6).

## Revision 2026-12-11 (DEC-15)

- External excerpts deferred to iteration 2: EX3 re-check removed from the iteration 1 pre-flight (key decision 4, J5, §2.6, dialog); iteration 1 still parses and validates the `excerpts` part per the approved spec. S11 closed.
- J5.3 and the dialog: **Push anyway** needs a confirmation. Draft-only media stay local; marking a live entry as draft takes it offline at the next save; 1 MB large-file warning confirmed.

## Revision 2026-12-12 (DEC-17)

Applies the accepted phase 02 spike results (S03, S11; reports in `planning/spikes/`).

- §3.4 build manifest: KaTeX is pinned at 0.18.10.
- §4.3 check procedure: no KaTeX-ready wait, because math is pre-rendered at build time.
- §4.3 check 16 (`blog-render-complete`) counts `.katex-error` elements as raw LaTeX left.

## Revision 2026-12-12 (DEC-18)

Applies the accepted phase 03 spike results (S01, S02, S06, S07, S09, S16; reports in `planning/spikes/`).

- J1.2: Repository creation removed from the manifest; loopback `redirect_url` confirmed (no manual paste); GitHub's pages don't show the permission list.
- J1.3: check `iss`; any loopback port; single-use refresh tokens; token-endpoint errors come with HTTP 200.
- J1.4 *New*: the user creates the repo from a prefilled `github.com/new` link and installs the app on it; the editor no longer creates repos (S01 decision).
- J1.5.5: GitHub creates `github-pages` limited to `main`; the editor verifies it. J1.5.9 and J7: three setup-only permissions; no token refresh after a permission change; J7.4 "no API" confirmed.
- §2.3: git2 with `https` and `vendored-openssl`; the lease in `push_negotiation`. §2.4: auto-merge survives a force-push. §2.5: GH013 not tested; `UNPROCESSABLE` and 409 handling; the direct-merge fallback for a stuck `CLEAN` PR; refresh errors.
- §4.2, §4.6: `actions/checkout` comments say v7 (current release v7.0.1). §4.5: artifact endpoints, redirect handling and digest check. §4.6: attestation subject path confirmed.
- §4.7: `required_signatures` dropped from `site-main` (S16 decision).

## Revision 2026-12-13 (DEC-19)

Applies the accepted phase 04 spike results (S08, S10, S12, S17; reports in `planning/spikes/`).

- §2.6: metadata strip is field-level in all four formats (S12); the local blocking set is confirmed (S08).
- §4.3: emulation settled, `isMobile` off (S17); criterion 1 approx. threshold 0.11 and one frame at a time locally; criterion 6 meta-viewport lint; criterion 9 inconclusive swaps; criterion 11 by `longtask` in Chromium and a timer heartbeat in Firefox/WebKit; criterion 12 off-origin lint and the pre-flight route changes; CONFLICT note updated with the calibration results (S08, S10).
- §4.4: module probes detect touch with `(pointer: coarse)` (S17).

## Revision 2026-12-13 (DEC-20)

Applies the phase 05 doc review (DEC-20 D1–D10), accepted by the user.

- J3: entry path rules (D3). J8: temp files and the data folder marker (D5, D6).
- §2.1: the git directory sits at `<data>/git/` (D5). §2.4: git2 opens it without parent search and with `core.symlinks=false`, `protectNTFS` and `protectHFS` (D5).
- §3.1: the config's `url` replaces `domain` (D10). §3.4: built-in lock rows keep `sha256`; dev-linked modules block a Save (D9).
- §4.4: baseline checks 1–12, added check ids, waiver scope (D8).

## Revision 2026-12-17 (DEC-29)

The binary and its names are `camilla`, not `site-editor` (DEC-29, asked by the user).

- J1: `camilla open`; the GitHub App is named `camilla-<login>-<rand4>`.
- J7: `camilla doctor --permissions`.
- §2.1, §2.4: `refs/camilla/discarded/<job>`; template branches `camilla/templates-v<N>`.
- §3.4: the generator meta is `camilla <major.minor>`.
- §4.x: owned files start with `# Managed by camilla (template <id> v<N>)`.

## Revision 2026-12-19 (DEC-30)

Applies the phase 13 decisions (DEC-30), accepted by the user.

- §2.2: the build as built, one entry after another on one host; `camilla build`.
- §2.3: the commit carries the `_source/` files that copies published.
- §2.6: size limits in MiB and their codes; the metadata warning.
- §3.1: SVG copies are new blobs; `shared/media/`, `m/` and `lib/` names.
- §3.4: `build.json` and `check-plan.json` as built.

## Revision 2026-12-19 (DEC-31)

Applies the phase 14 decisions (DEC-31), accepted by the user.

- J3: older files without an id are adopted (J3.1); upload limits and the SVG pass (J3.4); what a move carries (J3.6).
- J4: install takes the raw package; `module link` waits for phase 26.
- J8: one instance per data folder; the lock is never stale.
- §2.1: audit records, `run/` and `logs/`.
- §5.1: the second-OS-user test, and the editor service tests on macOS and Windows.

## Revision 2026-12-24 (DEC-34)

- J5: the interface says Publish; the public notice is reworded to match.
- §2.1: `state/preferences.json`.

## Revision 2026-12-25 (DEC-35)

- J3: new entries without a path; what a move carries; links to the author's own entries; Unpublish and Delete.
- J5: a publish names its entries; the dialog and the public notice.
- J6: Discard returns new entries to the drafts; "Recently deleted".
- §2.1, §3.2: deleted entries. §2.2, §2.3: the composed source and forward pages. §2.5: a second publish during checks, and after a failure. §2.6: links to entries that aren't on the site.
- §3.3, §3.4: how CI treats forward pages.
- §2.1, after the security review: when a deleted entry is hidden, and when it is removed.

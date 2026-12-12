# Architecture Notes (exploratory; not the design phase)

These are candidate architectures the user has floated for quick feedback. They are **not decisions**. Requirements live in `REQUIREMENTS.md`.

---

## Candidate A: Editor as a self-contained web service (user proposal, 2026-12-09)

**Shape**
- The editor is a **self-contained web service** that:
  - loads modules;
  - serves the HTML editor UI (with WASM support);
  - exposes an **API** so other systems can work with the service;
  - has backend logic that **builds the HTML site, packages it as an artifact, and sends it to GitHub**, with GitHub as **one of possibly many integrations**.
- **Local version:** packaged as an **installer** and run on **localhost**. The editor UI is a browser pointed at that address. Optionally, and more ambitiously, a **desktop application** that renders the HTML + WASM UI.
- **Split:** the editor front end is plain **Vue.js or React**. **Module management and HTML rendering happen in the backend.** UI extensions to the editor should be relatively easy to add.

**Decisions so far**
- **DEC-1 (2026-12-09): Render once, run in two places.** Each module's renderer is written once in Rust, built natively for the backend site build and compiled to WASM for the live in-browser preview, so preview and published output come from the same code.
  - *Superseded in part by DEC-14 D1 (2026-12-11): render-core ships only as `render-core.wasm` and runs in wasmtime on the server and in the browser; the native build and native-vs-wasm golden tests are replaced by a determinism test.*
  - **Restatement confirmed by the user (2026-12-09), source `research/wasm-modules.md`:** because modules are loaded at runtime as WASM, the backend runs the **same `.wasm` file** in wasmtime instead of a native build. In the browser it runs through jco in a Web Worker. The shared host library (`render-core`) is built natively and to WASM, and one golden-test suite runs against both builds.

- **DEC-2 (2026-12-09): GitHub access through a GitHub App with user access tokens.** Sign-in uses the OAuth web flow with a loopback redirect plus PKCE. The app is installed on selected repos only, with minimum permissions (`research/localhost-security.md` §B). Repo creation uses the **Repository creation** permission, not Administration. **Update 2026-12-11 (R5):** the editor also writes the workflow files and turns on auto-merge and the required-checks rule, so the app also needs **Workflows: write** and **Administration: write**. Both are requested at setup. *Trade-off to keep in view:* Administration also allows deleting and transferring the repo. This is limited by installing the app on one repo only and by 8-hour tokens. Possible later mitigation: drop Administration once setup is done, and ask the user to grant it again when it's needed. Creating a personal repo with a user token must be tested early; the fallback is that the user creates the repo on github.com and adds it to the installation. Registration: see DEC-3.
  - *Final permission list (resolution pass, 2026-12-11): kept: metadata, contents, pull requests, checks, statuses, actions (read). Requested at setup and dropped afterwards (DEC-14 D14): administration, workflows, pages, repository creation; requested again when needed.*

- **DEC-3 (2026-12-09): One GitHub App per user, registered during onboarding.** The editor's onboarding includes a **walkthrough** in which each user registers their own GitHub App. *Implementation notes (Claude, to verify):* GitHub's **app manifest flow** can pre-fill the registration, so the user only reviews and confirms on github.com, and GitHub returns the new app's credentials to the editor. Because each user has their own app, the client secret is no longer shared inside the installer; store it in the OS keychain with the refresh token. The manifest flow also returns the app's **private key**, which the local editor doesn't need (it uses user tokens). Discard it, or keep it in the keychain only if a later feature needs it. Test whether the manifest flow accepts a localhost return address.

- **DEC-4 (2026-12-09): Generated and custom module editors are equally first-class.** Module authors can rely on a form generated from their declared fields, or write a fully custom editor UI. Neither path is favoured until real use cases show where to invest. *Design note (Claude):* support a middle ground too: a generated form where individual fields use custom widgets. That way a module can mix the two without choosing one up front, and all three levels go through the same `editor-api` contract.

- **DEC-5 (2026-12-09): The editor targets recent browsers only.** The editor UI may rely on modern platform features (e.g. custom elements, shadow DOM selection via getComposedRanges, adoptedStyleSheets) without fallbacks for older browsers. *(Applies to the editor. Browser support for the published site is not decided.)*

- **DEC-6 (2026-12-09): Tiptap is the blog editor engine (tentative).** We try Tiptap first. It may later be weighed against writing our own. Implementation notes (see `research/rich-text-editors.md`):
  - Annotations: a custom mark with an `id` attribute, `excludes: ""` (lets several annotations coexist and cross) and `inclusive: false`. The mark holds only the ID.
  - Footnote content lives in a notes section of the same Tiptap document, keyed by ID, with full rich text (AN4), and is displayed in the margin (AN7). In the saved source: start/end markers in the body plus a note-definition block in the same file. Numbering is derived at render time (AN3).
  - Math: Tiptap's official Mathematics extension (KaTeX), with separate InlineMath and BlockMath nodes; each is indivisible, so AN8 holds automatically. See DEC-7.
  - Markdown: Tiptap's Markdown support is beta and lossy, so a custom serializer/parser for our source format is expected.
  - Shadow DOM compatibility is unverified; prototype before committing.

- **DEC-7 (2026-12-09): Math is rendered by KaTeX in the reader's browser.** The user puts consistent appearance first. The published page carries the LaTeX source (`render-core` passes math through intact) plus KaTeX's script, CSS and fonts. The editor uses Tiptap's KaTeX extension. **Pin the same KaTeX version** in the editor and the published site so they match. This supersedes Claude's MathML recommendation. Follow-ups for design: limit the repaint and layout shift as formulas render (P4), for example by rendering math early in page load and reserving space; decide what readers with JavaScript off see; and run the responsive checks (P3/Q4) in a real browser with scripts on, after math has rendered.

- **DEC-8 (2026-12-09): Annotation parsing lives in `render-core`.** `render-core` parses the annotation markers (AN1–AN8), validates them (e.g. no boundary inside math), numbers the footnotes, and produces the margin-note HTML. Modules reach it as a host function, so any module can use annotations. *Design note (Claude):* the editor's Tiptap converter should load and save through the same parser (the WASM build of `render-core`), so the editor and the site build never disagree about the format.

- **DEC-9 (2026-12-09): Inheritance is delegated one way, through the host (see M6).** A child calls its parent through a host import, and the host routes the call to the parent module's instance. Parents never call back into children. This fits the WASM rule that a module can't be called back into mid-call, and rules out wac-style composition cycles.

- **DEC-10 (2026-12-09): Previews render locally with no server round trips (see E5, option A).** When the editor loads, it fetches everything the preview needs: module `.wasm` files, the WASM build of `render-core` (implementing **every** host function, with no fall back to the server), module graphics libraries, KaTeX, and a snapshot of the data host functions read (site data structure A2, same-site transclusion sources TR4, media references). The editor keeps that snapshot up to date while the session runs. The server is required to open the editor and to publish. Offline editing is out of scope, but because the render path is already local it can be added later (e.g. service worker + local storage + sync) without redesign. The DEC-1 golden-test suite covers every host function to keep browser and server in step.
  - *Updated by DEC-14 D1 and D6: the browser uses the same `render-core.wasm` as the server (parity by construction, plus a determinism test); media load from the local server via cached URLs.*

- **DEC-11 (2026-12-09): Pages publishes `site/` with a GitHub Actions deploy workflow.** *(Approach confirmed by the user.)* Publishing from a branch only allows the repo root or `/docs` as the folder, so the Pages source is set to **GitHub Actions**. A deploy workflow runs on pushes to `main` (i.e. after the P3 merge) and uploads the already-built, committed `site/` folder as the Pages artifact (`actions/upload-pages-artifact` → `actions/deploy-pages`), with no build step. Jekyll is never involved (G3). The custom domain is set through repo settings or the API (a CNAME file alone isn't enough); setup can do this with the Pages permission. The deploy workflow sits next to the responsive-check workflow; how they get into a new repo ties to open question #11 (template repo vs the Workflows permission). Pages on a **private** repo needs a paid GitHub plan. **Entries are not folders** (user, 2026-12-09): each entry is a single source file at `_source/path/to/entry`. Still open: where pictures and other media live, and the output naming in `site/`.

- **DEC-13 (2026-12-11): Failed-check save flow (OQ4), confirmed by the user.** (1) The editor shows a "didn't pass responsive checks" panel listing the failing viewports and criteria, with a link to the Actions run; the live site is untouched; actions: Keep editing / Discard. (2) The work is kept in the pushed branch with its PR open (auto-merge still on), plus a server-side draft store (local disk now; S3-like store when hosted). OPFS is at most an optional crash-recovery cache and is not relied on. (3) Fix: editing and pressing Save pushes a new commit to the same branch, the checks re-run, and on pass it auto-merges and deploys (DEC-11). (4) Discard closes the PR and deletes the branch; branches are also deleted after a successful merge.
  - *Updated by DEC-14 D11–D13: the workspace is the server-side draft store; each save is one fresh commit force-pushed to the save branch; checks also run locally before pushing; Discard reverts local edits and keeps them recoverable for 30 days.*
- **DEC-12 (2026-12-11): Responsive "awkward" criteria (P7), confirmed by the user.** Modules can waive or scope checks per P5; blank screen (2) and broken resources (12) are non-waivable; sideways scrolling (4) is a typical waiver, preferably scoped to the element.
  Site-wide baseline (user): (1) layout shift: CLS during load, scroll and resize (Core Web Vitals "good" is 0.1 or below); (2) visible repaint or blank screen: time to first content, blank or unstyled frames in a screenshot sequence, reflow from font swaps; (3) unintended overlap: bounding boxes of text and image elements intersecting, with an allowlist for intended overlays.
  Proposed baseline additions (Claude): (4) horizontal overflow: page wider than the viewport; (5) clipped content: text or images cut off by their container; (6) text too small to read on phones: minimum computed font size; (7) tap targets too small or crowded: WCAG 2.2 minimum of 24×24 CSS px; (8) distorted or unsized media: wrong aspect ratio, or no reserved size (which causes shift); (9) breaks after resize or rotation: re-run 1, 3 and 4 after changing width and orientation; (10) content hidden under fixed or sticky elements after in-page jumps (e.g. AN19's scroll to notes); (11) jank: main-thread tasks longer than 50 ms during load or scroll; (12) broken resources: console errors or failed loads that leave blank areas.
  Proposed blog-module checks (P5): (13) wide display formulas scroll inside their own box instead of widening the page; (14) margin notes aligned with their spans and not overlapping each other, and reachable on narrow screens; (15) entering or leaving focus (AN10–AN12, AN18) causes no layout shift; (16) no raw LaTeX left after KaTeX runs, and transcluded fragments fill reserved space without shifting.

- **DEC-14 (2026-12-11): Design-package decisions D1–D18, all recommendations accepted by the user** (details in `design/00-overview.md`):
  - D1 **render-core runs as WASM everywhere**: the server runs the same `render-core.wasm` in wasmtime. *This supersedes DEC-1's "built natively and to WASM"*: one artifact, no native-vs-wasm golden tests.
  - D2 Host UI: **Vue 3**. D3 **Annotation spec draft 3** to be written: anchors (TR6), citation markers (B5, B6), references and excerpts parts; checker cases first; needs user approval.
  - D4 **Composite modules deferred to iteration 2** (M3 examples, A6, A7 organizing editors). D5 **Full rebuild on every save**; incremental only once measured as slow.
  - D6 Preview loads **media from the local server via cached URLs** (E5). D7 **Default portfolio module works without JavaScript** and enhances when available (does not declare requires-JS, M7). D8 Repo stores a **module lockfile**, not module packages.
  - D9 **Entries marked `draft` never leave the machine**; only published content is committed (narrows R3). D10 Editor **warns about photo location/camera metadata and offers to strip it** (amends R7).
  - D11 Failed saves visible in a public repo's PR branch are **accepted**; checks also run **locally before pushing** (pre-flight). D12 Each save is **one fresh commit force-pushed** to the save branch (amends DEC-13 step 3). D13 **Discard also reverts local edits, recoverable for 30 days.**
  - D14 **Broad permissions** (Administration, Workflows, Pages, Repository creation) **dropped after setup** and requested again when needed (amends DEC-2/R5). D15 Add **Actions: read** for failed-check screenshots.
  - D16 **Every page checked on every save** while the site is small. D17 **Dependabot does not update editor-owned workflow pins**; the editor updates its own templates. D18 **No CI rebuild check** in iteration 1; hash verification only.
  - Technical choices accepted (no objection): git2 for all git work; page-relative URLs; slot contributions declared in the manifest; one sanitizer with profiles at ingestion; security-release update check on by default, other notices opt-in; workflow lockfile shipped with each template, plus a publish timeout ending in "couldn't complete".

- **DEC-15 (2026-12-11): Follow-up confirmations, all recommendations accepted by the user.**
  - **Annotation spec draft 3 approved**, including: citations written in the image form `![locator](cite:key)`; references kept **per entry** for now (site-wide library later); **adjacent APA citations merge** into one parenthetical, e.g. "(Smith, 2020; Doe, 2021)" (Chicago keeps one b-number each).
  - **External excerpts (EX1–EX6) deferred to iteration 2** (fetching, sanitizing, selectors, re-check, editor UI). The storage format in spec draft 3 stays as specified.
  - Entry files are `_source/path/to/entry.md` (R4).
  - Drafts: media used only by draft entries stay local; marking a live entry as draft takes it offline at the next save (R3, DEC-14 D9).
  - Images (R7): always emit width/height, lazy-load images further down the page, and warn about very large files.
  - Local pre-flight (DEC-14 D11): after local findings, offer a confirmed **"Push anyway"**.

- **DEC-16 (2026-12-12): Hyphenation via native CSS; justify only above a minimum column width (B7).** Build-time soft hyphens (`render-core`, Knuth–Liang) were considered and not chosen; they remain a possible later switch if cross-browser differences matter. The blog stylesheet sets `hyphens: auto` on body text, `hyphens: manual` on code, math, URLs, headings and markers, and switches `text-align` from `start` to `justify` by a container query or media query at the Design 2 threshold. Add a conformance/browser test for hyphenation across annotation segment boundaries.
**Design package (2026-12-11):** `design/00-overview.md` indexes 01–06. Decisions D1–D18 were accepted (DEC-14); resolution pass in progress.

**Approved designs**
- `design/annotation-syntax.md`: annotation syntax spec (Q7, AN1–AN20, TR6, B4–B6, EX storage, A7). **Draft 3 approved by the user, 2026-12-11 (DEC-15)**; draft 2 was approved earlier. Reference checker in `design/annotation_ref/` (`python3 -I design/annotation_ref/annref.py test`): **Draft 2 (2026-12-11)** includes the user's answers (AN16–AN20, M7); 56/56 conformance cases pass (re-run by the orchestrator), and the focus-script browser check passes 55/55. Not yet tested: Tiptap round-trip and real KaTeX (needs package installs).

**Under investigation (2026-12-09)**: see `research/`:
- `module-editor-ui.md`: Web Components contract for module editors, plus a shared theme and widget kit for module authors.
- `wasm-modules.md`: how WASM modules plug into the backend's rendering (imports/exports, host functions).
- `localhost-security.md`: ingress lockdown for the localhost service, GitHub token scoping, and secure token storage.

**Initial feedback (Claude, 2026-12-09)**
1. Good fit with E1, E3 and E4: one service binary for local and hosted, and because it's API-first, E3 becomes "point the UI at a different backend".
2. **Preview drift and latency risk (D3, WYSIWYG):** if rendering only happens in the backend, every edit needs a round trip, and anything the front end renders on its own for preview can drift from the published output. Suggestion: write each module's renderer once in Rust, compile it natively for the backend build and to WASM for the in-browser preview.
3. **Module editor contract:** module editors (M1a) should mount into the host UI through a framework-agnostic boundary (Web Components or sandboxed iframes with a message protocol), so the host's choice of Vue or React doesn't bind module authors. Iframes also contain buggy module UIs (SEC5).
4. **Runtime module loading (Q2, SEC5):** WASM modules running server-side in a WASM runtime give memory, CPU and crash containment, and the same artifact can run in the browser. Native dynamic libraries have no stable Rust ABI and no isolation.
5. **Localhost API hardening:** a localhost service holding a GitHub token can be called by any web page the user visits. It needs to listen on 127.0.0.1 only, use a per-session token, and check Origin and Host headers (to defend against DNS rebinding and cross-site request forgery).
6. **Publishing (P3, R3):** the "artifact" must carry source + output. The service can push a branch and open a PR with GitHub auto-merge on required checks, so it doesn't have to wait on Actions itself.
7. **OAuth for an installed app (R1):** an installer can't keep a client secret. ~~Use GitHub's device flow.~~ **Corrected after research (`research/localhost-security.md`):** use a **GitHub App** with user tokens, with the web flow redirecting to loopback plus PKCE. GitHub warns that the device flow is open to phishing.
8. **Lambda (E4, deferred):** keep the service stateless, with storage behind an interface. Cold-start module loading from S3 and long-running builds are the pressure points.

---

## Open questions (as of 2026-12-11, final pass)

All open questions raised so far are answered. See REQUIREMENTS.md (P5–P8, R4–R6, E5–E6, TR5–TR6, AN1–AN20, EX1–EX6, M6–M7) and the DEC entries above.
Still deferred by the user: the hosted editor (E2, E4, Q3), defences against malicious modules (SEC1 beyond SEC5), author notifications (TR2), and headless machines (E6).

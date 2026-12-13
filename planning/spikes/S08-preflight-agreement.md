# S08 · Local pre-flight probes in a sandboxed frame

Phase: 04 · Date: 2026-12-13 · Verdict: confirmed with changes

## Question

00 "Early spikes" #8: "Local pre-flight probes in a sandboxed frame: which criteria agree with CI closely enough to block."

01 §7.6 (DEC-14 D11):

> A hidden `sandbox="allow-scripts"` frame loads each page from `/p/{cap}/build/<build-id>/<path>/` … at each P6 width. The route injects the probe bundle as the first script; CI injects the same bundle with `addInitScript` … **Coverage:** the author's own browser engine only, widths without DPR or touch emulation. Criteria 3–10, 12 and module checks count; 1 (layout shift) and 11 (jank) are advisory locally …; 2 (blank screen) … runs only in CI.

The phase prompt asks for:

- prototype probes for criteria 3–10 and 12, each `(ctx) => Finding[]`;
- runs in both modes: (a) the hidden sandboxed frame in each engine's normal browser, and (b) Playwright with the full P6 viewports;
- an agreement table (true and false positives and negatives);
- a recommendation on which criteria block locally.

## Why it matters

- **D11 and 04 M12(d):** the local pre-flight is the only check before a Save is pushed and becomes public. A criterion that blocks locally but disagrees with CI either blocks good Saves or lets bad ones through.
- **Phase 22:** builds the probes, shared by CI and the local runner.
- **Phases 14 and 15:** build the `/p/{cap}/build/…` route and the sandboxed frame.
- **Phase 25:** builds the local runner and applies "S08's final list".

## Setup

| Item | Version |
|---|---|
| OS | macOS (Darwin 25.6), Apple silicon |
| Node | 26.14.0 |
| Playwright | 1.66.0, install scripts off |
| Playwright engines | Chromium 160.0.8195.19, Firefox 162.0, WebKit 27.2 |
| Installed Chrome | 158.0.8127.108, driven through Playwright's `chrome` channel |
| Real browsers, opened by the user | Chrome 158.0.8127.108, Firefox 152.0, Safari 27.2 |

**Code:** `spikes/04-checks/`, its own pnpm project.
- **Fixture site:** `fixtures/site/`, with ground truth in `fixtures/manifest.json`. It has 37 check pages: one good and at least one bad page per criterion 1–12, plus two realistic all-good pages.
- **Server:** `serve.mjs`, bound to 127.0.0.1. It serves the site the way Pages does, with a second origin on the next port for off-origin fixtures, and has routes that inject the probe bundle as the first script.
- **Probes:** `probes/` holds one file per criterion; `00-runtime.js` has the shared trackers and `99-runner.js` the MessageChannel runner.
- **Mode (a) harness:** `harness/`.
- **Runners:** `run/s08-local.mjs`, `run/s08-ci.mjs`, `run/s08-agree.mjs`.

## Method

1. **Probes:**
   - Criteria 3–10 and 12 each follow the CI method in 02 §4.3 as far as an in-page script can.
   - Criterion 9 locally is the width swap only.
   - Criterion 12 locally uses in-page signals:
     - resource `error` events;
     - `naturalWidth == 0`;
     - `error` and `unhandledrejection`;
     - `securitypolicyviolation`;
     - resource timing.
   - Criteria 1 and 11 use the S10 approximations and are marked advisory.
2. **Mode (a), local:**
   - A plain page (`/__spike/harness/`) loads every fixture page at the seven P6 widths, each in its own `<iframe sandbox="allow-scripts">` sized to the preset, with no DPR or touch.
   - Each frame loads the page from the injecting route, runs the probes, and returns findings over a MessageChannel.
   - Three frames run at a time. Criteria 1 and 11 run one frame at a time.
   - The page then posts all results to the local server.
   - It ran unattended in Playwright's Chromium, Firefox and WebKit (desktop context, DPR 1, no touch) and in installed Chrome through Playwright.
3. **Mode (b), CI:**
   - Playwright contexts with the S17 configuration, at each P6 preset:
     - P6 viewport and DPR;
     - `hasTouch` on tablets and phones;
     - `isMobile` off.
   - The same probe bundle is injected with `addInitScript`.
   - Playwright adds `requestfailed`, HTTP status ≥ 400, console errors and `pageerror` for criterion 12.
   - Each run follows 02 §4.3 as far as practical: load, fonts ready, scripted scroll, the swap for criterion 9, then measure.
4. **Hidden-frame experiment:** six ways of hiding a frame, plus an unsandboxed control, were measured per engine for:
   - animation frames and timer ticks per second;
   - whether layout, `elementFromPoint` and IntersectionObserver work;
   - what a thrown error and an unhandled rejection look like from inside the frame.
5. **Fix route** (`/__spike/inject-fix/…`), for criterion 12:
   - adds `crossorigin="anonymous"` to the page's script tags;
   - adds the serving origin next to `'self'` in the page's meta CSP.
6. **Static lints, as extra probe signals:**
   - `no-meta-viewport` under criterion 6;
   - `off-origin-url` under criterion 12.
7. **Agreement:** each (page, preset) pair is compared with the manifest, giving true positives, false positives and false negatives per criterion, engine and mode, plus cross-mode agreement on the same engine and width.

**Reproduce:**
- `cd spikes/04-checks && pnpm install --frozen-lockfile && pnpm fixtures && pnpm s08` takes about 21.5 minutes. Then `pnpm s08:chrome` (installed Chrome) takes about 4.5 minutes.
- **Real browsers:** run `pnpm serve`, open `http://127.0.0.1:4173/__spike/harness/` with the tab in front, then run `pnpm s08:agree`.
- Output: `results/s08-agreement.{json,md}`.

## Results

### Agreement with ground truth (TP/FP/FN over 37 pages × 7 presets)

Mode (a) is the local frame, mode (b) is the CI context. "+lint" adds the spike's static lints.

| # | Criterion | (a) Chromium | (a) Chrome 158 | (a) Firefox | (a) WebKit | (b) Chromium | (b) Firefox | (b) WebKit |
|---|---|---|---|---|---|---|---|---|
| 1 | layout-shift (advisory) | 5/0/0 | 5/0/0 | 5/0/0 | 5/0/0 | 5/0/0 | 5/0/0 | 5/0/0 |
| 3 | overlap | 5/0/0 | 5/0/0 | 5/0/0 | 5/0/0 | 5/0/0 | 5/0/0 | 5/0/0 |
| 4 | horizontal-overflow | 10/0/0 | 10/0/0 | 10/0/0 | 10/0/0 | 10/0/0 | 10/0/0 | 10/0/0 |
| 5 | clipped-content | 4/0/0 | 4/0/0 | 4/0/0 | 4/0/0 | 4/0/0 | 4/0/0 | 4/0/0 |
| 6 | small-text | 4/0/4 | 4/0/4 | 4/0/4 | 4/0/4 | 4/0/4 | 4/0/4 | 4/0/4 |
| 6 | small-text +lint | 8/0/0 | 8/0/0 | 8/0/0 | 8/0/0 | 8/0/0 | 8/0/0 | 8/0/0 |
| 7 | tap-targets | 7/0/0 | 7/0/0 | 7/0/0 | 7/0/0 | 7/0/0 | 7/0/0 | 7/0/0 |
| 8 | media-size | 14/0/0 | 14/0/0 | 14/0/0 | 14/0/0 | 14/0/0 | 14/0/0 | 14/0/0 |
| 9 | resize-rotation | 10/0/0 | 10/0/0 | 9/0/1 | 10/0/0 | 10/0/0 | 10/0/0 | 10/0/0 |
| 10 | hidden-under-fixed | 7/0/0 | 7/0/0 | 7/0/0 | 7/0/0 | 7/0/0 | 7/0/0 | 7/0/0 |
| 11 | jank (advisory) | 7/0/0 | 7/0/0 | 7/0/0 | 7/0/0 | 7/0/0 | 7/0/0 | 7/0/0 |
| 12 | broken-resources | 35/0/14 | 35/0/14 | 42/0/7 | 42/7/7 | 49/0/0 | 49/0/0 | 49/0/0 |
| 12 | broken-resources, fix route | 42/0/7 | — | 42/0/7 | 42/0/7 | — | — | — |
| 12 | broken-resources, fix route +lint | 49/0/0 | — | 49/0/0 | 49/0/0 | — | — | — |

### The user's own browsers (mode a only)

The user opened the harness URL in Chrome, Firefox and Safari on 2026-12-13. The three runs overlapped. Each tab spent part of its run in the background, according to the harness's `visibilitychange` log:

| Browser | Run time | In the background |
|---|---|---|
| Chrome | 493 s | 263 s |
| Firefox | 166 s | 25 s |
| Safari | 496 s | 283 s |

Inconclusive runs (`inc.`): runs that timed out after 20 s, and swaps whose resize event never came. They are counted separately.

| # | Criterion | Chrome 158 | Firefox 152 | Safari 27.2 |
|---|---|---|---|---|
| 1 | layout-shift (advisory) | 3/0/2 | 5/0/0 | 2/0/1 (11 timeouts) |
| 3 | overlap | 5/0/0 | 5/0/0 | 5/0/0 |
| 4 | horizontal-overflow | 9/0/1 | 10/0/0 | 10/0/0 |
| 5 | clipped-content | 4/0/0 | 4/0/0 | 4/0/0 |
| 6 | small-text +lint | 8/0/0 | 8/0/0 | 8/0/0 |
| 7 | tap-targets | 7/0/0 | 7/0/0 | 7/0/0 |
| 8 | media-size | 14/0/0 | 14/0/0 | 14/0/0 |
| 9 | resize-rotation | 9/0/0 (21 inc.) | 10/0/0 | 10/0/0 (16 inc.) |
| 10 | hidden-under-fixed | 7/0/0 | 7/0/0 | 7/0/0 |
| 11 | jank (advisory) | 7/0/0 | 7/7/0 | 7/62/0 |
| 12 | broken-resources | 35/0/14 | 42/0/7 | 42/7/7 |
| 12 | broken-resources +lint | 42/0/7 | 49/0/0 | 49/7/0 |

**Criteria 3, 5, 6 (with the lint), 7, 8, 10 and 12:** each browser matches its Playwright engine exactly. The same pages miss, for the same reasons, so the fixes in the next table apply unchanged. The fix route was run only in the Playwright engines.

**Every other difference traces to background time:**
- **Chrome:** its extra misses are 2 layout-shift FN and 1 horizontal-overflow FN. Those runs took 11–34 s, against a median of 1.9 s. Its 21 inconclusive swaps and its timeout come from the same periods.
- **Firefox:** its 7 jank FPs ran for 4.7–9.2 s, against a median of 1.4 s. Background tabs clamp timers to 1 s.
- **Safari:** its 11 timeouts hit the one-at-a-time layout-shift pages.

**Safari's 62 jank FPs** include runs of normal length. Its timer heartbeat reached 1 s gaps at the 90th percentile. With the tab in the background for 57% of the run, this data can't tell background throttling apart from Safari's own throttling of sandboxed frames. Criterion 11 is advisory locally, so the blocking set doesn't depend on it.

The raw files from these runs stay in `spikes/04-checks/out/`, which git ignores. `results/s08-agreement.json` keeps their scored rows and cases. Rerunning `pnpm s08` without those files drops these columns.

**Cross-mode agreement** (same engine, page and width): 259 of 259 for every criterion except these:
- **Criterion 12:** the cases above.
- **Criterion 1, Chromium:** 6 timing-dependent cells on the image-without-dimensions page. The image can arrive before or after first paint, so these cells are not scored.
- **Criterion 9, Firefox:** one cell.

### What the misses were

| Criterion | Miss | Cause | Fix |
|---|---|---|---|
| 6 | 4 FN in both modes: the page with no meta viewport, on phones | Without `isMobile` (S17) the engines lay the page out at device width, so the text isn't shrunk | `no-meta-viewport` lint: 8/0/0 |
| 9 | 1 FN, Firefox mode (a) | Firefox (and once Chrome) fires a `resize` during load with no size change; the fixture's one-shot listener used it up | A swap phase that never sees its resize event is now reported as an error, not a pass |
| 12 | 14 FN, Chromium mode (a) | (1) A `fetch` 404 rejection inside the opaque-origin frame is muted: Chromium hides unhandled rejections from scripts that are cross-origin to the frame. (2) The off-origin image loads fine locally, but CI aborts other origins | Fix route (`crossorigin="anonymous"` on scripts) for (1); `off-origin-url` lint for (2) |
| 12 | 7 FN, Firefox mode (a) | Off-origin image only | `off-origin-url` lint |
| 12 | 7 FP, WebKit mode (a) | WebKit doesn't match `'self'` in the page's meta CSP against the server's origin inside a sandboxed frame, so the page's own `fetch` is blocked as a CSP violation | Fix route (serving origin next to `'self'` in the page's CSP) |

### Hidden-frame behaviour (390x844 frame, animation frames per second)

| Hiding method | Chromium (Playwright) | Chrome 158 | Firefox | WebKit |
|---|---|---|---|---|
| Covered by an opaque panel (spike default) | 60 | 60 | 60 | 21 |
| Off-screen (`left: -20000px`) | 0–1 | 0–1 | 0–1 | 0 |
| `visibility: hidden` | 60 | **0** | **0–1** | 21–23 |
| `opacity: 0` | 60 | 60 | 60 | 21–23 |
| `clip-path: inset(100%)` | 0–1 | 1 | 60 | 21–22 |
| Unsandboxed control | 60 | 60 | 60 | 60 |

- Layout and `elementFromPoint` work with every method in every engine.
- WebKit runs every sandboxed frame at about 21 animation frames per second, and 10 ms timers at about 40 per second, even when visible.
- Installed Chrome's IntersectionObserver reports every sandboxed frame as not intersecting.
- Inside the frame, `self.origin` is `"null"` in every engine. A script error is muted to "Script error." in every engine; Chromium and Firefox also hide unhandled rejections. `crossorigin="anonymous"` on the script restores both. The `/p/{cap}/…` route already sends `Access-Control-Allow-Origin: *` (`.claude/rules/security-editor-service.md`), which is what `crossorigin` needs.
- **Layout shift in frames:** Chromium's native layout-shift entries include the frame's own resize; the probe filters these out. Frames running side by side also produced one spurious entry in 56 at concurrency 3 and none at concurrency 1. So locally a native value counts only when the approximation agrees, and criteria 1 and 11 run one frame at a time.

### Run time

Mode (a) covered 259 page × width runs in 191 s (Chromium), 195 s (Firefox) and 272 s (WebKit), about 0.75–1 s per run at concurrency 3. The user's Firefox, mostly in front, took 166 s. A Save that changes 10 pages means 70 runs, roughly a minute.

## Verdict

**Confirmed with changes.** The local blocking set in 01 §7.6 holds as written:
- criteria 3–10 and 12 block locally;
- 1 and 11 stay advisory;
- 2 is CI-only.

On the fixture site, the local frame agrees with CI on 3, 4, 5, 7, 8 and 10 in every engine, and on 9 apart from one Firefox load-time resize event, now handled. Two criteria need additions to agree:
- **Criterion 6** needs a meta-viewport lint. This is also true in CI once `isMobile` is off (S17).
- **Criterion 12** needs three things in the pre-flight route:
  - `crossorigin="anonymous"` on the page's scripts, so errors and rejections aren't muted in the opaque-origin frame;
  - the serving origin next to `'self'` in the page's meta CSP, for WebKit;
  - an off-origin URL lint, because the local machine can fetch what CI blocks.

The "hidden" frame must be covered, not off-screen or `visibility: hidden`: those stop animation frames in Firefox and Chrome, which stalls the probes that wait for a frame. WebKit throttles every sandboxed frame to about 21 frames per second, which makes local jank in Safari coarse. Since 11 is advisory locally, that is acceptable.

**The user's own Chrome, Firefox and Safari** agree with their Playwright engines on every blocking criterion, except for runs made while the tab was in the background. There, Chrome missed a horizontal-overflow failure and two layout shifts, and swaps never saw their resize event. So the runner must pause while the tab is hidden, and must not count runs from those periods.

## Design impact

| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|
| 01 §7.6 "Coverage" | Keep the blocking set (3–10, 12 and module checks block; 1 and 11 advisory; 2 CI-only), with the additions below | PROPOSAL (no change to the set) | 25 |
| 01 §7.6, 04 M4 | The `/p/{cap}/build/…` route also: (a) adds `crossorigin="anonymous"` to the page's `<script src>` tags (the route already sends `Access-Control-Allow-Origin: *`); (b) adds the capability origin next to `'self'` in the page's meta CSP. Only this route, never the published page; the response's own CSP from M4 still applies on top | PROPOSAL, 🔒 (touches the M4 route and the M16 page CSP) | 14, 15, 25 |
| 01 §7.6 | "Hidden" frame = laid out in the viewport under an opaque panel (not off-screen, not `visibility: hidden`, not `display: none`), and the runner pauses while `document.visibilityState` is `hidden`, reruns any page that overlapped a hidden period, and tells the author to keep the tab in front (the user's Chrome missed real failures in background periods) | PROPOSAL | 25 |
| 01 §7.6, 02 §4.3 criteria 1 and 11 | Run the pages for 1 and 11 one frame at a time; locally, Chromium's native CLS counts only when the approximation agrees | PROPOSAL | 22, 25 |
| 02 §4.3 criterion 6, 02 §2.6 | Static lint for a missing `<meta name="viewport" content="width=device-width">`, reported under criterion 6 (also S17) | PROPOSAL | 22, 25 |
| 02 §4.3 criterion 12 | Static lint for off-origin URLs in the built page (`src`, `href` of stylesheets, CSS `url()`, `srcset`), reported under criterion 12, in both CI and local mode | PROPOSAL | 22, 25 |
| 02 §4.3 criterion 9 | A swap whose `resize` event never arrives is an error (inconclusive), not a pass; ignore `resize` events with no size change | PROPOSAL | 22 |
| Site theme (phase 18), 02 §4.3 criterion 6 | WebKit's default form-control font is 11 px and trips criterion 6. The theme needs `font: inherit` on `button`, `input`, `select` and `textarea` | PROPOSAL | 18 |

## Fallback (if refuted)

Not needed. 01 §7.6's fallback, CI as the only authority, stays in place anyway, because CI's result is authoritative (DEC-15).

## Follow-ups

- **The user decides:** the PROPOSALs. The route change carries a 🔒 review in phases 14, 15 and 25.
- **Phase 22:** the fixture site and manifest seed the harness conformance suite (02 §5.1). Add the 2-of-3 retry and criterion 2's screenshot probe, which this spike did not build.
- **Phase 25:** in Safari, local runs are about 40% slower (272 s vs 191 s for 259 runs); show progress.
- **Optional:** a clean rerun in Chrome and Safari, one at a time with the tab in front, would settle whether the timer jank approximation is usable locally in Safari. It doesn't affect the blocking set.

## Sources

- `planning/design/01-system-architecture.md` §7.6.
- `planning/design/02-edit-render-publish-and-github.md` §2.6, §4.1–§4.4.
- `planning/design/04-stride-threat-model.md` M4, M12, M16.
- `.claude/rules/security-editor-service.md` (`/p/{cap}/…` headers).
- `planning/ARCHITECTURE_NOTES.md` DEC-12, DEC-14 D11, DEC-15.
- `planning/spikes/S10-ff-webkit-metrics.md`, `S17-mobile-emulation.md`.
- `spikes/04-checks/results/s08-agreement.md` (the full tables, false-positive and false-negative lists, and the hidden-frame matrix).

# Phase 04 spikes: responsive checks (S08, S10, S17)

Throwaway code for three phase 04 spikes. The durable results are the reports in `planning/spikes/` and the tables in `results/`. This is its own pnpm project, outside any workspace, with one dependency (`playwright`, install scripts off). Nothing here touches the network: the server listens on 127.0.0.1 only, and every browser context aborts requests to any other origin.

| Spike | Question | Report | Results |
|---|---|---|---|
| S08 | Do in-page probes in a hidden sandboxed frame (local pre-flight, 01 §7.6) agree with CI-style Playwright runs? | `S08-preflight-agreement.md` | `results/s08-agreement.{json,md}` |
| S10 | How close are rAF-based layout-shift and jank approximations to Chromium's native metrics? | `S10-ff-webkit-metrics.md` | `results/s10-calibration.{json,md}` |
| S17 | Which mobile emulation options does each Playwright engine support, and what do they change? | `S17-mobile-emulation.md` | `results/s17-emulation.{json,md}` |

## Folders

| Path | What it is |
|---|---|
| `fixtures/site/` | The fixture site, served under `/site-fixture/` like GitHub Pages. One good and at least one bad page per DEC-12 criterion 1–12 (`checks/<id>/<variant>/`), two realistic all-good pages (`checks/all/`), the S10 calibration pages (`calibration/`) and the hidden-frame experiment pages (`env/`). Generated. |
| `fixtures/manifest.json` | Ground truth: per page the criterion, `pass` or `fail`, the P6 widths where it fails, and expected side effects (`also`; `may: true` marks a timing-dependent one that the agreement does not score). Generated with the pages. |
| `build/` | `gen-fixtures.mjs` (pages and manifest), `gen-media.mjs` (PNG fixtures), `bundle.mjs` (concatenates `probes/*.js` into one script, `out/probe-bundle.js`). |
| `probes/` | The in-page probes, one file per criterion, each `(ctx) => Finding[]`. `00-runtime.js` holds the helpers and the always-on trackers (layout shift, jank, resource errors); `99-runner.js` the phases and the MessageChannel handler. |
| `serve.mjs` | Pages-style static server plus the spike routes: the injecting route (probe bundle as the first script in `<head>`), the harness page, and `POST /results/<name>`. |
| `harness/` | Mode (a): the local pre-flight runner as a plain page. Runs every fixture at the seven P6 widths in hidden `sandbox="allow-scripts"` frames and posts the results. |
| `run/` | Playwright runners: `s08-local.mjs` (opens the harness in each engine), `s08-ci.mjs` (mode b), `s08-agree.mjs`, `s10.mjs`, `s17.mjs`. |
| `results/` | Commit-worthy result data (JSON and generated Markdown tables). |
| `out/` | Scratch output: the probe bundle and the raw per-engine result files. Ignored by git. |

## Commands

Run from this folder. Each step is one command.

| Command | What it does |
|---|---|
| `pnpm fixtures` | Regenerates the fixture site, the PNGs and `fixtures/manifest.json`. |
| `pnpm serve` | Starts the server on `PORT` (default 4173) and the off-origin copy on `PORT+1`, and prints the harness URL. |
| `pnpm s17` | S17 option matrix and the recommended config. Writes `results/s17-emulation.*`. |
| `pnpm s08` | Builds the bundle, runs mode (a) in Playwright Chromium, Firefox and WebKit, the "fix" route variant for the broken-resources pages, mode (b) in all three, then the agreement. Writes `results/s08-agreement.*`. |
| `pnpm s08:chrome` | Mode (a) in the installed Google Chrome (`channel: "chrome"`), then the agreement again. Not part of `pnpm all`. |
| `pnpm s08:agree` | Recomputes the agreement from whatever is in `out/`, including results posted by real browsers. |
| `pnpm s10` | S10 calibration, 5 reps per page and engine. Writes `results/s10-calibration.*`. |
| `pnpm all` | Everything above except `s08:chrome`, headless. |

Run times on an Apple silicon Mac (2026-12-13), headless:

| Step | Time |
|---|---|
| `pnpm all` | 35–36 min |
| `pnpm s08` | 21.5 min: mode (a) Chromium 191 s, Firefox 195 s, WebKit 272 s; fix route 38 s, 40 s, 57 s; mode (b) 144 s, 169 s, 152 s |
| `pnpm s10` | 11.5 min: 29 page and viewport configs x 5 reps, about 230 s per engine |
| `pnpm s17` | about 3 min, mostly the 8 s timeouts of the Firefox isMobile swap that hangs |
| `pnpm s08:chrome` | 4.5 min (270 s for the harness) |

The runners take flags such as `--engines=chromium,webkit`, `--only=<page substring>`, `--presets=common-phone,laptop`, `--reps=5`, `--name=<label>` (mode a output file) and `--headed`. Without `--headed`, `--chrome` runs Google Chrome in its new headless mode, which is the full browser, unlike Playwright's Chromium headless shell.

## Mode (a) in a real browser

1. `pnpm serve`
2. Open `http://127.0.0.1:4173/__spike/harness/` in Chrome, Firefox and Safari, one at a time. Keep the tab in front: a background tab stops animation frames.
3. The page runs unattended and ends with `done ... out/s08-local-<browser>-<version>.json`.
4. `pnpm s08:agree` adds those files to the agreement tables.

Routes: `inject` serves the fixture with the probe bundle inlined as the first script in `<head>`. `xo` also adds `crossorigin="anonymous"` to every `<script src>`, so script errors and rejections are not muted in the opaque-origin frame. `fix` is `xo` plus the server origin next to `'self'` in the page's CSP, so `connect-src` allows same-server fetches from the opaque origin.

Harness options (query string): `name=<label>`, `hide=covered|opacity|offscreen|visibility|clip|visible`, `route=inject|xo|fix`, `concurrency=<n>` (default 3), `serial=<criteria>` (run these pages one at a time; default `layout-shift,jank`), `only=<page substring>`, `presets=<names>`, `env=0` (skip the hidden-frame experiment).

## Versions

Playwright 1.66.0 with Chromium 160.0.8195.19 (headless shell), Firefox 162.0 and WebKit 27.2; Google Chrome 158.0.8127.108 for `s08:chrome`; Node 26. The font `fixtures/site/fonts/serif.woff2` is KaTeX_Main-Regular from KaTeX 0.18.10 (MIT), copied from `spikes/02-editor`.

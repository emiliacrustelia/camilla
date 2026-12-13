# S10 · Layout shift and jank in Firefox and WebKit

Phase: 04 · Date: 2026-12-13 · Verdict: confirmed with changes

## Question

00 "Early spikes" #10: "Measuring layout shift and jank in Firefox and WebKit (Chromium is native)."

02 §4.3, criteria 1 and 11:

- **Layout shift:** "Firefox/WebKit: probe computing impact × distance from rAF-sampled rects".
- **Jank:** "Firefox/WebKit: probe on gaps between rAF callbacks".

The same section's CONFLICT note says both are approximations, "calibrated against Chromium in the harness suite (§5.1) and labelled 'approx.' in reports".

The phase prompt asks for:

- the error band of each approximation against Chromium's native metrics;
- thresholds labelled "approx." for Firefox and WebKit.

## Why it matters

- **P8:** responsive checks run in each supported browser's engine.
- **DEC-12 criteria 1 and 11:** in CI, these need a usable number in Firefox and WebKit.
- **01 §7.6:** the local pre-flight keeps 1 and 11 advisory. In Firefox or Safari, the approximation is all it has.
- **Phases:** 22 (the check harness and its probes, which depends on S10) and 25 (the local pre-flight runner and its reports in 03 Design 10).

## Setup

| Item | Version |
|---|---|
| OS | macOS (Darwin 25.6), Apple silicon |
| Node | 26.14.0 |
| Playwright | 1.66.0, install scripts off |
| Chromium | 160.0.8195.19 (Playwright build) |
| Firefox | 162.0 (Playwright build) |
| WebKit | 27.2 (Playwright build) |

**Code:** `spikes/04-checks/`, its own pnpm project.
- `probes/00-runtime.js` holds the always-on trackers.
- `probes/01-layout-shift.js` and `probes/11-jank.js` turn them into findings.
- `run/s10.mjs` runs the calibration.
- The fixture pages are under `fixtures/site/calibration/`.

## Method

1. **Calibration pages:**
   - **Layout shift:**
     - one whole-viewport shift of a known size (target CLS 0.05, 0.08, 0.1, 0.13, 0.2, 0.4);
     - two 0.06 shifts 1.6 s apart, in separate session windows, so CLS is 0.06, not 0.12;
     - three realistic pages: a web font swap delayed 800 ms, an image without dimensions delayed 600 ms, and a header that turns `position: fixed` on scroll.
   - **Jank:**
     - one task of 30, 45, 60, 80, 120 or 250 ms, 300 ms after load;
     - a 120 ms inline script that runs before first paint;
     - a 70 ms task in the first scroll event;
     - ten back-to-back 20 ms tasks (no task over 50 ms).
2. **Approximations:**
   - **Layout shift:** every animation frame, the tracker samples the rects of visible elements. For each moved element it computes impact fraction × distance fraction, then groups shifts into session windows the way Chromium does (1 s gap, 5 s cap) and takes the largest window.
   - **Jank, two signals:**
     - the largest gap between rAF callbacks (the method in 02 §4.3);
     - the largest gap in a 10 ms `setTimeout` heartbeat, a spike addition.
3. **Truth:** Chromium's own entries, read with `PerformanceObserver`:
   - `layout-shift`, grouped into session windows;
   - `longtask` and `long-animation-frame` (LoAF).
4. **Runs:**
   - Each page ran in Chromium, Firefox and WebKit, 5 times each, as a top-level page in a Playwright context with the S17 configuration.
   - Viewports: laptop 1920x1080@1 and common phone 390x844@3.
5. **Thresholds:** for each engine, the spike searched for the approximation threshold that best matches Chromium's pass or fail at CLS 0.1 and at tasks over 50 ms, counted per run.

**Reproduce:** `cd spikes/04-checks && pnpm install --frozen-lockfile && pnpm fixtures && pnpm s10`. It takes about 11.5 minutes. Output: `results/s10-calibration.{json,md}`.

## Results

### Layout shift: median of 5 runs

| Page | Viewport | Chromium native (truth) | Chromium approx. | Firefox approx. | WebKit approx. |
|---|---|---|---|---|---|
| Target 0.05 | 1920x1080@1 | 0.05 | 0.05 | 0.05 | 0.05 |
| Target 0.1 | 390x844@3 | 0.1 | 0.1 | 0.1 | 0.1 |
| Target 0.13 | 390x844@3 | 0.13 | 0.13 | 0.13 | 0.13 |
| Target 0.4 | 390x844@3 | 0.4 | 0.4 | 0.4 | 0.4 |
| Two windows (0.06 each) | 390x844@3 | 0.06 | 0.06 | 0.06 | 0.06 |
| Font swap | 390x844@3 | 0.052 | 0.052 | 0.053 | 0 |
| Image without dimensions | 1920x1080@1 | 0.075 | 0.101 | 0.107 | 0.101 |
| Image without dimensions | 390x844@3 | 0.2 | 0.21 | 0.212 | 0.212 |
| Header turns fixed on scroll | 390x844@3 | 0.36 | 0.359 | 0.358 | 0.359 |

The other targets (0.08, 0.2) match in the same way at both viewports; the full table is in `results/s10-calibration.md`.

**Error band, approx. minus truth, per run** (pages whose truth is not zero):

| Engine | Median | Min | Max |
|---|---|---|---|
| Chromium | 0 | −0.001 | +0.026 |
| Firefox | 0 | −0.002 | +0.032 |
| WebKit | 0 | −0.052 | +0.026 |

- The high end comes from the image without dimensions at 1920x1080. The approximation counts more of the moved text than Chromium does.
- WebKit's −0.052 is the font swap. This is an engine difference, not an approximation error: WebKit delays first paint until the font arrives, so the text never shifts.

### Jank: longest task or gap in ms, median of 5 runs

| Page | Chromium long task (truth) | Chromium LoAF | rAF gap (C / F / W) | Timer gap (C / F / W) |
|---|---|---|---|---|
| One 30 ms task | 0 | 0 | 41.6 / 0 / 41 | 0 / 0 / 0 |
| One 45 ms task | 0 | 55.7 | 56.1 / 51 / 48 | 45.5 / 47 / 48 |
| One 60 ms task | 60 | 62.4 | 65.8 / 62 / 63 | 62.6 / 62 / 62 |
| One 120 ms task | 120 | 120.3 | 125.9 / 125 / 135 | 120.6 / 122 / 122 |
| 120 ms before first paint | 120 | 125 | 0 / 0 / 0 | 125.6 / 125 / 123 |
| 70 ms task during scroll | 70 | 81.5 | 86.8 / 77 / 87 | 76.9 / 73 / 79 |
| Ten 20 ms tasks | 0 | 0 | 0 / 40 / 43 | 40.3 / 0 / 0 |

C, F and W stand for Chromium, Firefox and WebKit. Median frame interval: 16.7 ms in Chromium and WebKit, 8 ms in Firefox.

**Error band, gap minus task length** (median):

| Signal | Chromium | Firefox | WebKit |
|---|---|---|---|
| rAF gap | +8.4 ms | +4.5 ms | +12 ms |
| Timer gap | +0.65 ms | +2 ms | +3 ms |

Both signals have a minimum of −120 ms: the task before first paint, which rAF can't see at all.

### Thresholds that best match Chromium's verdict

| Engine | CLS approx. > | Agree | Range with equal score | rAF gap > | Agree | Timer gap > | Agree | Range |
|---|---|---|---|---|---|---|---|---|
| Chromium | 0.102 | 100/100 | 0.102–0.128 | 62 ms | 40/45 | 60 ms | 45/45 | 46–60 ms |
| Firefox | 0.107 | 100/100 | 0.107–0.128 | 53 ms | 40/45 | 60 ms | 45/45 | 47–60 ms |
| WebKit | 0.102 | 100/100 | 0.102–0.128 | 60 ms | 39/45 | 60 ms | 45/45 | 49–60 ms |

- At the criterion's own threshold, CLS 0.1, the approximation gives 5 false positives in every engine, all on the image page at 1920x1080 (approx. 0.101 vs native 0.075).
- The largest timer gap on a quiet page was 52 ms.

### Two side findings

- **LoAF is not a task measure.** A single 45 ms task produced a 55.7 ms long animation frame, because the frame also includes style, layout and paint. Criterion 11 says "main-thread tasks > 50 ms", and Chromium's `longtask` entries measure exactly that.
- **Frame layout shifts.** Chromium's native layout-shift entries in sandboxed frames pick up the frame's own resize. This is an S08 issue, covered in `S08-preflight-agreement.md`.

## Verdict

**Confirmed with changes.**

**Layout shift (rAF approximation, 02 §4.3):**
- It works as designed. On every calibration page and in all three engines it matches Chromium's native value to within −0.002 to +0.032.
- The one larger gap, WebKit's font swap, is a real engine difference.
- Firefox and WebKit can use it with an "approx." threshold of **CLS > 0.11**, which agrees with Chromium on all 100 runs in every engine.

**Jank (rAF-gap method):**
- It is not good enough:
  - it can't see tasks before first paint;
  - it reads 5–17 ms high because callbacks align to frames;
  - it agrees with Chromium on only 39–40 of 45 runs.
- A 10 ms timer heartbeat tracks the task length within +0.65 to +3 ms (median) and agrees on 45 of 45 runs, so it should replace the rAF gap for Firefox and WebKit, with an "approx." threshold of **timer gap > 60 ms**.

Chromium's own check should count `longtask` entries rather than LoAF frames, because LoAF flags 45 ms tasks.

## Design impact

| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|
| 02 §4.3 criterion 1 | Keep the rAF impact × distance approximation for Firefox and WebKit, with session windows (1 s gap, 5 s cap) and an "approx." threshold of CLS > 0.11 (Chromium native stays at 0.1) | PROPOSAL | 22, 25 |
| 02 §4.3 criterion 11 | Firefox and WebKit: replace "gaps between rAF callbacks" with a 10 ms timer heartbeat, threshold gap > 60 ms, labelled "approx."; report the rAF gap only as context | PROPOSAL | 22, 25 |
| 02 §4.3 criterion 11 | Chromium: decide on `longtask` entries over 50 ms (the criterion's wording) and use LoAF only to attribute the script; LoAF `duration` includes rendering and flags a 45 ms task | PROPOSAL | 22 |
| 02 §4.3 CONFLICT note, §5.1 | The calibration pages and `run/s10.mjs` are the starting point for the harness calibration suite the note asks for | PROPOSAL | 22 |

## Fallback (if refuted)

Not needed. The fallback for criterion 11, the timer heartbeat, is in the Design impact table.

## Follow-ups

- **The user decides:** the three PROPOSALs (CLS approx. threshold, timer heartbeat with its threshold, `longtask` for Chromium).
- **Phase 22:** rerun the calibration in CI on Linux. These numbers are from macOS on Apple silicon and headless browsers. CI machines are slower, so the 52 ms quiet-page gap may grow.
- **Phase 22:** WebKit's font-swap behaviour means CLS from fonts can't be seen in WebKit at all. Criterion 2 (blank screen, font-swap reflow) covers fonts in CI.

## Sources

- `planning/design/02-edit-render-publish-and-github.md` §4.3 (criteria table and CONFLICT note).
- `planning/design/01-system-architecture.md` §7.6.
- `planning/ARCHITECTURE_NOTES.md` DEC-12, DEC-17 (S11 CLS numbers).
- Chromium Layout Instability API: session windows of at most 5 s with gaps under 1 s.
- `spikes/04-checks/results/s10-calibration.md` (full tables, all pages and viewports).

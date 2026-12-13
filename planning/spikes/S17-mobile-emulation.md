# S17 · Mobile emulation per Playwright engine

Phase: 04 · Date: 2026-12-13 · Verdict: confirmed with changes

## Question

02 §4.3: "**Per page and P6 viewport:** a fresh context with viewport, `deviceScaleFactor` and, on tablets and phones, `hasTouch` (per-engine mobile emulation is a spike)."

The phase prompt asks for each engine's support for `viewport`, `deviceScaleFactor`, `hasTouch` and `isMobile`, and for the settings to use on tablets and phones.

## Why it matters

- **P6:** the seven viewports carry a device pixel ratio, and tablets and phones are touch devices.
- **P8:** checks run in Chromium, Firefox and WebKit.
- **DEC-12:** the criteria depend on emulation in two ways:
  - Criteria 6 (small text) and 7 (tap targets) only make sense on phones and tablets.
  - Criteria 4 (horizontal overflow) and 9 (resize and rotation) depend on the layout viewport.
- **Phase 22:** builds the harness with these context settings.
- **Phase 25:** the local pre-flight has no emulation at all (01 §7.6), so S08 compares it against the settings chosen here.

## Setup

Same machine and versions as S10:
- macOS (Darwin 25.6) on Apple silicon;
- Node 26.14.0, Playwright 1.66.0;
- Chromium 160.0.8195.19, Firefox 162.0, WebKit 27.2 (Playwright builds).

**Code:** `spikes/04-checks/run/s17.mjs`. The recommended configuration is `contextFor` in `run/common.mjs`, which S08 and S10 also use. Fixture pages are under `fixtures/site/env/`.

## Method

1. **Option matrix:** for each engine and two sizes, phone 390x844 and tablet 768x1024, every combination of:
   - `deviceScaleFactor` (1, or the P6 value);
   - `hasTouch` (on or off);
   - `isMobile` (on or off).
2. **For each combination, record:**
   - **Context:** whether `browser.newContext` accepts it.
   - **Viewport and DPR:** `innerWidth` and `innerHeight`, `devicePixelRatio`, and `visualViewport` size and scale.
   - **Input features:** the media queries `(pointer: coarse)`, `(hover: none)` and `(any-pointer: coarse)`, plus `navigator.maxTouchPoints` and `'ontouchstart' in window`.
   - **Meta viewport:** the layout width of a page with `<meta name="viewport" content="width=device-width, initial-scale=1">` and of the same page without it.
   - **Taps:** which events `page.tap` and `touchscreen.tap` produce.
   - **Layout shift:** Chromium's native value on a page whose banner arrives late, next to the S10 approximation.
   - **Rotation:** resize events during a width/height swap, on a narrow page and on a page with a 900 px table.
3. **Recommended configuration:** checked across all seven P6 presets.

**Reproduce:** `cd spikes/04-checks && pnpm install --frozen-lockfile && pnpm fixtures && pnpm s17`. It takes about 3 minutes. Output: `results/s17-emulation.{json,md}`.

## Results

### Every option is accepted

All 8 combinations for each engine and size (48 contexts in all) were accepted. `deviceScaleFactor` sets `devicePixelRatio` exactly in every engine.

### What each option changes

| Effect | Chromium | Firefox | WebKit |
|---|---|---|---|
| `hasTouch`: `(pointer: coarse)`, `(hover: none)`, `(any-pointer: coarse)` | all match | all match | all match |
| `hasTouch`: `navigator.maxTouchPoints` | 1 | **0** | **0** |
| `hasTouch`: `'ontouchstart' in window` | yes | yes | yes |
| `page.tap` events | pointerdown (touch), touchstart, touchend, mousedown, click (touch) | same as Chromium | same, but the click reports `pointerType` **mouse** |
| `page.tap` without `hasTouch` | error | error | error |
| `isMobile`, page without meta viewport | 980 px layout, scale 0.398 on a phone | same | same |
| `isMobile`, page with meta viewport | 390 px layout (honoured) | same | same |
| `isMobile`: native CLS on the late-banner page | **0** (0.193 without `isMobile`) | no native API | no native API |
| `isMobile`: resize events per swap | 2 (1 without) | 1 | 2 (1 without) |
| `isMobile`: swap on a page wider than the viewport | ok | **`setViewportSize` hangs** | ok |

### Recommended configuration across the seven P6 presets

| Preset | `viewport` | `deviceScaleFactor` | `hasTouch` | `isMobile` | What the page sees in all three engines |
|---|---|---|---|---|---|
| Laptop | 1920x1080 | 1 | off | off | 1920x1080, DPR 1, fine pointer |
| Tablet portrait | 768x1024 | 2 | on | off | 768x1024, DPR 2, coarse pointer, `hover: none` |
| Tablet landscape | 1280x800 | 2 | on | off | 1280x800, DPR 2, coarse pointer |
| Small phone | 360x640 | 3 | on | off | 360x640, DPR 3, coarse pointer |
| Common phone | 390x844 | 3 | on | off | 390x844, DPR 3, coarse pointer |
| Large phone | 430x932 | 3 | on | off | 430x932, DPR 3, coarse pointer |
| Phone | 414x896 | 3 | on | off | 414x896, DPR 3, coarse pointer |

With this configuration, every engine reports the same viewport, DPR and media-query results for every preset. That is what lets S08 compare engines cell by cell.

## Verdict

**Confirmed with changes.**

- `viewport`, `deviceScaleFactor` and `hasTouch` work the same way in Chromium, Firefox and WebKit, and are enough for the P6 presets.
- **`isMobile` should stay off in all three engines.** It is accepted everywhere and makes a page without a meta viewport lay out at 980 px, as a phone would. But it has side effects that break checks:
  - In Chromium it **suppresses native layout-shift entries** (0 instead of 0.193), which would hide criterion 1.
  - In Firefox it makes `setViewportSize` **hang** during the rotation swap (criterion 9) on any page wider than the viewport.
  - In Chromium and WebKit it doubles the resize events per swap.
- The one thing `isMobile` adds, the 980 px fallback layout, is better caught by a **static lint**: "page has no `<meta name="viewport" content="width=device-width">`". S08 shows this lint also closes criterion 6's false negatives.
- **Firefox and WebKit report `maxTouchPoints` 0** even with `hasTouch`. Probes must detect touch with `(pointer: coarse)`, not `maxTouchPoints`.
- **WebKit's synthetic click after a tap** reports `pointerType: "mouse"`. No DEC-12 probe depends on it, but module checks should not rely on it.

## Design impact

| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|
| 02 §4.3, "Per page and P6 viewport" | Settle the spike: `viewport` and `deviceScaleFactor` from P6 in every engine, `hasTouch` on tablets and phones, `isMobile` off in all three engines | PROPOSAL | 22 |
| 02 §4.3 criterion 6 (and 02 §2.6 pre-flight lints) | Add a static lint for a missing or wrong `<meta name="viewport">`, reported under criterion 6, since without `isMobile` the engines don't show the 980 px fallback | PROPOSAL | 22, 25 |
| 02 §4.4 (module checks) and the probe helpers | Probes detect touch with `matchMedia('(pointer: coarse)')`, not `navigator.maxTouchPoints` (0 in Firefox and WebKit under emulation) | PROPOSAL | 22, 26 |

## Fallback (if refuted)

Not needed.

## Follow-ups

- **The user decides:** the three PROPOSALs.
- **Phase 22:** re-check `isMobile` when Playwright is upgraded. Turn it on per engine only if the layout-shift suppression and the Firefox hang are gone, and S08's agreement table stays the same.

## Sources

- `planning/REQUIREMENTS.md` P6, P8.
- `planning/design/02-edit-render-publish-and-github.md` §4.1, §4.3, §4.4.
- `planning/design/01-system-architecture.md` §7.6.
- Playwright 1.66.0 `browser.newContext` options (`viewport`, `deviceScaleFactor`, `hasTouch`, `isMobile`), as observed in the runs above.
- `spikes/04-checks/results/s17-emulation.md` (the full matrix).

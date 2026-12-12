# Phase 04 · Spikes: pre-flight probes, Firefox/WebKit metrics, mobile emulation, metadata stripping

**Iteration:** 0 (spikes) · **Depends on:** 00 · **Branch:** `phase/04-spikes-checks-metadata` · **Plan mode:** recommended
**Checkpoints:** 🧪 at the end (the results may change 01 §7.6, 02 §4.3, 01 §3.4)

## Goal

Measure what the responsive checks can do locally and in each engine (S08, S10, S17), and find a lossless way to strip location and camera metadata (S12), before phases 13 and 22 depend on them.

## Read first

- 00-overview "Early spikes" #8, #10, #12.
- P4–P8; DEC-12 (criteria 1–16); DEC-14 D10, D11, D16.
- 01 §7.6 (local pre-flight runner), §3.4 (location and camera metadata).
- 02 §2.6, §4.1–§4.4 (harness, criteria table, module checks).
- research/failed-saves-and-viewports.md Part 2.
- 04 T6.5, M12.

## Preconditions and checkpoints

- Network installs (Playwright and its browsers; image test corpora from known open sources; candidate Rust crates) need the user's OK.
- Code goes in `spikes/04-checks/` and `spikes/04-metadata/`.

## Tasks

1. **Fixture pages.** Build a small static fixture site with one known-good and one known-bad page per criterion 1–12 (02 §4.3 table), served the way Pages serves them. Use plain HTML and CSS with no design; these are test fixtures.
2. **S08: local pre-flight agreement** (01 §7.6).
   - Implement prototype in-page probes for criteria 3–10 and 12, as plain JS `(ctx) => Finding[]`.
   - Run them (a) in a hidden `sandbox="allow-scripts"` iframe at each P6 width, without DPR or touch emulation, in each engine's normal browser; and (b) in Playwright with the full P6 viewports (DPR, touch).
   - Make an agreement table per criterion × engine (true positives, false positives, false negatives).
   - Recommend which criteria **block** locally and which stay advisory. 01 §7.6 proposes that 3–10, 12 and module checks block, 1 and 11 are advisory, and 2 runs in CI only.
3. **S10: layout shift and jank in Firefox and WebKit** (02 §4.3 CONFLICT note). Implement the approximations: layout shift from rAF-sampled rects (impact × distance), and jank from gaps between rAF callbacks. Calibrate them against Chromium's Layout Instability and Long Animation Frames on the fixtures. Report the error bands and propose thresholds, labelled "approx.".
4. **S17: mobile emulation per engine** (02 §4.3): which of `viewport`, `deviceScaleFactor`, `hasTouch` and `isMobile` each Playwright engine supports, and how the harness should configure tablets and phones in Firefox and WebKit.
5. **S12: lossless metadata removal** (01 §3.4, D10).
   - For JPEG, PNG, WebP and HEIC, find pure-Rust ways to:
     - (a) **detect** EXIF GPS, XMP/IPTC location, owner names, and camera or lens serial numbers;
     - (b) **remove** only those segments, keeping the pixels byte-identical (compare decoded pixel hashes) and keeping orientation.
   - Evaluate candidate crates (check licences against `deny.toml`, wasm need: none, since this is service-side), or a small custom segment rewriter.
   - For HEIC, if no lossless pure-Rust path exists, propose warn-only for HEIC as a **PROPOSAL** (it changes D10's "offers to strip").
6. Reports: `S08-preflight-agreement`, `S10-ff-webkit-metrics`, `S17-mobile-emulation`, `S12-metadata-strip`.

## Security actions

None to implement. S12 feeds M12(b).

## Acceptance criteria

- Four reports with verdicts and data tables. The fixture site and probes are reproducible with one command each (recorded in the reports).
- S12: for each format, a test image with GPS and a serial number shows detection and a lossless strip (pixel hash equal), or a clearly stated limit.

## Documentation

`planning/spikes/README.md` rows. No feature docs.

## Subagents

Checks (S08, S10, S17) and metadata (S12) are independent. Use two subagents.

## Wrap-up

PROGRESS.md `blocked` (🧪). Open the PR. **Stop.** Highlight any change to the local blocking set (01 §7.6) or to D10 for HEIC; those need the user's decision.

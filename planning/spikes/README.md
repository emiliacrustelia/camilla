# Spikes

Short experiments that test risky design claims before the code depends on them. S01–S12 are the early spikes in [`../design/00-overview.md`](../design/00-overview.md) ("Early spikes (iteration 0)"). S13–S18 are further items that 01, 02 and 04 mark as "spike" or "unverified".

Each spike ends with a findings report (`S<NN>-<slug>.md`, written with the `spike-report` skill) and a 🧪 checkpoint: the user reads the verdict and confirms any change to the design before dependent phases start. Spike code lives in `spikes/<phase>-<topic>/` at the repo root, outside the Cargo and pnpm workspaces.

| Spike | Question | Source | Phase | Report | Verdict |
|---|---|---|---|---|---|
| S01 | Can a GitHub App user token with Repository creation create a personal repo (and can an installation start with zero repos)? | 00 #1; 02 J1.4 | 03 | — | — |
| S02 | Does the app manifest flow accept a loopback `redirect_url`? | 00 #2; 02 J1.2; DEC-3 | 03 | — | — |
| S03 | Tiptap inside shadow DOM; the annotation mark and node marks; the Markdown and annotation round trip | 00 #3; DEC-6; spec §4 | 02 | [S03](S03-tiptap-shadow-dom.md) | Confirmed with changes, awaiting acceptance: Tiptap 3.35.2 in a Lit open shadow root passes 25 checks in Chromium, Firefox and WebKit; cover sets match the oracle and RT1 holds exactly on 8 fixtures; the editor must adopt ProseMirror's CSS in the shadow root; spec §7.7 name clash resolved by the user (`anchor_ref`, `anchor_block`) |
| S04 | wasmtime: forwarding module imports to render-core in another Store; parent calls across Stores | 00 #4; 01 §3.5, §4.4 | 01 | [S04](S04-wasmtime-cross-store.md) | Confirmed with changes, accepted 2026-12-12: forwarding, depth-8 error and epoch deadline work; a render-core trap poisons both Stores, so rebuild render-core's Store after any trap; the host call stack is the only re-entry guard |
| S05 | jco vs wasmtime on identical bytes (determinism smoke test in three engines) | 00 #5; 01 §3.6 | 01 | [S05](S05-jco-determinism.md) | Confirmed with changes, accepted 2026-12-12: identical HTML in wasmtime (4 configs) and jco in Chromium, Firefox and WebKit; only NaN bits differ; BOM decoding differs between hosts |
| S06 | Does auto-merge survive a writer's force-push to the save branch? | 00 #6; 02 §2.4 | 03 | — | — |
| S07 | Is Actions: read enough to download check artifacts (screenshots)? | 00 #7; 02 §4.5; D15 | 03 | — | — |
| S08 | Local pre-flight probes in a sandboxed frame: which criteria agree with CI closely enough to block? | 00 #8; 01 §7.6; D11 | 04 | — | — |
| S09 | Attesting the Pages artifact: path and action | 00 #9; 02 §4.6 | 03 | — | — |
| S10 | Measuring layout shift and jank in Firefox and WebKit | 00 #10; 02 §4.3 | 04 | — | — |
| S11 | KaTeX rendering and the pinned-version match between editor and site | 00 #11; DEC-7; 04 M16 | 02 | [S11](S11-katex-pin.md) | Confirmed with changes, awaiting acceptance: pin KaTeX 0.18.10 (all six advisories fixed) with `trust: false`, `maxExpand: 1000`, `maxSize: 10`, `strict: "error"`; Tiptap and plain `katex.render` give identical HTML; nesting depth, not expansion, crashes Chromium; TeX rendered in the reader's browser gives CLS about 0.19–0.24 on mobile, above DEC-12 check 1; CONFLICT resolved by the user: pre-render KaTeX at build time |
| S12 | Lossless removal of location and camera metadata for JPEG, PNG, WebP and HEIC | 00 #12; 01 §3.4; D10 | 04 | — | — |
| S13 | Markdown parser: pulldown-cmark offsets vs comrak sourcepos, against the spec's atom and gap model | 01 §3.1 | 01 | [S13](S13-markdown-parser.md) | Confirmed with changes, accepted 2026-12-12: pulldown-cmark 0.13.6 with a two-pass math mask; spec §1.6 CONFLICT resolved: serializer escapes `\[^` |
| S14 | Hayagriva: CSL-JSON mapping, APA and Chicago styles, citation clusters for APA groups, wasm32 with no imports | 01 §3.1, §5.2; spec §7.3–§7.4 | 01 | [S14](S14-hayagriva-csl.md) | Confirmed with changes, accepted 2026-12-12: zero function imports; APA clusters and Chicago notes match the cases; date ranges panic; spec §7.3 CONFLICT resolved: set the APA group delimiter |
| S15 | `Component::serialize`/`deserialize` safety and the `.cwasm` cache | 01 §2.2; 04 T4.9 | 01 | [S15](S15-cwasm-cache.md) | Confirmed with changes, accepted 2026-12-12: deserialize is unsafe as documented; wasmtime checks only the major version and ignores NaN canonicalization, so key the cache on full version + config hash |
| S16 | Does a `required_signatures` ruleset accept squash auto-merge commits? | 02 §4.7 | 03 | — | — |
| S17 | Per-engine mobile emulation (touch, DPR) in Playwright for Firefox and WebKit | 02 §4.3 | 04 | — | — |
| S18 | Azure Artifact Signing availability for an individual in the user's region | 02 §5.3 | 31 | — | — |

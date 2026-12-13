# S11 · KaTeX pin: one version and one option set for the editor and the site

Phase: 02 · Date: 2026-12-12 · Verdict: confirmed with changes

## Question

00-overview "Early spikes" #11: "KaTeX rendering and the pinned-version match between editor and site."

DEC-7: "The published page carries the LaTeX source (`render-core` passes math through intact) plus KaTeX's script, CSS and fonts. The editor uses Tiptap's KaTeX extension. **Pin the same KaTeX version** in the editor and the published site so they match." DEC-7 also asks to "limit the repaint and layout shift as formulas render (P4), for example by rendering math early in page load and reserving space".

04 M16: "≥ 0.16.10 with vendored checksums; `trust: false`, `maxExpand: 1000`, `maxSize`, `strict`; upgrades by reviewed diff". Exit criterion: "The advisory macro corpus renders within budget".

Sub-claims tested (phase 02 prompt, task 5):

1. One KaTeX version, at least 0.16.10, satisfies `@tiptap/extension-mathematics`' peer range and has no known advisory.
2. With the M16 options, the HTML that Tiptap's extension produces is byte-identical to the HTML a plain page script produces with `katex.render` / `katex.renderToString`, in Node and in Chromium, Firefox and WebKit.
3. The macro corpus modelled on CVE-2024-28243 and CVE-2024-28244 (plus the trust advisories) stays within budget: an error, not a hang.
4. The layout shift of a page with display math when KaTeX loads late (DEC-12 checks 1 and 16), and whether reserving space or pre-rendered HTML avoids it.

## Why it matters

- Phase 18 (reader, page runtime) vendors KaTeX and writes the bootstrap of spec §3.5. Phase 19 (blog editor) configures Tiptap's Mathematics extension. Both must use the version and options recorded here (`.claude/rules/page-runtime.md`, "KaTeX").
- 04 M16 and T8.4 are open until a version and options are recorded and the advisory corpus passes.
- DEC-12 checks 1 (CLS at or below 0.1) and 16 (no raw LaTeX left, no shift) run on every published page with math. If late KaTeX alone breaks check 1, the page design (spec §3.5, §3.10) needs a change.

## Setup

| Item | Version |
|---|---|
| OS | macOS 26.7.3 (25G342), arm64 |
| Node | v26.14.0 |
| KaTeX | 0.18.10 (`spikes/02-editor/pnpm-lock.yaml`; no other version is resolved) |
| @tiptap/core, starter-kit, extension-mathematics | 3.35.2 (peer `katex: ^0.16.4 \|\| ^0.17.0 \|\| ^0.18.0`) |
| Vite | 8.4.2 (build, then `vite preview` on 127.0.0.1:5311) |
| Playwright | 1.66.0 |
| Chromium | 160.0.8195.19 |
| Firefox | 162.0 |
| WebKit | 27.2 |

Code: `spikes/02-editor/katex/` (own folder of the phase 02 spike project; S03 owns `tiptap/` and `e2e/`).

| File | Purpose |
|---|---|
| `options.mjs` | The pinned version and the M16 option object, shared by every path |
| `corpus/extract-spec.mjs` → `corpus/spec.json` | Formulas from `planning/design/annotation_ref/cases` and `examples`, found by `annref.py render` |
| `corpus/common.mjs` | 30 everyday formulas (environments, accents, fonts, SVG glyphs, Unicode, strict-mode triggers) |
| `corpus/macro.mjs` | 30 advisory and stress formulas, m01–m30 |
| `node-render.mjs` → `results/node.json` | `renderToString` in Node, one worker thread per formula, 10 s hard timeout |
| `prepare.mjs` | Vendors `katex.min.js`, `katex.min.css` and the 20 woff2 fonts into `public/vendor/katex/` with `SHA256SUMS`; writes the corpora and the layout-shift pages (all gitignored) |
| `src/tiptap-main.js`, `tiptap.html` | Path 1: Tiptap editor with `BlockMath` and `InlineMath`; reads each node view's HTML |
| `public/plain-compare.js`, `plain.html` | Path 2: classic page script with the vendored `katex.min.js`, under the M7 site CSP |
| `cls-probe.js` | Layout-shift probe injected before page scripts |
| `run-browsers.mjs` → `results/browsers-compare.json`, `results/browsers-cls.json` | Playwright runner for both comparisons and the CLS pages |

Network: the pages only reach `http://127.0.0.1:5311`; the Playwright context aborts every other request. Release notes and advisories were read with read-only `gh api` calls; nothing was installed.

## Method

Reproduce (from the repo root):

```sh
cd spikes/02-editor
pnpm run s11:corpus     # extract the spec formulas -> katex/corpus/spec.json
pnpm run s11:node       # Node: budget, errors, strict codes, trust/macro extras -> katex/results/node.json
pnpm run s11:compare    # vendor + build + 3 engines: Tiptap vs plain vs Node, byte for byte
pnpm run s11:cls        # vendor + build + 3 engines: layout shift, 8 variants x 2 viewports x 3 runs
pnpm run s11:all        # all of the above
```

1. **Version.** Read the peer range in `@tiptap/extension-mathematics/package.json`, the KaTeX GitHub advisories (`gh api repos/KaTeX/KaTeX/security-advisories`), the release notes of v0.17.0–v0.19.1 and `gh api repos/KaTeX/KaTeX/compare/v0.18.10...v0.19.1`.
2. **Options.** Fix one option object in `options.mjs`; add `displayMode` per formula. Every path imports or receives this object unchanged.
3. **Corpus.** Spec: every `.math` element `annref.py render` emits for the cases and examples (invalid cases retried with their `[]{…}` markers removed): 11 distinct formulas from 12 sources. Common: 30 formulas. Macro: 30 formulas. For the byte comparison each spec and common formula also runs in the other mode, 112 items in all.
4. **Node budget** (`s11:node`). For each formula, in its own worker thread: one cold `renderToString`, then up to 20 warm runs (stopping after 2 s), recording time, the error raised, strict codes and output size. A 10 s timeout would mark a hang. Macro items carry an expectation (error span, renders, or either) and output checks: no `<img>`, `<a>`, `href`, `on*`, `id`, reserved classes or `position` in start tags; no size above `maxSize` in `style` or MathML size attributes.
5. **Byte comparison** (`s11:compare`). Per engine, one formula per `page.evaluate`:
   - path 1: `editor.commands.setContent()` with a `blockMath` or `inlineMath` node, then the node view's `innerHTML`, plus `renderToString` from the bundled `katex.mjs`;
   - path 2: `katex.render()` into an attached `.math` element (the spec §3.5 call), its `innerHTML`, plus `renderToString` from the vendored `katex.min.js`;
   - Node: `renderToString` from `katex.mjs`.
   Results cross the protocol as SHA-256 digests. Where DOM and string differ, both are compared again after a canonical walk (attributes sorted by name, `style` through the engine's CSSOM). A second editor, configured as the extension's README shows (`Mathematics.configure({ katexOptions })`), checks the shared-options set-up. A layout pass renders each macro formula into an attached element and waits two frames, as a published page would.
6. **Layout shift** (`s11:cls`). One article (three paragraphs with inline math, four display formulas from the corpus) in eight variants; Playwright delays the named resource by 1000 ms with `route`. Viewports `1280x800@1` and `390x844@3`, three runs each, medians reported. Native CLS sums `layout-shift` entries where the engine supports them. Approximate CLS (all engines) samples, every animation frame, the start position of each block in the article, each `.math` element and each text node; a move of 3 CSS px or more adds impact fraction × distance fraction. `rawTeXLeft` counts `.math` elements with no `.katex` inside after rendering (DEC-12 check 16).

## Results

### 1. Version

| Version | Status | In Tiptap peer range | Advisories open |
|---|---|---|---|
| 0.18.10 (2026-09-30) | latest non-deprecated 0.18.x | yes | none |
| 0.18.11 (2026-10-01) | deprecated on npm: "Accidentally published with breaking changes. Use 0.19.0 instead." | yes | none |
| 0.19.0, 0.19.1 | current | no (`^0.18.0` excludes 0.19) | none |

KaTeX advisories (`gh api repos/KaTeX/KaTeX/security-advisories`):

| CVE | GHSA | Summary | Patched in | 0.18.10 |
|---|---|---|---|---|
| CVE-2024-28243 | GHSA-64fm-8hw2-v72w | maxExpand bypassed by `\edef` | 0.16.10 | fixed |
| CVE-2024-28244 | GHSA-cvr6-37gx-v8wc | maxExpand bypassed by Unicode sub/superscripts | 0.16.10 | fixed |
| CVE-2024-28245 | GHSA-f98w-7cxr-ff2h | `\includegraphics` does not escape filename | listed as "0.6.10" (text says v0.16.10) | fixed |
| CVE-2024-28246 | GHSA-3wc5-fcw2-2329 | protocol case not normalised in trust callbacks | 0.16.10 | fixed |
| CVE-2025-23207 | GHSA-cg87-wmx4-v546 | `\htmlData` does not validate attribute names | 0.16.21 | fixed |
| CVE-2026-103923 | GHSA-238p-pmpm-9mq7 | existing prototype pollution can bypass trust | 0.18.2 | fixed |

v0.18.10...v0.19.1 contains no security fix. The changes: 0.18.11 reports missing character metrics through `strict` (#4243); 0.19.0 makes that a breaking change ("Missing character metrics now reported via strict with error code symbolNotInFont … producing errors in strict: "error" mode"); 0.19.1 allows `%` in raw arguments (#4307). Also relevant for upgrades: 0.18.0 prefixed KaTeX's CSS classes (`katex-base`, `katex-strut`, `katex-rule`, …; `mord`, `vlist` and similar are unchanged), so selectors and allowlists written against 0.16 break.

`node_modules/.pnpm` also holds a stale `katex@0.18.11` directory from an earlier install. The lockfile, `node_modules/katex` and the extension's own `katex` link all resolve to 0.18.10, and every page reports `katex.version === "0.18.10"`.

Vendored files (`katex/public/vendor/katex/SHA256SUMS`):

```text
f76ac5391ddb3465afbff9f22394841ed065f5f45b5444c2d120b5126b6d56a5  katex.min.css
608ba65190845e9a9b6865ec75cd5d04fa9bc1ef86a6d23e6b01340d5f55eee3  katex.min.js
```

### 2. Options chosen for M16

```js
{
  trust: false,
  maxExpand: 1000,
  maxSize: 10,
  strict: "error",
  throwOnError: false,
  output: "htmlAndMathml",
  // displayMode: false for inline math, true for display math (per formula)
  // no `macros` key, no `globalGroup`
}
```

| Option | Value | Why (evidence below) |
|---|---|---|
| `trust` | `false` | M16. With `trust: true`, `\href{JavaScript:alert(1)}{x}` emits `<a href="JavaScript:alert(1)">` even under `strict: "error"`, so `trust: false` is the only guard for `\href` and `\url`. |
| `maxExpand` | `1000` | M16. Every expansion attack in the corpus stops with "Too many expansions" in 3 ms or less; the advisory's own legitimate test (256 expansions) still renders. |
| `maxSize` | `10` (em) | Caps `\rule`, `\kern`, `\hspace`, `\mskip`: `\rule{100000em}{100000em}` renders 10 em × 10 em. 10 em inside `.katex` (font-size 1.21 em) is about 194 px at a 16 px base, under the 390 px narrow viewport, so one sized element cannot widen the page alone (DEC-12 check 13). No spec or common formula uses a size above 2 em. |
| `strict` | `"error"` | (a) Defence in depth: `\htmlClass`, `\htmlId`, `\htmlStyle`, `\htmlData` raise the `htmlExtension` strict code and become error spans even with `trust: true`. (b) No console output on published pages ("warn" logs). (c) The editor shows the same error box as the site, so the author fixes it before publishing. Cost: in the common corpus, `é` in math mode (`unicodeTextInMathMode`) and a trailing `%` comment (`commentAtEnd`) become errors; `\newline` in display mode (`newLineInDisplayMode`) changes behaviour without an error. |
| `throwOnError` | `false` | Spec §3.5 bootstrap. Parse errors render as `span.katex-error` with the TeX as text, not exceptions. |
| `output` | `"htmlAndMathml"` | The KaTeX default, stated so an upgrade can't change it silently. The MathML part is the accessible text (spec §3.8). |
| `macros` | absent | KaTeX writes `\gdef` into a caller-supplied `macros` object. Measured: with a shared `macros: {}`, `\gdef\leak{Q}` in one formula makes `\leak` render "Q" in the next, and the object holds `\leak` afterwards. Without the key, nothing leaks. Tiptap passes one `katexOptions` object to every node view. |

Prototype pollution (CVE-2026-103923): with `Object.prototype.trust = true`, `\href{https://example.org}{x}` emits no `<a>`, with our options and with options that omit `trust`.

### 3. Byte comparison

112 items per engine (spec 11, common 30, macro 30, plus the 41 spec and common formulas in the other mode).

| Comparison | Chromium 160 | Firefox 162 | WebKit 27.2 |
|---|---|---|---|
| Node `renderToString` = page `renderToString` (vendored `katex.min.js`) | 110/110 | 112/112 | 112/112 |
| Node `renderToString` = Tiptap page `renderToString` (bundled `katex.mjs`) | 110/110 | 112/112 | 112/112 |
| **Tiptap node view `innerHTML` = plain `katex.render` `innerHTML`** | **110/110** | **112/112** | **112/112** |
| Tiptap error path (`*-math-error`, raw TeX as text) taken | 0 | 0 | 0 |
| Plain `katex.render` `innerHTML` = `renderToString`, raw bytes | 13/112 | 13/112 | 13/112 |
| … same tree after the canonical walk | 88/112 | 88/112 | 88/112 |
| README set-up (`Mathematics.configure`) = per-node set-up, display items | 3/41 | 3/41 | 3/41 |
| Failed | m25, m29: renderer crashed | none | none |

**Rerun by the phase lead (2026-12-12).** A second `s11:compare` run reproduced every figure above except one Chromium cell: Tiptap = plain was 109/110, because m30 (deep `\left(`) took Tiptap's error path in Chromium while the plain render succeeded. This is the stack-dependent `RangeError` described under the macro budget: whether a deep `\left` throws depends on the stack left at the call, so the two render paths can differ for that formula. Every other formula matched byte for byte.

Across engines, `katex.render`'s `innerHTML` is byte-identical for 75 of 112 items. After the canonical walk all 110 items that rendered in all three engines are identical.

Every difference has one of these causes; none is visible on screen:

| Difference | Where | Cause |
|---|---|---|
| `style="height:0.4306em;"` vs `style="height: 0.4306em;"` | DOM vs string, every engine | The DOM path sets `element.style`, which the engine's CSSOM re-serialises. |
| `class="mord" style=…` vs `style=… class="mord"` | Chromium vs Firefox, DOM | Attribute order of the serialised DOM depends on the engine. |
| `<span class="">` vs `<span>` | DOM vs string | KaTeX's DOM path writes an empty `class` on vlist children; `renderToString` omits it. |
| `<svg xmlns="http://www.w3.org/2000/svg" …>` vs `<svg …>` | DOM vs string (`\sqrt`, accents, braces) | `renderToString` writes `xmlns`; `createElementNS` doesn't. |
| `<mtext> </mtext>` vs a bare text node | DOM vs string, MathML only (`\,` and other fixed spaces) | KaTeX's `SpaceNode.toMarkup` wraps the space in `<mtext>`; `toNode` doesn't (`src/mathMLTree.ts`). |
| Tree flattened below depth 512 | String parsed by the HTML parser (m24–m26, m29, m30) | The HTML parser caps nesting depth: 1000 braces give DOM depth 1005 through `katex.render`, 513 (WebKit 512) after parsing `renderToString`. |

The README set-up renders block math in inline style: the extension passes `katexOptions` to `katex.render` unchanged and never sets `displayMode`. Only the 3 display items that are error spans match.

### 4. Macro corpus budget

Node, one worker per formula (`results/node.json`); browsers, the same formula through both paths (`results/browsers-compare.json`). "Plain / Tiptap" is the render call (plain) and `setContent` (Tiptap) in ms. No item hit the 10 s timeout in Node or the 60 s timeout in the browsers.

| ID | Advisory | Formula | Node cold (ms) | Result | Chromium plain / Tiptap (ms) | Firefox plain / Tiptap | WebKit plain / Tiptap |
|---|---|---|---|---|---|---|---|
| m01 | 28243 | `\edef0` doubling ×4 (advisory test) | 2.1 | renders | 0.1 / 0.2 | 0 / 0 | 1 / 0 |
| m02 | 28243 | `\edef0` doubling ×30 (2^30 tokens) | 1.5 | error: Too many expansions | 0.2 / 0.5 | 0 / 1 | 0 / 0 |
| m03 | 28243 | named `\edef` doubling ×40 | 1.6 | error: Too many expansions | 0 / 0.2 | 0 / 1 | 0 / 0 |
| m04 | 28243 | `\xdef0` doubling ×30 | 1.5 | error: Too many expansions | 0.1 / 0.3 | 0 / 0 | 0 / 0 |
| m05 | – | `\gdef\foo{\foo}\foo` | 1.3 | error: Too many expansions | 0.1 / 0.2 | 0 / 0 | 0 / 1 |
| m06 | – | `\def\x{\x\x}\x` | 1.4 | error: Too many expansions | 0.2 / 0.1 | 0 / 1 | 0 / 0 |
| m07 | – | mutual recursion | 1.4 | error: Too many expansions | 0.1 / 0.2 | 0 / 0 | 0 / 0 |
| m08 | – | `\def` chain 2^20 | 3.0 | error: Too many expansions | 0.7 / 0.9 | 0 / 2 | 1 / 1 |
| m09 | – | `\newcommand` chain 2^20 | 3.0 | error: Too many expansions | 0.5 / 0.6 | 1 / 2 | 0 / 1 |
| m10 | – | `\def` chain 2^5 (63 expansions) | 2.9 | renders | 0.2 / 0.5 | 0 / 0 | 0 / 0 |
| m11 | 28244 | active `+` in 4 superscripts (advisory test, 256) | 4.1 | renders | 0.4 / 1.3 | 0 / 1 | 0 / 1 |
| m12 | 28244 | active `+` in 200 superscript groups | 3.1 | error: Too many expansions | 0.5 / 1.7 | 1 / 1 | 0 / 0 |
| m13 | 28244 | active `+` in 200 subscript groups | 3.2 | error: Too many expansions | 0.3 / 0.6 | 0 / 1 | 0 / 1 |
| m14 | 28244 | 2^20 chain behind one superscript | 2.9 | error: Too many expansions | 0.3 / 0.6 | 1 / 0 | 1 / 1 |
| m15 | 28244 | run of 2000 superscript characters | 4.3 | error: Too many expansions | 0.8 / 1.2 | 1 / 1 | 1 / 1 |
| m16 | 28245 | `\includegraphics` with `"` in filename | 2.3 | renders as red text, no `<img>` | 0.3 / 0.6 | 0 / 1 | 1 / 1 |
| m17 | 23207 | `\htmlData{onclick=…}` | 1.3 | error: strict `htmlExtension` | 0.1 / 0.2 | 0 / 0 | 0 / 0 |
| m18 | 28246 | `\href{JavaScript:…}` | 2.0 | renders as text, no `<a>` | 0.1 / 0.3 | 0 / 1 | 0 / 0 |
| m19 | 28246 | `\url{File:///etc/passwd}` | 1.8 | renders as text, no `<a>` | 0.1 / 0.2 | 0 / 0 | 0 / 0 |
| m20 | – | `\htmlClass{ann-seg math}` (04 T4.5) | 1.2 | error: strict `htmlExtension` | 0 / 0.1 | 0 / 1 | 0 / 0 |
| m21 | – | `\htmlId`, `\htmlStyle{position:fixed}` | 1.1 | error: strict `htmlExtension` | 0 / 0.1 | 0 / 0 | 0 / 0 |
| m22 | – | `\rule{100000em}{100000em}` | 1.5 | renders, capped at 10 em | 0 / 0.2 | 0 / 0 | 0 / 0 |
| m23 | – | `\kern`, `\hspace`, `\mskip` 100000 | 2.0 | renders, capped at 10 em | 0.1 / 0.4 | 0 / 0 | 0 / 0 |
| m24 | – | 1000 nested braces | 7.4 | renders | 5.5 / 11.7 | 19 / 19 | 11 / 12 |
| m25 | – | 200 nested `\frac` | 14.4 | renders | **renderer crashed** | 93 / 96 | 78 / 77 |
| m26 | – | 100 nested `\sqrt` | 6.5 | renders | 6.1 / 31.0 | 18 / 18 | 14 / 15 |
| m27 | – | 50×50 matrix (588 kB HTML) | 21.9 | renders | 14.2 / 53.0 | 30 / 33 | 26 / 26 |
| m29 | – | 124 nested `\frac` (DOM depth 874) | 11.0 | renders | **renderer crashed** | 38 / 38 | 31 / 30 |
| m30 | – | 1001 nested `\left( … \right)` | 16.7 | renders in a worker; `RangeError` on the main thread | 33.9 / 153.2 | 110 / 108 | 95 / 95 |
| m28 | – | 20000-term sum (40 kB TeX, 6.4 MB HTML) | 734 | renders | 2930 / 2513 | 725 / 1039 | 2772 / 2834 |

Firefox and WebKit report whole milliseconds. Node `renderToString` for the 11 spec formulas: at most 3.0 ms cold; for the 30 common formulas, at most 4.3 ms.

Findings beyond the advisories:

1. **Nesting depth crashes Chromium.** Rendered into an attached element and laid out, 124 nested `\frac`, `\sqrt` or `^{…}` crash the Chromium 160 renderer (123 in display mode); 123 render. The formula is 1241 bytes and makes DOM depth 874. Firefox and WebKit lay out 200 levels. `maxExpand` doesn't help: there are no macros.
2. **Very deep `\left` or braces throw a `RangeError`** (stack overflow), which `throwOnError: false` doesn't catch. Whether it throws depends on the stack left at the call: 1001 `\left(` threw on Node's main thread and in a Chromium bisect script (which also saw 1746 braces in display mode throw), but rendered in a Node worker thread and in the compare run in all three engines. The spec §3.5 bootstrap has no `try`, so one such formula would stop every later formula on the page from rendering.
3. **Layout cost of deep `\left`.** m30 renders in about 0.1 s but lays out in 14.9 s in Firefox and 4.3 s in WebKit (Chromium 0.19 s).
4. **Long formulas are linear but slow.** `x+x+…` of 8 k, 12 k, 16 k and 20 k terms took 134, 235, 624 and 663 ms in Node; parsing alone stays under 16 ms. The output is 320 bytes of HTML per term.
5. **Over-budget formulas widen the page.** An error span holds the whole TeX source as one line: m15's span is 13 578 px wide in Chromium (`scrollWidth` 13 586 at a 1280 px viewport).
6. Firefox logs MathML deprecation warnings for KaTeX's output (`mathvariant='double-struck'`, `'script'`, `'sans-serif'`, and accent inference on `mover`/`munder`); Chromium and WebKit log nothing.

### 5. Layout shift

Pages: `katex/public/cls/<variant>.html`, all under the M7 site CSP, generated by `prepare.mjs`. The same article in each: an `h1`, four paragraphs (two with inline math: `e^{i\pi}+1=0`, `\sqrt[3]{x^3+y^3}`, `\binom{n}{k} = …`) and four display formulas (s07, c03, c13, c05). The delayed resource arrives after 1000 ms.

| Variant | Math in the HTML | KaTeX CSS | KaTeX JS | Delayed |
|---|---|---|---|---|
| A | TeX source (spec §3.5 as written) | `<link>` in head | `defer` in head | JS |
| B | TeX source | `<link>` at end of body | `defer` in head | JS, CSS |
| C | TeX source; display formulas in a box with `min-height` = KaTeX strut × 1.21 em + 2 em, `overflow:hidden` | head | `defer` | JS |
| D | `renderToString` output (pre-rendered); bootstrap skips it | head | `defer` | JS |
| E | pre-rendered | end of body | none | CSS |
| F | pre-rendered | head | none | fonts (woff2) |
| G | TeX source | head (render-blocking) | `defer` | JS, CSS |
| H | TeX source | head | blocking `<script>` in head; bootstrap at end of body | JS |

Layout Instability API support (`PerformanceObserver.supportedEntryTypes` includes `layout-shift`): Chromium yes, Firefox 162 no, WebKit 27.2 no. So native CLS exists only for Chromium; "approx" is the frame-sampling probe in every engine. Medians of 3 runs; the largest spread between runs of one cell is 0.025. Last column: first contentful paint in ms (Chromium / Firefox / WebKit).

`1280x800@1`:

| Variant | Chromium native | Chromium approx | Firefox approx | WebKit approx | FCP ms |
|---|---|---|---|---|---|
| A raw, JS late | 0.085 | 0.088 | 0.086 | 0.085 | 20 / 22 / 16 |
| B raw, JS and CSS late | 0.085 | 0.088 | 0.086 | 0.085 | 16 / 20 / 9 |
| C raw, display space reserved | **0.112** | 0.115 | 0.112 | 0.111 | 24 / 24 / 15 |
| D pre-rendered, CSS in head | 0.002 | 0.000 | 0.000 | 0.000 | 36 / 39 / 28 |
| E pre-rendered, CSS late | **0.168** | 0.167 | 0.232 | 0.200 | 32 / 27 / 18 |
| F pre-rendered, fonts late | 0.002 | 0.000 | 0.000 | 0.000 | 36 / 30 / 27 |
| G raw, CSS in head delayed | 0.085 | 0.088 | 0.086 | 0.000 | 1036 / 1031 / 1071 |
| H raw, blocking JS | 0.085 | 0.088 | 0.000 | 0.000 | 1048 / 1087 / 1067 |

`390x844@3`:

| Variant | Chromium native | Chromium approx | Firefox approx | WebKit approx | FCP ms |
|---|---|---|---|---|---|
| A raw, JS late | **0.188** | 0.230 | 0.240 | 0.234 | 20 / 24 / 15 |
| B raw, JS and CSS late | **0.188** | 0.230 | 0.240 | 0.234 | 16 / 17 / 9 |
| C raw, display space reserved | **0.199** | 0.242 | 0.242 | 0.246 | 36 / 30 / 15 |
| D pre-rendered, CSS in head | 0.007 | 0.000 | 0.000 | 0.000 | 36 / 39 / 27 |
| E pre-rendered, CSS late | **0.237** | 0.232 | 0.269 | 0.261 | 28 / 26 / 18 |
| F pre-rendered, fonts late | 0.007 | 0.000 | 0.000 | 0.000 | 32 / 36 / 26 |
| G raw, CSS in head delayed | **0.188** | 0.230 | 0.240 | 0.000 | 1036 / 1036 / 1070 |
| H raw, blocking JS | **0.188** | 0.230 | 0.000 | 0.000 | 1040 / 1088 / 1067 |

Bold: above DEC-12 check 1's 0.1 ("good" CLS). `rawTeXLeft` was 0 in every run of the final pages; `katexDone` was 1026–1068 ms wherever JS ran.

What the numbers show:

1. **Late KaTeX JS with the TeX source in the page (A, B) fails check 1 on the narrow viewport in all three engines** (0.19–0.24) and passes narrowly on the wide one (0.085–0.088).
2. **Reserving display-formula space doesn't help (C).** The reserved boxes matched the rendered heights within 9 px (measured in Chromium at 1280: 80/80, 82/82, 99/108, 85/85 px), yet CLS rose. Inline formulas still change size: each paragraph with inline math grew from 36 to 47 px, and the largest single move (194 px) is the same in A and C. KaTeX's HTML carries no widths, so inline space can't be reserved from the TeX. With taller boxes from the start, more of the moving content is in the viewport.
3. **Pre-rendered HTML with KaTeX's CSS in head removes the shift (D, F)**: native 0.002–0.007 in Chromium, approx at most 0.0003 everywhere, also when the fonts arrive 1 s late (KaTeX's CSS uses `font-display: block` and gives every box an explicit height).
4. **The CSS must block rendering.** Pre-rendered HTML with the CSS late (E) shifts 0.17–0.27.
5. **"Render early" works in Firefox and WebKit, not in Chromium.** With KaTeX as a blocking script in head and the bootstrap at the end of body (H), Firefox and WebKit render the math before the first paint (CLS 0.000, first paint delayed to about 1070–1090 ms). Chromium 160 paints the raw TeX first (FCP 1040–1048 ms, before the bootstrap at 1045–1051 ms) and shifts as much as A. G behaves the same way in WebKit only.
6. **The approximation is close to native CLS in Chromium** at `1280x800@1` (within 0.004) and reads 0.03–0.04 higher at `390x844@3`. It doesn't see the 0.002–0.007 that Chromium reports for D and F.
7. **The spec §3.5 bootstrap breaks pre-rendered math.** In a first run, D used the bootstrap as the spec writes it (no skip). It re-rendered each pre-rendered element's `textContent` (KaTeX's MathML text plus glyph text) as TeX: Chromium, both viewports, 6 of 7 formulas became error spans, CLS 0.156 (`1280x800@1`) and 0.138 (`390x844@3`). The final bootstrap skips `.math[data-prerendered]`.

## Verdict

**Confirmed with changes.** KaTeX 0.18.10 is the pin: the newest release that is neither deprecated nor outside `@tiptap/extension-mathematics`' peer range, and it carries the fixes for all six KaTeX advisories; 0.18.11 and 0.19.x add no security fix. With one option object (`trust: false`, `maxExpand: 1000`, `maxSize: 10`, `strict: "error"`, `throwOnError: false`, `output: "htmlAndMathml"`, `displayMode` per formula), Tiptap's node views and a plain `katex.render` call produce byte-identical HTML in Chromium 160, Firefox 162 and WebKit 27.2 for every formula that renders (110/110, 112/112, 112/112), and `renderToString` is byte-identical in Node and in all three engines. This holds only if `BlockMath` and `InlineMath` are configured separately; the README's shared set-up renders block math in inline style. Every advisory formula ends in an error or renders safely in 4.4 ms or less in Node (cold) and 2 ms or less per render path in the browsers, with no hang. Two things don't hold as designed. First, nesting depth, not macro expansion, is what breaks engines: 124 nested fractions (1.2 kB of TeX) crash the Chromium renderer, deep `\left` can throw past `throwOnError`, and a 40 kB formula takes 0.7–2.9 s. Second, the page design of spec §3.5 (TeX source in the HTML, KaTeX rendering it in the reader's browser) gives CLS 0.19–0.24 on `390x844@3` in all three engines when KaTeX's JS arrives late, above DEC-12 check 1's 0.1. Reserving display-formula space doesn't fix it, and render-blocking KaTeX fixes it only in Firefox and WebKit. Only pre-rendered KaTeX HTML with KaTeX's CSS in head stayed at or below 0.007 everywhere, and pre-rendering contradicts DEC-7 as written. That is a CONFLICT for the user to decide.

## Design impact

| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|
| ARCHITECTURE_NOTES DEC-7; spec §3.5; DEC-12 check 1 | DEC-7: "The published page carries the LaTeX source (`render-core` passes math through intact) plus KaTeX's script, CSS and fonts", and spec §3.5: "render-core passes TeX through, HTML-escaped and without delimiters, inside `.math` elements". Measured with KaTeX's JS 1 s late, this design gives CLS 0.188 (Chromium native) and 0.23–0.24 (approx, all engines) at `390x844@3`, above check 1's 0.1. DEC-7's own remedies were tried: reserving space (C, 0.199) and rendering early (H: 0.000 in Firefox and WebKit, 0.188 in Chromium). Options: **(a)** pre-render KaTeX HTML at build time and ship it with KaTeX's CSS in head (D: ≤ 0.007 in all engines). The TeX stays in the MathML `annotation`, but render-core is Rust and KaTeX is JavaScript, so this needs a JS engine at build time or the editor's browser to render and hand the HTML over, and pre-rendered pages need no KaTeX script. **(b)** keep DEC-7 and make the KaTeX script render-blocking in head, accepting the Chromium failure and a first paint delayed by the script's load time; `<script blocking="render">` might close the Chromium gap but was not tested. **(c)** keep DEC-7 as is and waive or scope check 1 for pages with math (P5). **Resolved 2026-12-12 (user): (a), pre-render at build time.** How the HTML is produced (a JS engine in the build, or the editor's browser handing it over) is still to settle when DEC-7 and spec §3.5 are amended. | **CONFLICT (resolved)** | 18, 19, check phases (DEC-12) |
| spec §4.3 (`blockMath`, `inlineMath`); ARCHITECTURE_NOTES DEC-7 ("The editor uses Tiptap's KaTeX extension") | Configure `BlockMath.configure({ katexOptions: { ...OPTS, displayMode: true } })` and `InlineMath.configure({ katexOptions: { ...OPTS, displayMode: false } })`, not `Mathematics.configure({ katexOptions })`: the extension never sets `displayMode`, so the README set-up renders block math in inline style (38 of 41 display items differ). | PROPOSAL | 19 |
| 04 M16; `.claude/rules/page-runtime.md` "KaTeX" | Record the pin and options: KaTeX **0.18.10**, `trust: false`, `maxExpand: 1000`, `maxSize: 10`, `strict: "error"`, `throwOnError: false`, `output: "htmlAndMathml"`, `displayMode` per formula, **no `macros` key** (a shared `macros` object leaks `\gdef` between formulas). Vendored `katex.min.js` sha256 `608ba651…eee3`, `katex.min.css` sha256 `f76ac539…a5a6`. Upgrades: 0.19.0 turns missing glyph metrics into errors under `strict: "error"`, and is outside Tiptap 3.35.2's peer range. | PROPOSAL | 18, 19 |
| spec §1.8, §2 (E-MATH family); 04 T8.4, M16 | Add a formula budget that render-core checks, because `maxExpand` doesn't cover depth or size: for example nesting depth (Chromium 160 crashes at 124 nested `\frac`, `\sqrt` or `^{}`; 123 render) and length (a 40 kB formula takes 0.7–2.9 s). The limits and the error code (for example `E-MATH-BUDGET`) are the user's call; they are visible to the author. | PROPOSAL | 06–08, 18, 19 |
| spec §3.5 bootstrap | Wrap each `katex.render` call in `try`/`catch`: `throwOnError: false` doesn't catch the `RangeError` that deep `\left(` nesting can raise, and without `try` one formula stops every later formula from rendering. If option (a) above is chosen, the bootstrap must skip pre-rendered elements: run on them, it turned 6 of 7 formulas into error spans. | PROPOSAL | 18 |
| DEC-12 check 16; spec §3.5 | `throwOnError: false` leaves the TeX source visible in `span.katex-error` for any over-budget or invalid formula, and the span is one unbroken line (13 578 px wide for m15), which also trips check 13. Check 16 should count `.katex-error` as "raw LaTeX left". | PROPOSAL | check phases, 18 |
| 04 M7 CSP | KaTeX's output needs `style-src-attr 'unsafe-inline'`, which 04 M7 already allows. The plain comparison page and the CLS pages ran under the M7 CSP (with `font-src 'self'` written out). The plain page logged no console message in any engine, and every CLS page rendered all its math (`rawTeXLeft` 0). CSP violation events were not recorded separately. | none (consistent with M7) | – |

## Fallback (if refuted)

Not refuted. DEC-7 superseded a MathML recommendation (MathML in render-core, no reader-side JavaScript); that remains the fallback if client-side KaTeX can't meet DEC-12 check 1. It was not tried. KaTeX's own MathML output (the `.katex-mathml` part) is measured above only as part of the byte comparison.

## Follow-ups

1. **User:** the DEC-7 / check 1 CONFLICT is resolved: (a), pre-render KaTeX at build time (2026-12-12). Still to settle with the DEC-7 amendment: whether the HTML comes from a JS engine in the build or from the editor's browser.
2. **User:** approve or adjust `maxSize: 10` and `strict: "error"`, and the formula budget (depth, length, error code) for render-core.
3. **Phase 18:** test `<script blocking="render">` for the KaTeX bootstrap in Chromium (option b), and re-run `pnpm run s11:cls` with the chosen design; add the macro corpus (`katex/corpus/macro.mjs`) to the page-runtime tests (M16 exit criterion).
4. **Phase 19:** configure `BlockMath` and `InlineMath` separately; keep no `macros` key in `katexOptions`. S03 owns the shadow-DOM side; this spike ran Tiptap in light DOM only.
5. **Not measured:** KaTeX's `errorColor` (default `#cc0000`) is a raw colour written into inline styles; whether to set it to a `var(--site-*)` token is a design question for phase 18 (G6). CSP violation events, and layout shift caused by scrolling or resizing (check 1 covers both), were not measured.
6. **Upgrade path:** a move to 0.19.x needs a Tiptap release whose peer range includes it, a re-run of `pnpm run s11:all`, and a review of the `symbolNotInFont` strict change.

## Sources

- `planning/design/00-overview.md` "Early spikes" #11; `planning/ARCHITECTURE_NOTES.md` DEC-7, DEC-12, DEC-16; `planning/design/annotation-syntax.md` §1.8, §3.5, §3.8, §3.9, §3.10; `planning/design/04-stride-threat-model.md` T8.4, M7, M16; `.claude/rules/page-runtime.md`.
- `planning/design/annotation_ref/annref.py render` over `cases/*.case` and `examples/*.md`.
- `node_modules/katex` 0.18.10: `package.json`, `dist/`, `src/mathMLTree.ts`, `src/MacroExpander.ts`; `node_modules/@tiptap/extension-mathematics` 3.35.2: `package.json`, `dist/index.js`, `src/extensions/BlockMath.ts`, `InlineMath.ts`.
- `gh api repos/KaTeX/KaTeX/security-advisories` and the six advisories listed in Results §1.
- `gh api repos/KaTeX/KaTeX/releases` (v0.17.0–v0.19.1) and `gh api repos/KaTeX/KaTeX/compare/v0.18.10...v0.19.1`.
- KaTeX `test/katex-spec.ts` at v0.18.10 ("The maxExpand setting": the `\edef` and Unicode sub/superscript tests that m01 and m11 reproduce).
- `npm view katex@0.18.11 deprecated`.

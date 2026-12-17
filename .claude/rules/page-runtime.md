---
paths:
  - "ui/page-runtime/**"
  - "modules/**/lib/**"
  - "modules/**/checks/**"
  - "modules/**/ts/**"
  - "crates/render-core/src/assemble/**"
  - "crates/render-core/templates/**"
---

# Published-site runtime rules

Sources: 04 M7, M16, T8.1–T8.7; DEC-7, DEC-17, DEC-25; 01 §1.1 (page runtime), §3.2, §3.3; spec §3.6, §3.9, §3.10, §7.3; DEC-12. Readers of the published site are third parties (asset A7). Treat every byte the runtime reads as possibly hostile, even when it comes from our own build.

## DOM writes are text-only (M7, T8.1)

- Write with `textContent`, `setAttribute` (of known-safe, non-URL attributes) and cloned or adopted nodes. Never use `innerHTML`, `outerHTML`, `insertAdjacentHTML`, `document.write`, `eval`, `new Function`, or string `setTimeout`/`setInterval`.
- `cite-popup.js` clones the endnote or bibliography nodes (spec §7.3).
- `list-search.js` renders titles from `index.json` as text.
- `tx-refresh.js` resolves `data-tx-src` against `location` and **refuses any other origin** (01 §3.3). It parses `fragments.json` HTML into an inert document (`DOMParser`), adopts the nodes, and swaps them only when the hash differs (TR5).
- Every one of these scripts gets tests with a hostile `index.json` and a hostile `fragments.json`.

## CSP and subresources (M7, T8.2, T8.6)

- Every page carries the meta CSP from 04 M7:

  ```text
  default-src 'self'; script-src 'self'; style-src-elem 'self' 'sha256-…'; style-src-attr 'unsafe-inline';
  img-src 'self' data:; object-src 'none'; base-uri 'none'; form-action 'none'
  ```

  `style-src-attr 'unsafe-inline'` is there for KaTeX. Trusted Types is a PROPOSAL: add it only after checking the meta form in all three engines, and with the user's agreement.
- No inline scripts and no inline event handlers. Scripts come only from hashed files under `site/shared/`.
- **No third-party CDNs and no off-origin subresources.** Fonts, KaTeX, libraries and images are all served from the site itself. CI's `verify.mjs` lint and check 12 (`broken-resources`) enforce this.
- Every internal URL is page-relative (05 B9). Only the canonical and Open Graph URLs use the configured origin.
- No cookies, no `localStorage` tracking, no telemetry, no analytics.

## KaTeX (DEC-7, DEC-17, M16, T8.4)

- One pinned KaTeX version, **0.18.10**, vendored with checksums. It is **the same version** in the editor (Tiptap's Mathematics extension) and in the site build (spike S11, DEC-17).
- Options, one frozen object: `trust: false`, `maxExpand: 1000`, `maxSize: 10`, `strict: "error"`, `throwOnError: false`, `output: "htmlAndMathml"`, plus `displayMode` per formula. Never pass a shared `macros` object: KaTeX writes `\gdef` definitions into it, so they leak between formulas. In the editor, configure `BlockMath` and `InlineMath` separately; the Mathematics extension never sets `displayMode`.
- Math is **pre-rendered at build time** (spec §3.5, DEC-17). Published pages carry KaTeX's CSS in head and its fonts, and no KaTeX script. `style-src-attr 'unsafe-inline'` stays for KaTeX's inline styles.
- Any script that still renders math (the preview frame) wraps each render in `try`/`catch`, because deep `\left` can throw past `throwOnError`, and skips elements that are already rendered.
- Upgrades go through a reviewed diff, the macro advisory corpus and the S11 nesting corpus (`spikes/02-editor/katex/`).
- Check 16 counts `.katex-error` elements as raw LaTeX left (02 §4.3).

## Behaviour contracts

- If a script fails to load, the content is still readable. Only enhancement is lost (spec §3.9).
- Pages from a module without `requires-js` must be fully usable with JavaScript off (M7, D7). Contributions that need JavaScript are dropped from such pages (A5). On pages whose module requires JavaScript, their slot `link` items carry `data-requires-js`, so the noscript style hides them (DEC-25).
- Hover never triggers annotation focus (AN10). Focus clears on a click or tap elsewhere, or on Escape (AN18).
- Respect `prefers-reduced-motion`. Avoid layout shift and long tasks (DEC-12 checks 1, 11, 15).
- Don't act on reserved vocabulary (`data-tx-*`, `data-ann*`, `data-requires-js`, `data-field`, classes `tx`, `ann-*`, `math`) outside the elements render-core emits (04 T4.5).

## Check probes (`modules/**/checks/`, 02 §4.4)

- A probe is a pure in-page function `(ctx) => Finding[]`. It has no Node access and no network access, and it never patches or reads the baseline probes' state (04 T7.8).
- Probes run both in CI (`addInitScript`) and in the local pre-flight frame (01 §7.6), so they must not depend on Playwright APIs.

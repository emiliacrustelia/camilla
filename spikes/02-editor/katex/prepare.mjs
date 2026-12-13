// S11 prepare: (1) vendor KaTeX's built files from node_modules into public/vendor/katex/ with a
// SHA256SUMS file (M16: "vendored with checksums"); (2) copy the corpora and options to
// public/corpus/; (3) generate the layout-shift pages public/cls/*.html and their bootstrap.
// Everything it writes is gitignored and rebuilt on every run.
import { createHash } from "node:crypto";
import { cpSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import katex from "katex";
import { KATEX_OPTIONS, KATEX_VERSION, optionsFor } from "./options.mjs";
import { common } from "./corpus/common.mjs";
import { macro } from "./corpus/macro.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const katexDir = dirname(require.resolve("katex/package.json"));
if (katex.version !== KATEX_VERSION) throw new Error(`katex ${katex.version} != ${KATEX_VERSION}`);

// 1. Vendor.
const vendor = join(here, "public/vendor/katex");
rmSync(join(here, "public/vendor"), { recursive: true, force: true });
mkdirSync(join(vendor, "fonts"), { recursive: true });
for (const f of ["katex.min.js", "katex.min.css"]) cpSync(join(katexDir, "dist", f), join(vendor, f));
for (const f of readdirSync(join(katexDir, "dist/fonts"))) if (f.endsWith(".woff2")) cpSync(join(katexDir, "dist/fonts", f), join(vendor, "fonts", f));
// katex.min.css lists woff2 first, then woff and ttf; all three engines take woff2, so only those are vendored.
const sums = [];
const walk = (d, rel = "") => { for (const e of readdirSync(d, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) e.isDirectory() ? walk(join(d, e.name), rel + e.name + "/") : sums.push(`${createHash("sha256").update(readFileSync(join(d, e.name))).digest("hex")}  ${rel}${e.name}`); };
walk(vendor);
writeFileSync(join(vendor, "SHA256SUMS"), sums.join("\n") + "\n");

// 2. Corpora and options.
const spec = JSON.parse(readFileSync(join(here, "corpus/spec.json"), "utf8")).items;
const corpus = join(here, "public/corpus");
rmSync(corpus, { recursive: true, force: true });
mkdirSync(corpus, { recursive: true });
writeFileSync(join(corpus, "corpus.json"), JSON.stringify({ spec, common, macro: macro.map(({ id, tex, cve, name }) => ({ id, mode: "inline", tex, cve, name })) }));
writeFileSync(join(corpus, "options.json"), JSON.stringify(KATEX_OPTIONS));

// 3. Layout-shift pages. Same article in every variant; only the math delivery differs.
const formulas = {
  i1: { mode: "inline", tex: spec.find((x) => x.id === "s05").tex },            // e^{i\pi}+1=0 (ex1)
  i2: { mode: "inline", tex: common.find((x) => x.id === "c09").tex },          // \sqrt[3]{x^3+y^3}
  i3: { mode: "inline", tex: common.find((x) => x.id === "c15").tex },          // \binom
  d1: { mode: "display", tex: spec.find((x) => x.id === "s07").tex },           // \int_0^1 x\,dx (v08)
  d2: { mode: "display", tex: common.find((x) => x.id === "c03").tex },         // pmatrix inverse
  d3: { mode: "display", tex: common.find((x) => x.id === "c13").tex },         // overbrace/underbrace
  d4: { mode: "display", tex: common.find((x) => x.id === "c05").tex },         // aligned, 2 rows
};
const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
const lorem = "Readers skim. A margin note lets them choose how deep to go, and the formula stays whole. This sentence is here to fill the line so that the paragraph wraps at both viewport widths.";

// Reserved height for a display formula, from KaTeX's own strut (height + depth, in em of .katex),
// times .katex's font-size (1.21em in katex.min.css), plus the 1em top and bottom margins of
// .katex-display (kept inside the box by overflow:hidden). Inline math reserves nothing: KaTeX's
// HTML carries no widths, so an inline formula's width can't be known before it renders.
const strutEm = (html) => {
  let max = 0;
  for (const m of html.matchAll(/class="katex-strut" style="height:([\d.]+)em;(?:vertical-align:(-?[\d.]+)em;)?"/g)) max = Math.max(max, parseFloat(m[1]));
  return max;
};

const mathEl = (key, how) => {
  const { mode, tex } = formulas[key];
  const tag = mode === "display" ? "div" : "span";
  const cls = `math math-${mode}`;
  if (how === "raw") return `<${tag} class="${cls}">${esc(tex)}</${tag}>`;                       // spec §3.5 as written
  if (how === "reserved") {
    if (mode === "inline") return `<${tag} class="${cls}">${esc(tex)}</${tag}>`;
    const h = strutEm(katex.renderToString(tex, optionsFor(mode)));
    // Measurement-only box: the TeX source in a box of the rendered height; KaTeX replaces it.
    return `<${tag} class="${cls}" style="min-height:${(h * 1.21 + 2).toFixed(4)}em;overflow:hidden">${esc(tex)}</${tag}>`;
  }
  if (how === "prerendered") return `<${tag} class="${cls}" data-prerendered>${katex.renderToString(tex, optionsFor(mode))}</${tag}>`;
  throw new Error(how);
};

const article = (how) => `
<h1>Layout shift test (${how})</h1>
<p>${lorem} Euler: ${mathEl("i1", how)} is neat.</p>
${mathEl("d1", how)}
<p>${lorem} A cube root ${mathEl("i2", how)} and a binomial ${mathEl("i3", how)} sit inline.</p>
${mathEl("d2", how)}
<p>${lorem}</p>
${mathEl("d3", how)}
<p id="sentinel">${lorem}</p>
${mathEl("d4", how)}
<p>${lorem}</p>`;

// Site CSP from 04 M7 (style-src-elem without the sha256 hash: these pages carry no inline <style>).
const csp = `default-src 'self'; script-src 'self'; style-src-elem 'self'; style-src-attr 'unsafe-inline'; img-src 'self' data:; font-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'`;

// cssAt: "head" (render-blocking link in head) | "end" (link at the end of body) | "none"
// js: true -> katex.min.js + bootstrap.js, both `defer`.
const variants = {
  "A-raw-cssHead-jsLate":         { how: "raw", cssAt: "head", js: true, delay: ["js"] },
  "B-raw-cssLate-jsLate":         { how: "raw", cssAt: "end", js: true, delay: ["js", "css"] },
  "C-reserved-cssHead-jsLate":    { how: "reserved", cssAt: "head", js: true, delay: ["js"] },
  "D-prerendered-cssHead-jsLate": { how: "prerendered", cssAt: "head", js: true, delay: ["js"] },
  "E-prerendered-cssLate-noJs":   { how: "prerendered", cssAt: "end", js: false, delay: ["css"] },
  "F-prerendered-cssHead-fontsLate": { how: "prerendered", cssAt: "head", js: false, delay: ["fonts"] },
  "G-raw-cssHeadLate-jsLate":     { how: "raw", cssAt: "head", js: true, delay: ["js", "css"] },
  "H-raw-cssHead-jsBlockingLate": { how: "raw", cssAt: "head", js: "blocking", delay: ["js"] },
};
const cls = join(here, "public/cls");
rmSync(cls, { recursive: true, force: true });
mkdirSync(cls, { recursive: true });
for (const [name, v] of Object.entries(variants)) {
  const css = `<link rel="stylesheet" href="../vendor/katex/katex.min.css">`;
  // js: true -> both scripts `defer` in head; "blocking" -> katex.min.js as a classic blocking
  // script in head and bootstrap.js at the end of body ("render math early", DEC-7).
  const js = v.js === true ? `<script defer src="../vendor/katex/katex.min.js"></script>\n<script defer src="bootstrap.js"></script>`
    : v.js === "blocking" ? `<script src="../vendor/katex/katex.min.js"></script>` : "";
  writeFileSync(join(cls, `${name}.html`), `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="${csp}">
<title>S11 ${name}</title>
${v.cssAt === "head" ? css : ""}
${js}
</head>
<body>
<article>${article(v.how)}</article>
${v.cssAt === "end" ? css : ""}
${v.js === "blocking" ? `<script src="bootstrap.js"></script>` : ""}
</body>
</html>
`);
}
writeFileSync(join(cls, "variants.json"), JSON.stringify(variants, null, 1));
// Spec §3.5 bootstrap with the M16 options (classic script, no inline code under the CSP).
writeFileSync(join(cls, "bootstrap.js"), `"use strict";
(function () {
  var base = ${JSON.stringify(KATEX_OPTIONS)};
  // Pre-rendered formulas are skipped: their textContent is KaTeX output, not TeX.
  var els = document.querySelectorAll(".math:not([data-prerendered])");
  for (var i = 0; i < els.length; i++) {
    var el = els[i];
    var opts = Object.assign({}, base, { displayMode: el.classList.contains("math-display") });
    katex.render(el.textContent, el, opts);
  }
  window.__katexDone = performance.now();
})();
`);
console.log(`vendored katex ${katex.version} -> ${vendor}`);
console.log(sums.filter((s) => !s.includes("fonts/")).join("\n"));
console.log(`fonts: ${sums.filter((s) => s.includes("fonts/")).length} woff2 files`);
console.log(`pages: ${Object.keys(variants).map((v) => `cls/${v}.html`).join(", ")}`);

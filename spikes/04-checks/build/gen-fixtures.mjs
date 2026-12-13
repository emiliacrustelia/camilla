// Generates the fixture site (fixtures/site/**) and its ground truth (fixtures/manifest.json).
// One known-good and at least one known-bad page per DEC-12 criterion 1-12 (02 §4.3 ids), plus the
// S10 calibration pages and two environment pages for the hidden-frame experiment. Plain HTML and CSS,
// no design (phase 04 task 1); placeholder text only. Page-relative URLs, served under /site-fixture/.
// Deterministic: re-running rewrites the same files.
import { writeFileSync, mkdirSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const SITE = join(here, "../fixtures/site");
const PHONES = [360, 390, 430, 414];
const ALL = [1920, 768, 1280, 360, 390, 430, 414];
const SITE_CSP = "default-src 'self'; script-src 'self'; style-src-elem 'self'; style-src-attr 'unsafe-inline'; img-src 'self' data:; object-src 'none'; base-uri 'none'; form-action 'none'";

const SENT = [
  "This is placeholder text for a fixture page, written to fill a column the way an article would.",
  "Each sentence is plain English so that line breaks fall in realistic places at every width.",
  "Nothing here refers to a real person, place or project; it only gives the layout something to wrap.",
  "The quick brown fox jumps over the lazy dog, which is the usual way to show every letter.",
  "Short paragraphs alternate with longer ones so the page has a believable rhythm when scrolled.",
  "Responsive checks look at boxes and text, so the words themselves do not matter at all.",
];
const P = (n, k = 0) => Array.from({ length: n }, (_, i) => SENT[(i + k) % SENT.length]).join(" ");
const paras = (count, n = 3) => Array.from({ length: count }, (_, i) => `<p>${P(n, i)}</p>`).join("\n");

function page({ title, depth, css = "", body, head = "", script = "", csp = false, viewport = true }) {
  const root = "../".repeat(depth);
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
${viewport ? '<meta name="viewport" content="width=device-width, initial-scale=1">\n' : ""}${csp ? `<meta http-equiv="Content-Security-Policy" content="${SITE_CSP}">\n` : ""}<title>${title}</title>
<link rel="stylesheet" href="${root}base.css">
${css && !csp ? `<style>\n${css.trim()}\n</style>\n` : ""}${head}</head>
<body>
<header class="site"><span class="brand">Fixture site</span><nav><a href="${root}">Home</a><a href="${root}checks/">Checks</a></nav></header>
${body.trim()}
<footer class="site"><p>Placeholder footer. Fixture pages for spike S08.</p></footer>
${script ? `<script>\n${script.trim()}\n</script>\n` : ""}</body>
</html>
`;
}

const files = {};
const manifest = { site: "/site-fixture/", pages: [], calibration: [], env: [] };
const add = (path, html) => { files[path + "index.html"] = html; };
const check = (criterion, variant, expect, opts, html) => {
  const path = `checks/${criterion}/${variant}/`;
  add(path, html);
  manifest.pages.push({ page: path, criterion, expect, ...opts });
};

files["base.css"] = `*, *::before, *::after { box-sizing: border-box; }
html { font-family: system-ui, -apple-system, "Segoe UI", Roboto, sans-serif; line-height: 1.5; -webkit-text-size-adjust: 100%; text-size-adjust: 100%; }
body { margin: 0; font-size: 16px; color: #222; background: #fff; }
.wrap { max-width: 960px; margin: 0 auto; padding: 16px; }
header.site { background: #234; color: #fff; padding: 0 16px; display: flex; flex-wrap: wrap; align-items: center; gap: 4px; }
header.site .brand { font-weight: 600; margin-right: auto; padding: 12px 0; }
header.site nav a { display: inline-block; color: #fff; padding: 12px 10px; min-width: 48px; text-align: center; }
footer.site { padding: 16px; border-top: 1px solid #ccc; font-size: 14px; }
img { max-width: 100%; height: auto; }
button, input, select, textarea { font: inherit; } /* the usual reset; WebKit's default for controls is 11 px */
h1 { font-size: 2rem; line-height: 1.2; margin: 0.5em 0; }
p { margin: 0 0 1em; }
table { border-collapse: collapse; }
td, th { border: 1px solid #bbb; padding: 6px 10px; text-align: left; }
`;
files["index.html"] = page({ title: "Fixture site", depth: 0, body: `<main class="wrap"><h1>Fixture site</h1><p>Placeholder home page. See <a href="checks/">the check fixtures</a>.</p></main>` });
files["404.html"] = page({ title: "Not found", depth: 0, body: `<main class="wrap"><h1>Not found</h1><p>Placeholder 404 page, served with status 404 like GitHub Pages.</p></main>` });
files["checks/index.html"] = "PLACEHOLDER"; // filled in below

// ---- 1 layout-shift --------------------------------------------------------------------------
const promoText = "Placeholder announcement: this block arrives after the page has loaded, the way a late promotion, consent notice or personalised message would. " + P(2);
check("layout-shift", "good", "pass", { note: "late content fills a slot with reserved min-height" }, page({
  title: "layout-shift good", depth: 3,
  css: `.slot { min-height: 240px; background: #eef; padding: 16px; } @media (min-width: 1000px) { .slot { min-height: 120px; } }`,
  body: `<main class="wrap"><h1>Late content, reserved space</h1><div class="slot" id="slot"></div>
<img src="../../../media/photo-3x2.png" width="1200" height="800" alt="">${paras(6)}</main>`,
  script: `addEventListener("load", () => setTimeout(() => { document.getElementById("slot").textContent = ${JSON.stringify(promoText)}; }, 300));`,
}));
check("layout-shift", "bad", "fail", { widths: [768, 360, 390, 430, 414], note: "banner inserted 300 ms after load pushes the page down; ~200 px tall below 1000 px wide, 64 px above, so CLS < 0.1 on wide screens" }, page({
  title: "layout-shift bad", depth: 3,
  css: `.banner { background: #fe9; padding: 16px; min-height: 200px; } @media (min-width: 1000px) { .banner { min-height: 64px; } }`,
  body: `<main class="wrap" id="main"><h1>Late banner</h1>
<img src="../../../media/photo-3x2.png" width="1200" height="800" alt="">${paras(6)}</main>`,
  script: `addEventListener("load", () => setTimeout(() => { const b = document.createElement("div"); b.className = "banner"; b.textContent = ${JSON.stringify(promoText.slice(0, 140))}; const m = document.getElementById("main"); m.insertBefore(b, m.firstChild); }, 300));`,
}));

// ---- 2 blank-screen (fixtures only: CI-only criterion, needs screenshots) -----------------------
check("blank-screen", "good", "pass", { probe: false }, page({ title: "blank-screen good", depth: 3, body: `<main class="wrap"><h1>Paints at once</h1>${paras(5)}</main>` }));
check("blank-screen", "bad", "fail", { probe: false, note: "anti-flicker snippet: body at opacity 0 for 1.5 s after load" }, page({
  title: "blank-screen bad", depth: 3, css: `body.hide { opacity: 0; }`,
  body: `<main class="wrap"><h1>Hidden until a script says so</h1>${paras(5)}</main>`,
  script: `document.body.classList.add("hide"); addEventListener("load", () => setTimeout(() => document.body.classList.remove("hide"), 1500));`,
}));

// ---- 3 overlap ---------------------------------------------------------------------------------
const heroCss = `.hero { position: relative; padding: 16px 0; min-height: 170px; }
.hero h1 { max-width: 60%; font-size: 2rem; }
.hero .badge { position: absolute; top: 8px; right: 0; width: 140px; height: 140px; }`;
const heroBody = `<main class="wrap"><div class="hero"><img class="badge" src="../../../media/square.png" width="400" height="400" alt="">
<h1>A placeholder headline that runs long enough to wrap onto several lines</h1></div>${paras(4)}</main>`;
check("overlap", "good", "pass", { note: "badge moves into the flow below 800 px" }, page({
  title: "overlap good", depth: 3, body: heroBody,
  css: heroCss + `\n@media (max-width: 800px) { .hero .badge { position: static; display: block; width: 100px; height: 100px; } .hero h1 { max-width: none; } .hero { min-height: 0; } }`,
}));
check("overlap", "bad", "fail", { widths: [768, 360, 390, 430, 414], also: [{ criterion: "resize-rotation", widths: [1280], why: "1280x800 swapped is 800 wide, inside the max-width: 800px rule" }],
  note: "a max-width: 800px rule lets the headline run under the absolutely positioned badge" }, page({
  title: "overlap bad", depth: 3, body: heroBody, css: heroCss + `\n@media (max-width: 800px) { .hero h1 { max-width: none; } }`,
}));

// ---- 4 horizontal-overflow ---------------------------------------------------------------------
const table = `<table class="data"><thead><tr>${["Item", "Quantity", "Unit", "Supplier", "Region", "Status", "Updated"].map((h) => `<th>${h}</th>`).join("")}</tr></thead><tbody>
${Array.from({ length: 6 }, (_, i) => `<tr><td>Placeholder item ${i + 1}</td><td>${(i + 1) * 12}</td><td>boxes</td><td>Placeholder supplier</td><td>North-west</td><td>pending</td><td>2026-01-0${i + 1}</td></tr>`).join("\n")}</tbody></table>`;
const pre = `<pre class="code">const placeholderConfiguration = { columns: 12, gutter: 24, breakpoints: [360, 390, 414, 430, 768, 1280, 1920] };</pre>`;
check("horizontal-overflow", "good", "pass", { note: "wide table and code block scroll inside their own overflow-x: auto boxes" }, page({
  title: "horizontal-overflow good", depth: 3,
  css: `.data { width: 900px; } .scroll { overflow-x: auto; } .code { background: #f4f4f4; padding: 12px; font-size: 14px; margin: 0; }`,
  body: `<main class="wrap"><h1>Wide table, scroll box</h1><p>${P(2)}</p><div class="scroll">${table}</div><p>${P(2, 2)}</p><div class="scroll">${pre}</div>${paras(2)}</main>`,
}));
check("horizontal-overflow", "bad", "fail", { widths: [768, 360, 390, 430, 414], also: [{ criterion: "resize-rotation", widths: [1280], why: "1280x800 swapped is 800 wide, narrower than the 900 px table" }],
  note: "900 px fixed-width table, not in a scroll box" }, page({
  title: "horizontal-overflow bad", depth: 3, css: `.data { width: 900px; }`,
  body: `<main class="wrap"><h1>Wide table</h1><p>${P(2)}</p>${table}${paras(3)}</main>`,
}));
check("horizontal-overflow", "bad-pre", "fail", { widths: [768, 360, 390, 430, 414], also: [{ criterion: "resize-rotation", widths: [1280], why: "1280x800 swapped is 800 wide, narrower than the code line" }],
  note: "a long unwrapped code line" }, page({
  title: "horizontal-overflow bad-pre", depth: 3, css: `.code { background: #f4f4f4; padding: 12px; font-size: 14px; }`,
  body: `<main class="wrap"><h1>Long code line</h1><p>${P(2)}</p>${pre}${paras(3)}</main>`,
}));

// ---- 5 clipped-content -------------------------------------------------------------------------
const cards = Array.from({ length: 3 }, (_, i) => `<div class="card"><h3>Placeholder card ${i + 1}</h3><p>${P(2, i)} ${SENT[(i + 3) % 6]}</p></div>`).join("\n");
check("clipped-content", "good", "pass", { note: "cards grow with their text" }, page({
  title: "clipped-content good", depth: 3, css: `.card { min-height: 150px; border: 1px solid #ccc; padding: 0 16px; margin-bottom: 12px; } .card h3 { margin: 12px 0 4px; } .card p { margin: 0 0 12px; }
.tag { display: inline-block; max-width: 120px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; vertical-align: bottom; }`,
  body: `<main class="wrap"><h1>Cards</h1>${cards}<p>Intentional truncation: <span class="tag">a very long placeholder tag name</span></p></main>`,
}));
check("clipped-content", "bad", "fail", { widths: PHONES, note: "fixed 150 px card height with overflow hidden; the text only fits at tablet and laptop widths" }, page({
  title: "clipped-content bad", depth: 3, css: `.card { height: 150px; overflow: hidden; border: 1px solid #ccc; padding: 0 16px; margin-bottom: 12px; } .card h3 { margin: 12px 0 4px; } .card p { margin: 0; }`,
  body: `<main class="wrap"><h1>Cards</h1>${cards}</main>`,
}));

// ---- 6 small-text ------------------------------------------------------------------------------
check("small-text", "good", "pass", { note: "fluid type with a clamp; captions at 13 px" }, page({
  title: "small-text good", depth: 3, css: `main p { font-size: clamp(1rem, 0.9rem + 0.4vw, 1.25rem); } .caption { font-size: 13px; color: #555; }`,
  body: `<main class="wrap"><h1>Readable text</h1>${paras(3)}<figure><img src="../../../media/photo-4x3.png" width="800" height="600" alt=""><figcaption class="caption">${SENT[1]}</figcaption></figure></main>`,
}));
check("small-text", "bad", "fail", { widths: PHONES, note: "fluid type without a clamp: calc(0.5rem + 0.6vw) is 10-10.6 px on phones" }, page({
  title: "small-text bad", depth: 3, css: `main p { font-size: calc(0.5rem + 0.6vw); }`,
  body: `<main class="wrap"><h1>Fluid text without a floor</h1>${paras(4)}</main>`,
}));
check("small-text", "bad-no-meta-viewport", "fail", { widths: PHONES, note: "no meta viewport: real phones lay out at 980 px and zoom out, so 16 px text shows at ~6 px" }, page({
  title: "small-text bad-no-meta-viewport", depth: 3, viewport: false, body: `<main class="wrap"><h1>No meta viewport</h1>${paras(4)}</main>`,
}));

// ---- 7 tap-targets -----------------------------------------------------------------------------
const inlineLinks = `<p>${SENT[0]} Read <a href="../../../">the home page</a> or <a href="../../">the list of checks</a> for more; inline links in a sentence are exempt.</p>`;
check("tap-targets", "good", "pass", { note: "44 px buttons; one 20 px button with clear space (SC 2.5.8 spacing)" }, page({
  title: "tap-targets good", depth: 3, css: `.share { display: flex; gap: 8px; } .share button { width: 44px; height: 44px; padding: 0; } .lone { width: 20px; height: 20px; padding: 0; margin: 20px; }`,
  body: `<main class="wrap"><h1>Share buttons</h1>${inlineLinks}<div class="share">${["A", "B", "C", "D"].map((l) => `<button type="button" aria-label="Share ${l}">${l}</button>`).join("")}</div><p>${P(2)}</p><p><button type="button" class="lone" aria-label="Close">x</button></p>${paras(2)}</main>`,
}));
check("tap-targets", "bad", "fail", { note: "18 px icon buttons 4 px apart" }, page({
  title: "tap-targets bad", depth: 3, css: `.share { display: flex; gap: 4px; } .share button { width: 18px; height: 18px; padding: 0; font-size: 12px; line-height: 1; }`,
  body: `<main class="wrap"><h1>Share buttons</h1>${inlineLinks}<div class="share">${["A", "B", "C", "D"].map((l) => `<button type="button" aria-label="Share ${l}">${l}</button>`).join("")}</div>${paras(3)}</main>`,
}));

// ---- 8 media-size ------------------------------------------------------------------------------
check("media-size", "good", "pass", { note: "width/height attributes, a CSS aspect-ratio, and an object-fit: cover crop" }, page({
  title: "media-size good", depth: 3, css: `.thumb { width: 100%; height: 200px; object-fit: cover; } .ratio { width: 100%; aspect-ratio: 3 / 2; }`,
  body: `<main class="wrap"><h1>Sized media</h1><img src="../../../media/photo-3x2.png" width="1200" height="800" alt=""><p>${P(2)}</p>
<img class="thumb" src="../../../media/photo-4x3.png" width="800" height="600" alt=""><p>${P(2, 1)}</p><img class="ratio" src="../../../media/photo-3x2.png" alt="">${paras(2)}</main>`,
}));
check("media-size", "bad", "fail", { note: "fixed CSS height with width: 100% and no object-fit: distorted at every width" }, page({
  title: "media-size bad", depth: 3, css: `.hero-img { width: 100%; height: 260px; }`,
  body: `<main class="wrap"><h1>Distorted image</h1><img class="hero-img" src="../../../media/photo-4x3.png" width="800" height="600" alt="">${paras(4)}</main>`,
}));
check("media-size", "bad-unsized", "fail", { note: "no width/height attributes and no aspect-ratio",
  also: [{ criterion: "layout-shift", may: true, widths: [768, 1280, 360, 390, 430, 414], why: "the unsized image can arrive after first paint and push the text down (timing-dependent)" }] }, page({
  title: "media-size bad-unsized", depth: 3,
  body: `<main class="wrap"><h1>Unsized image</h1><p>${P(1)}</p><img src="../../../media/photo-3x2.png" alt="">${paras(4)}</main>`,
}));

// ---- 9 resize-rotation -------------------------------------------------------------------------
const r9Body = `<div class="hero" id="hero"><p>Placeholder hero strip across the full width.</p></div>
<main class="wrap layout" id="layout"><h1>Resize and rotate</h1>${paras(4)}</main>`;
const r9Css = `.hero { background: #def; padding: 16px; } .hero p { margin: 0; }`;
check("resize-rotation", "good", "pass", { note: "fluid widths, no script sizing" }, page({ title: "resize-rotation good", depth: 3, css: r9Css, body: r9Body }));
check("resize-rotation", "bad", "fail", { note: "hero sized to the load-time width in px (breaks when the window narrows); layout re-fitted by a resize listener registered with {once: true} (stays at the first resized width)" }, page({
  title: "resize-rotation bad", depth: 3, css: r9Css, body: r9Body,
  script: `const de = document.documentElement;
document.getElementById("hero").style.width = de.clientWidth + "px";
addEventListener("resize", () => { document.getElementById("layout").style.width = de.clientWidth + "px"; }, { once: true });`,
}));

// ---- 10 hidden-under-fixed ---------------------------------------------------------------------
const toc = `<nav class="toc" aria-label="Contents"><ol>${[1, 2, 3, 4].map((i) => `<li><a href="#s${i}">Section ${i}</a></li>`).join("")}</ol></nav>`;
const sections = [1, 2, 3, 4].map((i) => `<h2 id="s${i}">Section ${i}</h2>${paras(5, i)}${i === 1 ? `<p>${SENT[2]}<sup><a href="#note-1">1</a></sup> ${SENT[3]}</p>` : ""}`).join("\n");
const hufBody = `<main class="wrap"><h1>Sections</h1>${toc}${sections}<ol class="notes"><li id="note-1">Placeholder note text for the first note.</li></ol>${paras(8)}</main>`;
const hufCss = `header.site { position: sticky; top: 0; z-index: 2; } .toc a { display: inline-block; padding: 6px 0; min-height: 32px; }`;
check("hidden-under-fixed", "good", "pass", { note: "sticky header with scroll-padding-top" }, page({ title: "hidden-under-fixed good", depth: 3, css: hufCss + ` html { scroll-padding-top: 72px; }`, body: hufBody }));
check("hidden-under-fixed", "bad", "fail", { note: "sticky header, no scroll-padding: jump targets land under it" }, page({ title: "hidden-under-fixed bad", depth: 3, css: hufCss, body: hufBody }));

// ---- 11 jank -----------------------------------------------------------------------------------
const busy = `function busy(ms) { const t = performance.now(); while (performance.now() - t < ms) {} }`;
check("jank", "good", "pass", { note: "work split into 10 ms chunks" }, page({
  title: "jank good", depth: 3, body: `<main class="wrap"><h1>Chunked work</h1>${paras(10)}</main>`,
  script: `${busy}\naddEventListener("load", () => { let n = 0; const step = () => { busy(10); if (++n < 10) setTimeout(step, 0); }; setTimeout(step, 300); });`,
}));
check("jank", "bad", "fail", { note: "200 ms task 300 ms after load, 90 ms task on the first scroll" }, page({
  title: "jank bad", depth: 3, body: `<main class="wrap"><h1>Long tasks</h1>${paras(10)}</main>`,
  script: `${busy}\naddEventListener("load", () => setTimeout(() => busy(200), 300));\naddEventListener("scroll", () => busy(90), { once: true });`,
}));

// ---- 12 broken-resources -----------------------------------------------------------------------
const goodJs = `window.__fixtureScriptRan = true; document.documentElement.dataset.enhanced = "yes";\n`;
files["shared/enhance.js"] = goodJs;
files["shared/throws.js"] = `window.__fixtureScriptRan = true;\nconst list = document.querySelector(".missing-list");\nlist.appendChild(document.createElement("li")); // TypeError: list is null\n`;
files["shared/fetch-index.js"] = `window.__fixtureScriptRan = true;\nfetch("missing-index.json").then((r) => { if (!r.ok) throw new Error("index.json: HTTP " + r.status); return r.json(); }).then((d) => { document.title = String(d.length); });\n`;
files["shared/page.css"] = `.note { border-left: 4px solid #89a; padding-left: 12px; }\n@font-face { font-family: "Fixture Serif"; src: url("../fonts/serif.woff2") format("woff2"); font-display: swap; }\n.serif { font-family: "Fixture Serif", Georgia, serif; }\n`;
const brBody = (extra) => `<main class="wrap"><h1>Resources</h1><p class="note serif">${P(2)}</p><img src="../../../media/photo-4x3.png" width="800" height="600" alt="">${extra}${paras(2)}</main>`;
const brHead = (s = "enhance.js") => `<link rel="stylesheet" href="../../../shared/page.css">\n<script src="../../../shared/${s}" defer></script>\n`;
check("broken-resources", "good", "pass", { note: "site CSP (04 M7) with self-hosted CSS, font, image and script; tests 'self' under the frame's opaque origin" }, page({ title: "broken-resources good", depth: 3, csp: true, head: brHead(), body: brBody("") }));
check("broken-resources", "good-no-csp", "pass", { note: "same page without the CSP" }, page({ title: "broken-resources good-no-csp", depth: 3, head: brHead(), body: brBody("") }));
files["shared/data.json"] = JSON.stringify([{ title: "Placeholder entry 1" }, { title: "Placeholder entry 2" }]) + "\n";
files["shared/fetch-ok.js"] = `window.__fixtureScriptRan = true;\nfetch(new URL("data.json", document.currentScript.src)).then((r) => { if (!r.ok) throw new Error("data.json: HTTP " + r.status); return r.json(); }).then((d) => { const p = document.createElement("p"); p.textContent = d.length + " placeholder entries"; document.querySelector("main").appendChild(p); });\n`;
check("broken-resources", "good-fetch", "pass", { note: "site CSP; a script fetches a same-origin JSON file (like list-search.js and index.json) and renders it" }, page({ title: "broken-resources good-fetch", depth: 3, csp: true, head: brHead("fetch-ok.js"), body: brBody("") }));
check("broken-resources", "bad-img404", "fail", { note: "image answers 404" }, page({ title: "broken-resources bad-img404", depth: 3, csp: true, head: brHead(), body: brBody(`<img src="../../../media/missing.png" width="800" height="600" alt="">`) }));
check("broken-resources", "bad-css404", "fail", { note: "stylesheet answers 404" }, page({ title: "broken-resources bad-css404", depth: 3, csp: true, head: brHead() + `<link rel="stylesheet" href="../../../shared/missing.css">\n`, body: brBody("") }));
check("broken-resources", "bad-script-error", "fail", { note: "script throws a TypeError at load" }, page({ title: "broken-resources bad-script-error", depth: 3, csp: true, head: brHead("throws.js"), body: brBody("") }));
check("broken-resources", "bad-fetch404", "fail", { note: "script fetches a missing JSON file and leaves the rejection unhandled" }, page({ title: "broken-resources bad-fetch404", depth: 3, csp: true, head: brHead("fetch-index.js"), body: brBody("") }));
check("broken-resources", "bad-offorigin", "fail", { note: "off-origin image without CSP: loads locally, CI aborts it" }, page({ title: "broken-resources bad-offorigin", depth: 3, head: brHead(), body: brBody(`<img src="__OFF_ORIGIN__/site-fixture/media/square.png" width="400" height="400" alt="">`) }));
check("broken-resources", "bad-offorigin-csp", "fail", { note: "off-origin image under the site CSP: blocked by img-src 'self'" }, page({ title: "broken-resources bad-offorigin-csp", depth: 3, csp: true, head: brHead(), body: brBody(`<img src="__OFF_ORIGIN__/site-fixture/media/square.png" width="400" height="400" alt="">`) }));
check("broken-resources", "bad-inline-csp", "fail", { note: "inline script under the site CSP: blocked by script-src 'self'" }, page({ title: "broken-resources bad-inline-csp", depth: 3, csp: true, head: brHead(), body: brBody(""), script: `document.title = "inline ran";` }));

// ---- realistic all-good pages (false-positive rate on ordinary content) ---------------------------
check("all", "article", "pass", { note: "realistic page, nothing should fail; blog-like article: CSP, sticky header with scroll-padding, figure, scroll boxes, notes" }, page({
  title: "article", depth: 3, csp: true,
  head: `<link rel="stylesheet" href="../../../shared/article.css">\n<script src="../../../shared/enhance.js" defer></script>\n`,
  body: `<main class="wrap"><h1>A placeholder article</h1><p class="meta">Placeholder byline, 1 January 2026</p>${toc}
<figure><img src="../../../media/photo-3x2.png" width="1200" height="800" alt=""><figcaption>${SENT[4]}</figcaption></figure>
${[1, 2, 3, 4].map((i) => `<h2 id="s${i}">Section ${i}</h2>${paras(4, i)}${i === 2 ? `<div class="scroll">${table}</div>` : ""}${i === 3 ? `<div class="scroll">${pre}</div>` : ""}${i === 1 ? `<p>${SENT[2]}<sup><a href="#note-1">1</a></sup></p>` : ""}`).join("\n")}
<ol class="notes"><li id="note-1">Placeholder note text.</li></ol>${paras(6)}</main>`,
}));
files["shared/article.css"] = `header.site { position: sticky; top: 0; z-index: 2; }\nhtml { scroll-padding-top: 72px; }\n.toc a { display: inline-block; padding: 6px 0; min-height: 32px; }\n.meta, figcaption { font-size: 14px; color: #555; }\n.scroll { overflow-x: auto; }\n.data { width: 900px; }\n.code { background: #f4f4f4; padding: 12px; font-size: 14px; margin: 0; }\nfigure { margin: 0 0 1em; }\n`;
check("all", "portfolio", "pass", { note: "realistic page, nothing should fail; image grid with object-fit, 44 px buttons" }, page({
  title: "portfolio", depth: 3,
  css: `.grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(220px, 1fr)); gap: 12px; } .grid img { width: 100%; height: 180px; object-fit: cover; display: block; }
.filters { display: flex; flex-wrap: wrap; gap: 8px; margin-bottom: 12px; } .filters button { min-height: 44px; padding: 0 16px; }`,
  body: `<main class="wrap"><h1>Placeholder portfolio</h1><div class="filters">${["All", "Prints", "Drawings", "Photos"].map((x) => `<button type="button">${x}</button>`).join("")}</div>
<div class="grid">${Array.from({ length: 9 }, (_, i) => `<figure style="margin:0"><img src="../../../media/${["photo-3x2", "photo-4x3", "square"][i % 3]}.png" width="${[1200, 800, 400][i % 3]}" height="${[800, 600, 400][i % 3]}" alt=""><figcaption>Placeholder work ${i + 1}</figcaption></figure>`).join("\n")}</div>${paras(2)}</main>`,
}));

// ---- S10 calibration pages ---------------------------------------------------------------------
const calCss = `body { margin: 0; } .block { min-height: 100vh; background: #eef; padding: 16px; } .spacer { background: #fe9; }`;
const cal = (name, kind, meta, html) => { add(`calibration/${name}/`, html); manifest.calibration.push({ page: `calibration/${name}/`, kind, ...meta }); };
const calPage = (title, body, script, css = calCss, head = "") => `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>${title}</title>
<style>${css}</style>${head}</head><body>${body}
<script>${script}</script></body></html>
`;
const shiftScript = (targets) => `const de = document.documentElement;
addEventListener("load", () => { ${targets.map(([at, cls]) => `setTimeout(() => { const s = document.createElement("div"); s.className = "spacer"; s.style.height = Math.round(${cls} * Math.max(de.clientWidth, de.clientHeight)) + "px"; document.body.insertBefore(s, document.body.firstChild); }, ${at});`).join(" ")} });`;
const blockBody = `<div class="block"><h1>Calibration block</h1>${paras(6)}</div>${paras(4)}`;
for (const v of [0.05, 0.08, 0.1, 0.13, 0.2, 0.4])
  cal(`cls-${v}`, "cls", { target: v, waitMs: 1200, note: `one shift of ${v} x the larger viewport side with the whole viewport moving: CLS = ${v}` },
    calPage(`cls ${v}`, blockBody, shiftScript([[300, v]])));
cal("cls-two-windows", "cls", { target: 0.06, naiveSum: 0.12, waitMs: 2600, note: "two 0.06 shifts 1.6 s apart: separate session windows, CLS 0.06 (a plain sum says 0.12)" },
  calPage("cls two windows", blockBody, shiftScript([[300, 0.06], [1900, 0.06]])));
cal("cls-font-swap", "cls", { target: null, waitMs: 1500, note: "web font (font-display: swap) delayed 800 ms; text reflows when it arrives" },
  calPage("cls font swap", `<div class="block serif"><h1>Font swap</h1>${paras(8, 2)}</div>`, "",
    `${calCss} @font-face { font-family: "Fixture Serif"; src: url("../../fonts/serif.woff2?delay=800") format("woff2"); font-display: swap; } .serif { font-family: "Fixture Serif", Arial, sans-serif; font-size: 18px; }`));
cal("cls-image-nodims", "cls", { target: null, waitMs: 1200, note: "image without width/height, delayed 600 ms, above the text" },
  calPage("cls image no dims", `<div class="block"><h1>Image without dimensions</h1><img src="../../media/photo-3x2.png?delay=600" alt="" style="max-width:100%;height:auto;display:block">${paras(6)}</div>`, ""));
cal("cls-scroll-header", "cls", { target: null, waitMs: 800, scroll: true, note: "header switches to position: fixed after 50 px of scroll; content jumps up by its height" },
  calPage("cls scroll header", `<header class="hdr" id="hdr">Placeholder header</header>${blockBody}${paras(10)}`,
    `const h = document.getElementById("hdr"); addEventListener("scroll", () => h.classList.toggle("fixed", scrollY > 50), { passive: true });`,
    `${calCss} .hdr { height: 120px; background: #234; color: #fff; padding: 16px; } .hdr.fixed { position: fixed; top: 0; left: 0; right: 0; height: 56px; }`));
for (const ms of [30, 45, 60, 80, 120, 250])
  cal(`task-${ms}`, "task", { target: ms, waitMs: 1000, note: `one ${ms} ms task 300 ms after load` },
    calPage(`task ${ms}`, blockBody, `${busy}\naddEventListener("load", () => setTimeout(() => busy(${ms}), 300));`));
cal("task-load-120", "task", { target: 120, waitMs: 800, note: "120 ms inline script while parsing, before first paint" },
  calPage("task load 120", blockBody, `${busy}\nbusy(120);`));
cal("task-scroll-70", "task", { target: 70, waitMs: 600, scroll: true, note: "70 ms task in the first scroll event" },
  calPage("task scroll 70", blockBody + paras(10), `${busy}\naddEventListener("scroll", () => busy(70), { once: true });`));
cal("task-chunked", "task", { target: 20, waitMs: 1000, note: "ten 20 ms tasks back to back (setTimeout 0): no task over 50 ms" },
  calPage("task chunked", blockBody, `${busy}\naddEventListener("load", () => setTimeout(() => { let n = 0; const step = () => { busy(20); if (++n < 10) setTimeout(step, 0); }; step(); }, 300));`));

// ---- environment pages for the hidden-frame experiment ------------------------------------------
add("env/plain/", page({ title: "env plain", depth: 2, head: `<link rel="stylesheet" href="../../shared/page.css">\n<script src="../../shared/enhance.js" defer></script>\n`,
  body: `<main class="wrap"><h1>Environment</h1><p class="serif">${P(2)}</p><img src="../../media/photo-4x3.png" width="800" height="600" alt=""><img src="__OFF_ORIGIN__/site-fixture/media/square.png" width="400" height="400" alt="">${paras(3)}</main>` }));
add("env/csp/", page({ title: "env csp", depth: 2, csp: true, head: `<link rel="stylesheet" href="../../shared/page.css">\n<script src="../../shared/enhance.js" defer></script>\n`,
  body: `<main class="wrap"><h1>Environment (site CSP)</h1><p class="serif">${P(2)}</p><img src="../../media/photo-4x3.png" width="800" height="600" alt="">${paras(3)}</main>` }));
files["shared/rejects.js"] = `Promise.reject(new Error("placeholder rejection"));\n`;
add("env/errors/", page({ title: "env errors", depth: 2, head: `<script src="../../shared/throws.js" defer></script>\n<script src="../../shared/rejects.js" defer></script>\n<script src="../../shared/fetch-ok.js" defer></script>\n`,
  body: `<main class="wrap"><h1>Environment (errors)</h1>${paras(2)}</main>` }));
manifest.env.push({ page: "env/errors/", note: "a script that throws, one that rejects a promise, a same-origin fetch; no CSP" });
manifest.env.push({ page: "env/plain/", note: "same-origin image, font, script; one off-origin image" }, { page: "env/csp/", note: "site CSP; same-origin image, font, CSS, script" });

// checks index (lists every fixture; links are plain page links, not in-page anchors)
files["checks/index.html"] = page({ title: "Check fixtures", depth: 1, body: `<main class="wrap"><h1>Check fixtures</h1><ul>${manifest.pages.map((p) => `<li><a href="../${p.page}">${p.page}</a> (${p.expect})</li>`).join("")}</ul></main>` });

rmSync(join(SITE, "checks"), { recursive: true, force: true });
rmSync(join(SITE, "calibration"), { recursive: true, force: true });
rmSync(join(SITE, "env"), { recursive: true, force: true });
for (const [p, body] of Object.entries(files)) { mkdirSync(dirname(join(SITE, p)), { recursive: true }); writeFileSync(join(SITE, p), body); }
for (const p of manifest.pages) if (!p.widths) p.widths = p.expect === "fail" ? ALL : [];
manifest.presets = [
  { name: "laptop", class: "laptop", width: 1920, height: 1080, dpr: 1 },
  { name: "tablet-portrait", class: "tablet", width: 768, height: 1024, dpr: 2 },
  { name: "tablet-landscape", class: "tablet", width: 1280, height: 800, dpr: 2 },
  { name: "small-phone", class: "phone", width: 360, height: 640, dpr: 3 },
  { name: "common-phone", class: "phone", width: 390, height: 844, dpr: 3 },
  { name: "large-phone", class: "phone", width: 430, height: 932, dpr: 3 },
  { name: "phone", class: "phone", width: 414, height: 896, dpr: 3 },
];
manifest.criteria = [
  [1, "layout-shift"], [2, "blank-screen"], [3, "overlap"], [4, "horizontal-overflow"], [5, "clipped-content"], [6, "small-text"],
  [7, "tap-targets"], [8, "media-size"], [9, "resize-rotation"], [10, "hidden-under-fixed"], [11, "jank"], [12, "broken-resources"],
].map(([num, id]) => ({ num, id }));
writeFileSync(join(here, "../fixtures/manifest.json"), JSON.stringify(manifest, null, 1) + "\n");
console.log(`fixtures: ${Object.keys(files).length} files, ${manifest.pages.length} check pages, ${manifest.calibration.length} calibration pages`);

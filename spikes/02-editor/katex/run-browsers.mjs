// S11 browser runner (Playwright, Chromium/Firefox/WebKit). Builds the pages with Vite, serves
// them with `vite preview` on 127.0.0.1:5311, then:
//   compare: renders every corpus formula through Tiptap's node views and through the plain page
//            script, and compares the HTML byte for byte with each other, with renderToString in
//            Node, and across engines;
//   cls:     loads the layout-shift pages with KaTeX's JS, CSS or fonts delayed and records CLS.
// Usage: node katex/run-browsers.mjs [compare] [cls] [--engines=chromium,firefox,webkit] [--reps=3] [--delay=1000]
import { build, preview } from "vite";
import { chromium, firefox, webkit } from "playwright";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import katex from "katex";
import { createHash } from "node:crypto";
import { KATEX_OPTIONS, optionsFor } from "./options.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const opt = (k, d) => (args.find((a) => a.startsWith(`--${k}=`)) || "").split("=")[1] || d;
const doCompare = args.includes("compare") || !args.includes("cls");
const doCls = args.includes("cls") || !args.includes("compare");
const ENGINES = opt("engines", "chromium,firefox,webkit").split(",");
const REPS = +opt("reps", 3);
const DELAY = +opt("delay", 1000);
const VIEWPORTS = [{ name: "1280x800@1", width: 1280, height: 800 }, { name: "390x844@3", width: 390, height: 844, deviceScaleFactor: 3 }];
const types = { chromium, firefox, webkit };

await build({ configFile: join(here, "vite.config.mjs") });
const server = await preview({ configFile: join(here, "vite.config.mjs") });
const ORIGIN = "http://127.0.0.1:5311";

const corpus = JSON.parse(readFileSync(join(here, "public/corpus/corpus.json"), "utf8"));
const items = [
  ...corpus.spec.map((x) => ({ id: x.id, mode: x.mode, tex: x.tex, set: "spec" })),
  ...corpus.common.map((x) => ({ id: x.id, mode: x.mode, tex: x.tex, set: "common" })),
  ...corpus.macro.map((x) => ({ id: x.id, mode: x.mode, tex: x.tex, set: "macro" })),
  // Every spec and common formula in the other mode too, for coverage of both node types.
  ...[...corpus.spec, ...corpus.common].map((x) => ({ id: x.id + "~", mode: x.mode === "display" ? "inline" : "display", tex: x.tex, set: "swapped" })),
];
const nodeStr = new Map(items.map((it) => [it.id, katex.renderToString(it.tex, optionsFor(it.mode))]));

const firstDiff = (a, b) => {
  if (a === b) return null;
  let i = 0; while (i < a.length && a[i] === b[i]) i++;
  return { at: i, a: a.slice(Math.max(0, i - 40), i + 60), b: b.slice(Math.max(0, i - 40), i + 60), lenA: a.length, lenB: b.length };
};
const withTimeout = (p, ms, what) => Promise.race([p, new Promise((_, rej) => setTimeout(() => rej(new Error(`timeout ${ms} ms: ${what}`)), ms))]);

const results = { katex: katex.version, options: KATEX_OPTIONS, delayMs: DELAY, reps: REPS, engines: {}, compare: {}, cls: {} };
const probe = readFileSync(join(here, "cls-probe.js"), "utf8");

for (const name of ENGINES) {
  const browser = await types[name].launch();
  results.engines[name] = browser.version();
  console.log(`\n=== ${name} ${browser.version()}`);
  const ctx = await browser.newContext();
  // Pages may only reach the preview server: abort anything else (no CDN, no network).
  await ctx.route((url) => !url.href.startsWith(ORIGIN), (r) => r.abort());

  if (doCompare) {
    // One formula per call. A renderer crash or a thrown exception is recorded, and the page is
    // reopened, so one bad formula doesn't end the run.
    const runAll = async (path, fn, argFor, list = items) => {
      let page = null;
      const open = async () => { page = await ctx.newPage(); page.on("console", (m) => consoleMsgs.push(`${m.type()}: ${m.text()}`.slice(0, 200))); await page.goto(`${ORIGIN}/${path}`); await page.waitForFunction(() => window.s11ready); };
      await open();
      const v = await page.evaluate(() => (window.s11tiptap || window.s11plain).katexVersion);
      const out = [];
      for (const it of list) {
        if (process.env.S11_TRACE) console.log(path, it.id);
        try { out.push(await withTimeout(page.evaluate(fn, argFor(it)), 60_000, `${path} ${it.id}`)); }
        catch (e) {
          const msg = e.message.split("\n")[0];
          out.push({ id: it.id, failed: /crash/i.test(msg) ? "renderer crashed" : msg.replace(/^page\.evaluate: /, "").slice(0, 100) });
          await page.close().catch(() => {});
          await open();
        }
      }
      await page.close();
      return { v, r: out };
    };
    const consoleMsgs = [];
    const tip = await runAll("tiptap.html", (x) => window.s11tiptap.runOne(x, { naiveToo: true }), (it) => it);
    const plain = await runAll("plain.html", ([x, o]) => window.s11plain.runOne(x, o), (it) => [it, KATEX_OPTIONS]);
    const layout = await runAll("plain.html", ([x, o]) => window.s11plain.layoutOne(x, o), (it) => [it, KATEX_OPTIONS], items.filter((it) => it.set === "macro" || it.set === "spec"));

    const rows = items.map((it, i) => {
      const t = tip.r[i], p = plain.r[i], n = nodeStr.get(it.id);
      if (t.failed || p.failed) return { id: it.id, set: it.set, mode: it.mode, tiptapFailed: t.failed || null, plainFailed: p.failed || null, domSha: p.dom?.sha ?? null, domHtml: p.dom?.text ?? null };
      const nSha = createHash("sha256").update(n).digest("hex");
      const txt = (x) => x.text;
      return {
        id: it.id, set: it.set, mode: it.mode, bytes: p.dom.len,
        nodeStr_eq_plainStr: nSha === p.str.sha, nodeStr_eq_tiptapStr: nSha === t.str.sha,
        tiptapDom_eq_plainDom: t.html.sha === p.dom.sha, tiptapError: !!t.error,
        plainDom_eq_str: p.dom.sha === p.str.sha, plainDom_eq_strReserialized: p.dom.sha === p.strReserialized.sha, plainDom_semEqual_str: p.semEqual,
        naive_eq_tiptap: t.naive.sha === t.html.sha,
        ms_tiptap: t.ms, ms_plain: p.ms,
        diff_dom_str: txt(p.dom) && txt(p.str) ? firstDiff(p.dom.text, p.str.text) : (p.dom.sha === p.str.sha ? null : "large"),
        diff_tiptap_plain: txt(t.html) && txt(p.dom) ? firstDiff(t.html.text, p.dom.text) : (t.html.sha === p.dom.sha ? null : "large"),
        diff_naive: txt(t.naive) && txt(t.html) ? firstDiff(t.naive.text, t.html.text) : null,
        domSha: p.dom.sha, domHtml: p.dom.text, canonSha: p.canon.sha,
      };
    });
    const count = (k) => rows.filter((r) => r[k]).length;
    const summary = {
      katexInPage: { tiptapBundle: tip.v, vendoredMinJs: plain.v }, n: rows.length,
      failed: rows.filter((r) => r.tiptapFailed || r.plainFailed).map((r) => `${r.id}: tiptap=${r.tiptapFailed}, plain=${r.plainFailed}`),
      nodeStr_eq_plainStr: count("nodeStr_eq_plainStr"), nodeStr_eq_tiptapStr: count("nodeStr_eq_tiptapStr"),
      tiptapDom_eq_plainDom: count("tiptapDom_eq_plainDom"), tiptapErrorPath: count("tiptapError"),
      plainDom_eq_str: count("plainDom_eq_str"), plainDom_eq_strReserialized: count("plainDom_eq_strReserialized"), plainDom_semEqual_str: count("plainDom_semEqual_str"),
      naive_eq_tiptap_display: rows.filter((r) => r.mode === "display" && r.naive_eq_tiptap).length, displayItems: rows.filter((r) => r.mode === "display").length,
      maxMs_tiptap: Math.max(...rows.filter((r) => r.ms_tiptap !== undefined).map((r) => r.ms_tiptap)), maxMs_plain: Math.max(...rows.filter((r) => r.ms_plain !== undefined).map((r) => r.ms_plain)),
      macroMs: Object.fromEntries(rows.filter((r) => r.set === "macro").map((r) => [r.id, r.ms_plain === undefined ? "failed" : [+r.ms_plain.toFixed(1), +r.ms_tiptap.toFixed(1)]])),
      consoleMessages: consoleMsgs.slice(0, 10), consoleCount: consoleMsgs.length,
    };
    summary.layout = Object.fromEntries(layout.r.filter((x) => x.id.startsWith("m")).map((x) => [x.id, x.failed || x.threw || `${x.ms.toFixed(1)}ms ${x.width}x${x.height}px pageW=${x.pageWidth}`]));
    results.compare[name] = { summary, rows };
    console.log(JSON.stringify({ ...summary, macroMs: undefined, layout: undefined }, null, 0));
    console.log("macro ms [plain, tiptap]:", JSON.stringify(summary.macroMs));
    console.log("macro layout (attached, 2 frames):", JSON.stringify(summary.layout));
    const d = rows.find((r) => r.diff_dom_str);
    if (d) console.log("first dom-vs-string diff:", d.id, JSON.stringify(d.diff_dom_str));
  }

  if (doCls) {
    const variants = JSON.parse(readFileSync(join(here, "public/cls/variants.json"), "utf8"));
    results.cls[name] = {};
    for (const vp of VIEWPORTS) {
      if (name === "firefox" && vp.deviceScaleFactor) vp.isMobile = undefined; // Firefox has no isMobile
      for (const [variant, v] of Object.entries(variants)) {
        const runs = [];
        for (let rep = 0; rep < REPS; rep++) {
          const c = await browser.newContext({ viewport: { width: vp.width, height: vp.height }, deviceScaleFactor: vp.deviceScaleFactor || 1 });
          await c.route((url) => !url.href.startsWith(ORIGIN), (r) => r.abort());
          const delayed = (pat) => c.route(pat, (r) => setTimeout(() => r.continue().catch(() => {}), DELAY));
          if (v.delay.includes("js")) await delayed("**/vendor/katex/katex.min.js");
          if (v.delay.includes("css")) await delayed("**/vendor/katex/katex.min.css");
          if (v.delay.includes("fonts")) await delayed("**/vendor/katex/fonts/*.woff2");
          await c.addInitScript(probe);
          const page = await c.newPage();
          const t0 = Date.now();
          await page.goto(`${ORIGIN}/cls/${variant}.html`, { waitUntil: "load" });
          if (v.js) await page.waitForFunction(() => window.__katexDone, null, { timeout: 15_000 });
          await page.evaluate(() => document.fonts.ready);
          await page.waitForTimeout(1500);
          const r = await page.evaluate(() => {
            const S = window.__s11;
            const math = [...document.querySelectorAll(".math")];
            return {
              nativeSupported: S.nativeSupported, native: S.native.reduce((a, e) => a + e.value, 0), nativeEntries: S.native.length,
              approx: S.approx, approxFrames: S.approxFrames, fcp: S.fcp, katexDone: window.__katexDone ?? null,
              rawTexLeft: math.filter((m) => !m.querySelector(".katex")).length, katexErrors: document.querySelectorAll(".katex-error").length,
              sentinelTop: document.getElementById("sentinel").getBoundingClientRect().top,
            };
          });
          r.wallMs = Date.now() - t0;
          runs.push(r);
          await c.close();
        }
        const med = (k) => { const a = runs.map((r) => r[k]).filter((x) => x !== null).sort((x, y) => x - y); return a.length ? a[a.length >> 1] : null; };
        const agg = { native: runs[0].nativeSupported ? med("native") : null, nativeMax: runs[0].nativeSupported ? Math.max(...runs.map((r) => r.native)) : null,
          approx: med("approx"), approxMax: Math.max(...runs.map((r) => r.approx)), fcp: med("fcp"), katexDone: med("katexDone"),
          rawTexLeft: Math.max(...runs.map((r) => r.rawTexLeft)), sentinelTop: med("sentinelTop"), runs };
        results.cls[name][`${variant} ${vp.name}`] = agg;
        const f = (x) => (x === null ? "  n/a " : x.toFixed(4));
        console.log(`${variant.padEnd(34)} ${vp.name.padEnd(11)} nativeCLS=${f(agg.native)} (max ${f(agg.nativeMax)}) approxCLS=${f(agg.approx)} (max ${f(agg.approxMax)}) fcp=${agg.fcp === null ? "n/a" : agg.fcp.toFixed(0)}ms katexDone=${agg.katexDone === null ? "-" : agg.katexDone.toFixed(0)}ms rawTeXLeft=${agg.rawTexLeft}`);
      }
    }
  }
  await browser.close();
}
await server.close();

const file = join(here, `results/browsers-${doCompare ? "compare" : ""}${doCompare && doCls ? "-" : ""}${doCls ? "cls" : ""}.json`);
// Keep the results file small: drop per-formula HTML except for cross-engine comparison below.
if (doCompare) {
  const engines = Object.keys(results.compare);
  const cross = items.map((it, i) => {
    const rs = engines.map((e) => results.compare[e].rows[i]);
    if (rs.some((r) => !r.domSha)) return { id: it.id, allEqual: false, diff: "failed in " + engines.filter((e, j) => !rs[j].domSha).join(",") };
    const allEqual = rs.every((r) => r.domSha === rs[0].domSha);
    const other = rs.find((r) => r.domSha !== rs[0].domSha);
    const canonEqual = rs.every((r) => r.canonSha === rs[0].canonSha);
    return { id: it.id, allEqual, canonEqual, diff: allEqual ? null : (rs[0].domHtml && other.domHtml ? { engines: [engines[0], engines[rs.indexOf(other)]], ...firstDiff(rs[0].domHtml, other.domHtml) } : "large") };
  });
  results.crossEngineDom = { engines, equal: cross.filter((c) => c.allEqual).length, canonEqual: cross.filter((c) => c.canonEqual).length, n: cross.length, samples: cross.filter((c) => !c.allEqual).slice(0, 5) };
  console.log(`\ncross-engine katex.render DOM equal: ${results.crossEngineDom.equal}/${results.crossEngineDom.n}, canonical-tree equal: ${results.crossEngineDom.canonEqual}/${results.crossEngineDom.n}`, JSON.stringify(results.crossEngineDom.samples.slice(0, 2)));
  for (const e of engines) for (const r of results.compare[e].rows) delete r.domHtml;
}
writeFileSync(file, JSON.stringify(results, null, 1) + "\n");
console.log(`\nwrote ${file}`);

// S17: mobile emulation per Playwright engine (02 §4.3 "per-engine mobile emulation is a spike").
// For each engine and each combination of deviceScaleFactor, hasTouch and isMobile at a P6 phone and a
// P6 tablet size: does browser.newContext accept it (exact error if not), what does the page see
// (viewport sizes, DPR, pointer/hover media, touch APIs, visualViewport), how does <meta name=viewport>
// behave (with vs without width=device-width), and do page.tap and touch events work.
// Then the recommended per-engine config (run/common.mjs contextFor) across all seven P6 presets.
// Writes results/s17-emulation.json and .md. Usage: node run/s17.mjs [--engines=chromium,firefox,webkit]
import { startServer } from "../serve.mjs";
import { launch, opt, manifest, contextFor, writeJson, RESULTS } from "./common.mjs";
import { writeFileSync } from "node:fs";
import { join } from "node:path";

const engines = opt("engines", "chromium,firefox,webkit").split(",");
const M = manifest();
const server = await startServer({ quiet: true });
const WITH = `${server.site}checks/small-text/good/`;
const WITHOUT = `${server.site}checks/small-text/bad-no-meta-viewport/`;
const SHIFT = `${server.site}checks/layout-shift/bad/`;       // late banner: native vs approx CLS
const WIDE = `${server.site}checks/horizontal-overflow/bad/`;  // 900 px table: does the orientation swap work?
const T = (p, ms, what) => Promise.race([p, new Promise((_, r) => setTimeout(() => r(new Error(`timeout ${ms} ms: ${what}`)), ms))]);
// Native CLS and the #9 swap under each option set (needs the probe bundle).
async function behaviour(browser, opts) {
  const out = {};
  const ctx = await browser.newContext(opts);
  await ctx.route((u) => !u.href.startsWith(server.origin), (r) => r.abort());
  await ctx.addInitScript({ content: server.bundle });
  try {
    const page = await ctx.newPage();
    await page.goto(SHIFT);
    await page.waitForTimeout(1200);
    const ls = await page.evaluate(() => window.__camillaChecks.metrics().ls);
    out.clsNative = ls.native; out.clsNativeEntries = ls.nativeEntries; out.clsApprox = ls.approx;
    for (const [label, url] of [["narrowPage", SHIFT], ["widePage", WIDE]]) {
      await page.goto(url);
      await page.waitForTimeout(200);
      const w = opts.viewport.width, h = opts.viewport.height;
      const t0 = Date.now();
      try {
        await T(page.setViewportSize({ width: h, height: w }), 8000, "setViewportSize");
        await page.waitForTimeout(200);
        const r = await page.evaluate(() => ({ inner: `${innerWidth}x${innerHeight}`, resizes: window.__camillaChecks.state.resizes.map((x) => `${x.w}x${x.h}`) }));
        out[label] = { ok: true, ms: Date.now() - t0, ...r };
        await T(page.setViewportSize({ width: w, height: h }), 8000, "setViewportSize back");
      } catch (e) { out[label] = { ok: false, error: e.message.slice(0, 80) }; break; }
    }
  } catch (e) { out.error = e.message.split("\n")[0].slice(0, 120); }
  await T(ctx.close(), 8000, "close").catch(() => (out.closeHung = true));
  return out;
}
const SIZES = [M.presets.find((p) => p.name === "common-phone"), M.presets.find((p) => p.name === "tablet-portrait")];

const probe = () => {
  const mm = (q) => matchMedia(q).matches;
  const vv = window.visualViewport;
  return {
    innerWidth, innerHeight, clientWidth: document.documentElement.clientWidth, dpr: devicePixelRatio,
    screen: `${screen.width}x${screen.height}`, vv: vv ? `${Math.round(vv.width)}x${Math.round(vv.height)}@${+vv.scale.toFixed(3)}` : null,
    pointerCoarse: mm("(pointer: coarse)"), pointerFine: mm("(pointer: fine)"), hoverNone: mm("(hover: none)"),
    anyPointerCoarse: mm("(any-pointer: coarse)"), anyHover: mm("(any-hover: hover)"),
    maxTouchPoints: navigator.maxTouchPoints, ontouchstart: "ontouchstart" in window, touchEvent: typeof TouchEvent !== "undefined",
    portrait: mm("(orientation: portrait)"), mobileUA: /Mobile/.test(navigator.userAgent),
    fontSizeP: getComputedStyle(document.querySelector("p")).fontSize,
  };
};
const touchTest = async (page, hasTouch) => {
  await page.evaluate(() => {
    const b = document.createElement("button");
    b.id = "s17"; b.textContent = "tap"; b.style.cssText = "position:fixed;left:20px;top:120px;width:120px;height:60px;z-index:9";
    const ev = (window.__s17ev = []);
    for (const t of ["pointerdown", "touchstart", "touchend", "mousedown", "click"])
      b.addEventListener(t, (e) => ev.push(t + (e.pointerType ? ":" + e.pointerType : "")));
    document.body.appendChild(b);
  });
  const out = {};
  try { await page.tap("#s17", { timeout: 3000 }); out.tap = await page.evaluate(() => window.__s17ev.splice(0).join(" ")); }
  catch (e) { out.tap = "error: " + e.message.split("\n")[0].replace(/^page\.tap: /, "").slice(0, 120); }
  if (hasTouch) {
    try {
      await page.touchscreen.tap(80, 150);
      out.touchscreen = await page.evaluate(() => window.__s17ev.splice(0).join(" "));
    } catch (e) { out.touchscreen = "error: " + e.message.split("\n")[0].slice(0, 120); }
  }
  return out;
};

const results = { playwright: "1.66.0", engines: {}, matrix: [], recommended: [] };
for (const e of engines) {
  const browser = await launch(e);
  results.engines[e] = browser.version();
  console.log(`\n=== ${e} ${browser.version()}`);
  for (const size of SIZES) {
    for (const dsf of [1, size.dpr]) for (const hasTouch of [false, true]) for (const isMobile of [false, true]) {
      const opts = { viewport: { width: size.width, height: size.height }, deviceScaleFactor: dsf, hasTouch, isMobile };
      const row = { engine: e, size: size.name, width: size.width, height: size.height, dsf, hasTouch, isMobile };
      let ctx;
      try { ctx = await browser.newContext(opts); row.accepted = true; }
      catch (err) { row.accepted = false; row.error = err.message.split("\n")[0].slice(0, 160); results.matrix.push(row); console.log(`${size.name} dsf=${dsf} touch=${hasTouch} mobile=${isMobile}: REJECTED ${row.error}`); continue; }
      await ctx.route((u) => !u.href.startsWith(server.origin), (r) => r.abort());
      const page = await ctx.newPage();
      await page.goto(WITH);
      row.withMeta = await page.evaluate(probe);
      Object.assign(row, await touchTest(page, hasTouch));
      await page.goto(WITHOUT);
      row.noMeta = await page.evaluate(probe);
      await ctx.close();
      row.behaviour = await behaviour(browser, opts);
      results.matrix.push(row);
      console.log(`${size.name} dsf=${dsf} touch=${hasTouch} mobile=${isMobile}: inner=${row.withMeta.innerWidth} dpr=${row.withMeta.dpr} coarse=${row.withMeta.pointerCoarse} hoverNone=${row.withMeta.hoverNone} mtp=${row.withMeta.maxTouchPoints} noMeta.inner=${row.noMeta.innerWidth} vv=${row.noMeta.vv} tap=${row.tap.slice(0, 40)} cls=${row.behaviour.clsNative}/${row.behaviour.clsApprox} swap=${JSON.stringify(row.behaviour.narrowPage)} wide=${JSON.stringify(row.behaviour.widePage)}`);
    }
  }
  // Recommended config across the seven P6 presets.
  for (const p of M.presets) {
    const opts = contextFor(e, p);
    const ctx = await browser.newContext(opts);
    await ctx.route((u) => !u.href.startsWith(server.origin), (r) => r.abort());
    const page = await ctx.newPage();
    await page.goto(WITH);
    const w = await page.evaluate(probe);
    await page.goto(WITHOUT);
    const n = await page.evaluate(probe);
    await ctx.close();
    results.recommended.push({ engine: e, preset: p.name, opts: { dsf: opts.deviceScaleFactor, hasTouch: opts.hasTouch, isMobile: !!opts.isMobile }, withMeta: w, noMeta: n });
  }
  await browser.close();
}
await server.close();
writeJson(join(RESULTS, "s17-emulation.json"), results);

// ---- Markdown
const yn = (b) => (b ? "yes" : "no");
let md = `# S17 mobile emulation per Playwright engine\n\nGenerated by \`run/s17.mjs\`. Playwright ${results.playwright}; ${Object.entries(results.engines).map(([k, v]) => `${k} ${v}`).join(", ")}.\n`;
md += `Pages: a fixture with \`<meta name="viewport" content="width=device-width, initial-scale=1">\` ("meta") and the same page without it ("no meta").\n\n`;
md += `## Option matrix (390x844 phone, 768x1024 tablet)\n\n| engine | size | dsf | hasTouch | isMobile | accepted | inner (meta) | dpr | pointer: coarse | hover: none | any-pointer: coarse | maxTouchPoints | ontouchstart | inner (no meta) | visualViewport (no meta) | page.tap | native CLS / approx (late banner) | swap: resize events (narrow page) | swap (900 px table page) |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n`;
for (const r of results.matrix) {
  if (!r.accepted) { md += `| ${r.engine} | ${r.size} | ${r.dsf} | ${yn(r.hasTouch)} | ${yn(r.isMobile)} | **no**: ${r.error.replace(/\|/g, "/")} ||||||||||||||\n`; continue; }
  const bh = r.behaviour || {};
  const sw = (x) => (!x ? "-" : x.ok ? `ok (${x.resizes.join(", ")})` : `**hangs** (${x.error})`);
  const w = r.withMeta, n = r.noMeta;
  md += `| ${r.engine} | ${r.size} | ${r.dsf} | ${yn(r.hasTouch)} | ${yn(r.isMobile)} | yes | ${w.innerWidth}x${w.innerHeight} | ${w.dpr} | ${yn(w.pointerCoarse)} | ${yn(w.hoverNone)} | ${yn(w.anyPointerCoarse)} | ${w.maxTouchPoints} | ${yn(w.ontouchstart)} | ${n.innerWidth}x${n.innerHeight} | ${n.vv} | ${r.tap.startsWith("error") ? "error" : r.tap} | ${bh.clsNative ?? "n/a"} / ${bh.clsApprox} | ${sw(bh.narrowPage)} | ${bh.widePage ? (bh.widePage.ok ? "ok" : "**hangs**") : "-"} |\n`;
}
md += `\n## Recommended config across the P6 presets (run/common.mjs contextFor)\n\n| engine | preset | dsf | hasTouch | isMobile | inner (meta) | dpr | coarse | hover: none | inner (no meta) | visualViewport (no meta) |\n|---|---|---|---|---|---|---|---|---|---|---|\n`;
for (const r of results.recommended) md += `| ${r.engine} | ${r.preset} | ${r.opts.dsf} | ${yn(r.opts.hasTouch)} | ${yn(r.opts.isMobile)} | ${r.withMeta.innerWidth}x${r.withMeta.innerHeight} | ${r.withMeta.dpr} | ${yn(r.withMeta.pointerCoarse)} | ${yn(r.withMeta.hoverNone)} | ${r.noMeta.innerWidth}x${r.noMeta.innerHeight} | ${r.noMeta.vv} |\n`;
md += `\n## Touch events (hasTouch: true), distinct results per engine\n\n| engine | page.tap | touchscreen.tap |\n|---|---|---|\n`;
for (const e of Object.keys(results.engines)) {
  const seen = new Set();
  for (const r of results.matrix.filter((r) => r.engine === e && r.accepted && r.hasTouch)) {
    const k = `${r.tap} | ${r.touchscreen}`;
    if (!seen.has(k)) { seen.add(k); md += `| ${e} | ${r.tap} | ${r.touchscreen} |\n`; }
  }
}
md += `\nWithout hasTouch, page.tap fails in every engine with "The page does not support tap. Use hasTouch context option to enable touch support."\n`;
// Per-engine summary of what isMobile costs (derived from the matrix rows above).
md += `\n## What isMobile changes, per engine (phone size, hasTouch on)\n\n| engine | meta viewport honoured | native CLS on the late-banner page (without / with isMobile) | resize events per swap (without / with) | swap on a page wider than the viewport (with isMobile) |\n|---|---|---|---|---|\n`;
for (const e of Object.keys(results.engines)) {
  const off = results.matrix.find((r) => r.engine === e && r.size === "common-phone" && r.hasTouch && !r.isMobile && r.dsf > 1);
  const on = results.matrix.find((r) => r.engine === e && r.size === "common-phone" && r.hasTouch && r.isMobile && r.dsf > 1);
  if (!off || !on || !on.accepted) continue;
  md += `| ${e} | ${on.noMeta.innerWidth === 980 ? "yes (980 px layout without it)" : "no"} | ${off.behaviour.clsNative ?? "n/a"} / ${on.behaviour.clsNative ?? "n/a"} | ${off.behaviour.narrowPage?.resizes?.length ?? "-"} / ${on.behaviour.narrowPage?.resizes?.length ?? "-"} (${(on.behaviour.narrowPage?.resizes || []).join(", ")}) | ${on.behaviour.widePage?.ok ? "ok" : "hangs (setViewportSize timeout)"} |\n`;
}
md += `\nRecommended harness config (run/common.mjs \`contextFor\`): \`viewport\` and \`deviceScaleFactor\` from P6 in every engine; \`hasTouch: true\` on tablets and phones; \`isMobile\` off in all three engines, with a static lint for a missing \`<meta name="viewport" content="width=device-width">\` (probe 6).\n`;
writeFileSync(join(RESULTS, "s17-emulation.md"), md);
console.log(`\nwrote results/s17-emulation.json and .md`);

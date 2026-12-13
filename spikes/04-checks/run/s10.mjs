// S10: layout-shift and jank approximations for Firefox and WebKit (02 §4.3 CONFLICT note), calibrated
// against Chromium's Layout Instability (session-window CLS) and Long Tasks / Long Animation Frames.
// Runs every calibration page (fixtures/manifest.json "calibration") in Chromium, Firefox and WebKit,
// top level in a Playwright context (CI-style, S17 config), with the probe bundle via addInitScript.
// CLS pages at the P6 laptop and common-phone presets, task pages at laptop. Each measurement --reps
// times (default 5). Writes results/s10-calibration.json and .md.
// Usage: node run/s10.mjs [--engines=chromium,firefox,webkit] [--reps=5] [--only=..]
import { startServer } from "../serve.mjs";
import { launch, opt, manifest, contextFor, writeJson, RESULTS, sleep } from "./common.mjs";
import { writeFileSync } from "node:fs";
import { join } from "node:path";

const engines = opt("engines", "chromium,firefox,webkit").split(",");
const REPS = +opt("reps", 5);
const M = manifest();
const P = Object.fromEntries(M.presets.map((p) => [p.name, p]));
const cal = M.calibration.filter((c) => c.page.includes(opt("only", "")));
const server = await startServer({ quiet: true });

const configs = [];
for (const c of cal) for (const vp of c.kind === "cls" ? ["laptop", "common-phone"] : ["laptop"]) configs.push({ ...c, vp });

const raw = [];
const versions = {};
for (const engine of engines) {
  const browser = await launch(engine);
  versions[engine] = browser.version();
  const t0 = Date.now();
  for (const c of configs) {
    for (let rep = 0; rep < REPS; rep++) {
      const ctx = await browser.newContext(contextFor(engine, P[c.vp]));
      await ctx.route((u) => !u.href.startsWith(server.origin), (r) => r.abort());
      await ctx.addInitScript({ content: server.bundle });
      const page = await ctx.newPage();
      let m = null, err = null;
      try {
        await page.goto(server.site + c.page, { waitUntil: "load", timeout: 20_000 });
        await sleep(c.waitMs);
        if (c.scroll) {
          await page.evaluate(async () => {
            const H = window.__camillaChecks.helpers;
            for (let i = 0; i < 6; i++) { window.scrollBy(0, Math.round(innerHeight * 0.5)); await H.frames(2); await H.sleep(40); }
            await H.sleep(300); window.scrollTo(0, 0); await H.frames(3);
          });
          await sleep(600);
        }
        m = await page.evaluate(() => window.__camillaChecks.metrics({ detail: true }));
      } catch (e) { err = e.message.split("\n")[0].slice(0, 160); }
      await ctx.close();
      raw.push({ engine, page: c.page, kind: c.kind, vp: c.vp, rep, err, m });
    }
    process.stdout.write(`\r[${engine} ${browser.version()}] ${configs.indexOf(c) + 1}/${configs.length} configs   `);
  }
  console.log(`\r[${engine} ${browser.version()}] ${configs.length} configs x ${REPS} reps in ${((Date.now() - t0) / 1000).toFixed(0)} s`);
  await browser.close();
}
await server.close();

// ---- aggregate
const q = (a, f) => { const s = a.filter((x) => x != null).sort((x, y) => x - y); if (!s.length) return null; const i = (s.length - 1) * f; return +(s[Math.floor(i)] + (s[Math.ceil(i)] - s[Math.floor(i)]) * (i - Math.floor(i))).toFixed(3); };
const stat = (a) => ({ med: q(a, 0.5), min: q(a, 0), max: q(a, 1) });
const agg = [];
for (const c of configs) {
  const row = { page: c.page.replace("calibration/", "").replace(/\/$/, ""), kind: c.kind, vp: c.vp, target: c.target, note: c.note, engines: {} };
  for (const e of engines) {
    const rs = raw.filter((r) => r.engine === e && r.page === c.page && r.vp === c.vp && r.m);
    row.engines[e] = {
      n: rs.length, errors: raw.filter((r) => r.engine === e && r.page === c.page && r.vp === c.vp && r.err).length,
      clsApprox: stat(rs.map((r) => r.m.ls.approx)), clsNative: stat(rs.map((r) => r.m.ls.native)),
      longtask: stat(rs.map((r) => r.m.jank.longtaskMax)), loaf: stat(rs.map((r) => r.m.jank.loafMax)), loafBlocking: stat(rs.map((r) => r.m.jank.loafBlockingMax)),
      rafMaxGap: stat(rs.map((r) => r.m.jank.maxGap)), timerMaxGap: stat(rs.map((r) => r.m.jank.timerMaxGap)),
      tbtApprox: stat(rs.map((r) => r.m.jank.tbtApprox)), medianFrame: stat(rs.map((r) => r.m.jank.medianInterval)),
    };
  }
  // Chromium truth (median of reps): native CLS; longest long task.
  const ch = row.engines.chromium;
  row.truth = ch ? (c.kind === "cls" ? ch.clsNative.med : ch.longtask.med) : null;
  row.truthFail = row.truth == null ? null : c.kind === "cls" ? row.truth > 0.1 : row.truth > 50;
  agg.push(row);
}

// Threshold search: per engine, the approx threshold whose pass/fail best matches Chromium's truth
// (per rep), ties broken towards the nominal limit (0.1 / 50 ms).
function best(kind, engine, metric, grid, nominal) {
  const samples = [];
  for (const row of agg.filter((r) => r.kind === kind && r.truthFail != null)) {
    for (const r of raw.filter((x) => x.engine === engine && x.m && x.page.includes(row.page + "/") && x.vp === row.vp)) samples.push({ v: metric(r.m), t: row.truthFail });
  }
  let top = null;
  for (const th of grid) {
    const ok = samples.filter((s) => s.v != null && (s.v > th) === s.t).length;
    const fp = samples.filter((s) => s.v > th && !s.t).length, fn = samples.filter((s) => !(s.v > th) && s.t).length;
    if (!top || ok > top.ok || (ok === top.ok && Math.abs(th - nominal) < Math.abs(top.th - nominal))) top = { th: +th.toFixed(3), ok, n: samples.length, fp, fn };
  }
  // the range of thresholds that reach the same score
  const eq = grid.filter((th) => samples.filter((s) => s.v != null && (s.v > th) === s.t).length === top.ok);
  top.range = [+Math.min(...eq).toFixed(3), +Math.max(...eq).toFixed(3)];
  const atNominal = samples.filter((s) => s.v != null && (s.v > nominal) === s.t).length;
  top.atNominal = { ok: atNominal, fp: samples.filter((s) => s.v > nominal && !s.t).length, fn: samples.filter((s) => !(s.v > nominal) && s.t).length };
  return top;
}
const clsGrid = Array.from({ length: 121 }, (_, i) => 0.01 + i * 0.0025);
const msGrid = Array.from({ length: 111 }, (_, i) => 30 + i);
const thresholds = {};
for (const e of engines) {
  thresholds[e] = {
    clsApprox: best("cls", e, (m) => m.ls.approx, clsGrid, 0.1),
    rafGap: best("task", e, (m) => m.jank.maxGap, msGrid, 50),
    timerGap: best("task", e, (m) => m.jank.timerMaxGap, msGrid, 60),
  };
}
writeJson(join(RESULTS, "s10-calibration.json"), { versions, reps: REPS, thresholds, agg, raw: raw.map((r) => ({ engine: r.engine, page: r.page, vp: r.vp, rep: r.rep, err: r.err,
  clsApprox: r.m?.ls.approx, clsNative: r.m?.ls.native, longtask: r.m?.jank.longtaskMax, loaf: r.m?.jank.loafMax, rafMaxGap: r.m?.jank.maxGap, timerMaxGap: r.m?.jank.timerMaxGap, medianFrame: r.m?.jank.medianInterval, shifts: r.m?.ls.shiftList?.slice(0, 6), native: r.m?.ls.nativeList?.slice(0, 6) })) });

// ---- Markdown
const f3 = (s) => (s && s.med != null ? (s.min === s.max ? `${s.med}` : `${s.med} (${s.min}–${s.max})`) : "n/a");
let md = `# S10 calibration: layout-shift and jank approximations\n\nGenerated by \`run/s10.mjs\`. ${Object.entries(versions).map(([k, v]) => `${k} ${v}`).join(", ")}; ${REPS} reps each; values are median (min–max). Top-level pages in Playwright contexts (S17 config). Truth = Chromium native (Layout Instability session windows; Long Tasks).\n\n`;
md += `## Layout shift (CLS)\n\n| page | viewport | target | Chromium native (truth) | Chromium approx | Firefox approx | WebKit approx |\n|---|---|---|---|---|---|---|\n`;
for (const r of agg.filter((r) => r.kind === "cls")) md += `| ${r.page} | ${r.vp} | ${r.target ?? "-"} | ${f3(r.engines.chromium?.clsNative)} | ${f3(r.engines.chromium?.clsApprox)} | ${f3(r.engines.firefox?.clsApprox)} | ${f3(r.engines.webkit?.clsApprox)} |\n`;
md += `\n## Jank (longest task / gap, ms)\n\n| page | target ms | Chromium longtask (truth) | Chromium LoAF | Chromium rAF gap | Firefox rAF gap | WebKit rAF gap | Chromium timer gap | Firefox timer gap | WebKit timer gap | median frame ms (C/F/W) |\n|---|---|---|---|---|---|---|---|---|---|---|\n`;
for (const r of agg.filter((r) => r.kind === "task")) md += `| ${r.page} | ${r.target} | ${f3(r.engines.chromium?.longtask)} | ${f3(r.engines.chromium?.loaf)} | ${f3(r.engines.chromium?.rafMaxGap)} | ${f3(r.engines.firefox?.rafMaxGap)} | ${f3(r.engines.webkit?.rafMaxGap)} | ${f3(r.engines.chromium?.timerMaxGap)} | ${f3(r.engines.firefox?.timerMaxGap)} | ${f3(r.engines.webkit?.timerMaxGap)} | ${["chromium", "firefox", "webkit"].map((e) => r.engines[e]?.medianFrame.med ?? "-").join("/")} |\n`;
md += `\n## Error bands (approx minus Chromium truth, per rep, CLS pages with a nonzero truth)\n\n| engine | CLS approx − truth: median | min | max | approx/truth median |\n|---|---|---|---|---|\n`;
for (const e of engines) {
  const d = [], ratio = [];
  for (const row of agg.filter((r) => r.kind === "cls" && r.truth > 0)) for (const r of raw.filter((x) => x.engine === e && x.m && x.page.includes(row.page + "/") && x.vp === row.vp)) { d.push(r.m.ls.approx - row.truth); ratio.push(r.m.ls.approx / row.truth); }
  md += `| ${e} | ${q(d, 0.5)} | ${q(d, 0)} | ${q(d, 1)} | ${q(ratio, 0.5)} |\n`;
}
md += `\n| engine | rAF gap − task ms: median | min | max | timer gap − task ms: median | min | max |\n|---|---|---|---|---|---|---|\n`;
for (const e of engines) {
  const d = [], t = [];
  for (const row of agg.filter((r) => r.kind === "task" && r.target >= 30)) for (const r of raw.filter((x) => x.engine === e && x.m && x.page.includes(row.page + "/"))) { d.push(r.m.jank.maxGap - row.target); t.push(r.m.jank.timerMaxGap - row.target); }
  md += `| ${e} | ${q(d, 0.5)} | ${q(d, 0)} | ${q(d, 1)} | ${q(t, 0.5)} | ${q(t, 0)} | ${q(t, 1)} |\n`;
}
md += `\n## Proposed "approx." thresholds (best match with Chromium's pass/fail at CLS 0.1 and tasks > 50 ms, per rep)\n\n| engine | CLS approx > | agree | equal-score range | at 0.1: FP/FN | rAF gap > (ms) | agree | range | at 50: FP/FN | timer gap > (ms) | agree | range | at 60: FP/FN |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|\n`;
for (const e of engines) {
  const t = thresholds[e];
  md += `| ${e} | ${t.clsApprox.th} | ${t.clsApprox.ok}/${t.clsApprox.n} | ${t.clsApprox.range.join("–")} | ${t.clsApprox.atNominal.fp}/${t.clsApprox.atNominal.fn} | ${t.rafGap.th} | ${t.rafGap.ok}/${t.rafGap.n} | ${t.rafGap.range.join("–")} | ${t.rafGap.atNominal.fp}/${t.rafGap.atNominal.fn} | ${t.timerGap.th} | ${t.timerGap.ok}/${t.timerGap.n} | ${t.timerGap.range.join("–")} | ${t.timerGap.atNominal.fp}/${t.timerGap.atNominal.fn} |\n`;
}
md += `\nPages: ${agg.map((r) => `\`${r.page}\` ${r.note}`).filter((v, i, a) => a.indexOf(v) === i).join("; ")}.\n`;
writeFileSync(join(RESULTS, "s10-calibration.md"), md);
console.log("wrote results/s10-calibration.json and .md");

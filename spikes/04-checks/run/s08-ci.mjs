// S08 mode (b) "CI": Playwright contexts with the full P6 viewports (viewport, deviceScaleFactor, and
// hasTouch + isMobile on tablets and phones, per S17), the probe bundle via addInitScript (02 §4.1),
// and the Playwright-side signals for DEC-12 #12 (requestfailed, HTTP >= 400, console errors, pageerror,
// blocked off-origin requests). Sequence per 02 §4.3: load, fonts ready, scripted scroll, measure; then
// the orientation swap and back for #9. No retries (02's 2-of-3 rule is out of scope here).
// Writes out/s08-ci-<engine>.json. Usage: node run/s08-ci.mjs [--engines=..] [--only=..] [--presets=..] [--concurrency=4]
import { startServer } from "../serve.mjs";
import { launch, opt, manifest, contextFor, pool, writeJson, OUT, withTimeout } from "./common.mjs";
import { join } from "node:path";

const engines = opt("engines", "chromium,firefox,webkit").split(",");
const conc = +opt("concurrency", 4);
const serial = opt("serial", "layout-shift,jank").split(",").filter(Boolean);
const M = manifest();
const presets = M.presets.filter((p) => !opt("presets") || opt("presets").split(",").includes(p.name));
const pages = M.pages.filter((p) => p.page.includes(opt("only", "")));
const server = await startServer({ quiet: true });
const short = (u) => String(u).replace(server.origin, "").replace(server.offOrigin, "<off-origin>").slice(0, 120);

async function runOne(browser, engine, p, pr) {
  const rec = { page: p.page, preset: pr.name, width: pr.width, height: pr.height, pw: [] };
  const t0 = Date.now();
  const ctx = await browser.newContext(contextFor(engine, pr));
  try {
    // 02 §4.2: requests to other origins are aborted and recorded.
    await ctx.route((u) => !u.href.startsWith(server.origin), (r) => { rec.pw.push({ kind: "blocked-off-origin", url: short(r.request().url()) }); return r.abort("blockedbyclient"); });
    await ctx.addInitScript({ content: server.bundle });
    const page = await ctx.newPage();
    page.on("requestfailed", (r) => rec.pw.push({ kind: "requestfailed", url: short(r.url()), error: (r.failure() || {}).errorText }));
    page.on("response", (r) => { if (r.status() >= 400) rec.pw.push({ kind: "http", status: r.status(), url: short(r.url()) }); });
    page.on("console", (m) => { if (m.type() === "error") rec.pw.push({ kind: "console", text: m.text().slice(0, 160) }); });
    page.on("pageerror", (e) => rec.pw.push({ kind: "pageerror", message: String(e.message).slice(0, 160) }));
    await page.goto(server.site + p.page, { waitUntil: "load", timeout: 20_000 });
    const run = (o) => withTimeout(page.evaluate((o) => window.__camillaChecks.run(o), o), 30_000, `${o.phase} ${p.page} ${pr.name}`);
    const base = { mode: "ci", preset: pr };
    rec.initial = await run({ ...base, phase: "initial" });
    await page.evaluate(() => window.__camillaChecks.markSwap());
    await page.setViewportSize({ width: pr.height, height: pr.width });
    rec.swapped = await run({ ...base, phase: "swapped", expect: { width: pr.height, height: pr.width } });
    await page.setViewportSize({ width: pr.width, height: pr.height });
    rec.restored = await run({ ...base, phase: "restored", expect: { width: pr.width, height: pr.height } });
    rec.metrics = await page.evaluate(() => window.__camillaChecks.metrics());
  } catch (e) { rec.error = e.message.split("\n")[0].slice(0, 200); }
  await ctx.close();
  rec.ms = Date.now() - t0;
  return rec;
}

for (const engine of engines) {
  const t0 = Date.now();
  const browser = await launch(engine);
  const jobs = [];
  for (const p of pages) for (const pr of presets) jobs.push({ p, pr });
  const runs = new Array(jobs.length);
  let done = 0;
  const step = async ({ p, pr }, i) => {
    runs[i] = await runOne(browser, engine, p, pr);
    if (++done % 20 === 0 || done === jobs.length) process.stdout.write(`\r[${engine} ${browser.version()}] ${done}/${jobs.length}   `);
  };
  const par = jobs.map((j, i) => [j, i]).filter(([j]) => !serial.includes(j.p.criterion));
  const ser = jobs.map((j, i) => [j, i]).filter(([j]) => serial.includes(j.p.criterion));
  await pool(par, conc, ([j, i]) => step(j, i));
  for (const [j, i] of ser) await step(j, i);
  const result = { kind: "s08-ci", name: engine, engine, version: browser.version(), concurrency: conc, serial, durationMs: Date.now() - t0, runs };
  writeJson(join(OUT, `s08-ci-${engine}.json`), result);
  console.log(`\r[${engine} ${browser.version()}] ${jobs.length} jobs in ${((Date.now() - t0) / 1000).toFixed(0)} s, ${runs.filter((r) => r.error).length} errors -> out/s08-ci-${engine}.json`);
  await browser.close();
}
await server.close();

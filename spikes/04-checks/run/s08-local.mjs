// S08 mode (a) automated: opens the harness page (harness/local.js) in each engine's normal desktop
// context (DPR 1, no touch, no mobile emulation) and waits until it has posted its results to
// out/s08-local-pw-<engine>.json. The same page is what a human opens in real Chrome, Firefox and Safari.
// Usage: node run/s08-local.mjs [--engines=chromium,firefox,webkit] [--chrome] [--hide=covered] [--route=inject|xo|fix]
//        [--only=..] [--presets=..] [--env=0] [--concurrency=3] [--serial=layout-shift,jank] [--name=label] [--headed]
import { startServer } from "../serve.mjs";
import { launch, opt, flag, sleep } from "./common.mjs";

const engines = flag("chrome") ? ["chrome"] : opt("engines", "chromium,firefox,webkit").split(",");
const server = await startServer({ quiet: true });
const qs = new URLSearchParams();
for (const k of ["hide", "only", "presets", "env", "concurrency", "route", "serial"]) if (opt(k)) qs.set(k, opt(k));
for (const e of engines) {
  const t0 = Date.now();
  const browser = await launch(e);
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
  // Pages may reach only the two loopback listeners (no network).
  await ctx.route((u) => !u.href.startsWith(server.origin) && !u.href.startsWith(server.offOrigin), (r) => r.abort());
  const page = await ctx.newPage();
  // Firefox and WebKit also report the fixture frames' own errors here; only count them.
  let pageErrors = 0;
  page.on("pageerror", () => pageErrors++);
  const name = opt("name") || `pw-${e}${opt("route") && opt("route") !== "inject" ? "-" + opt("route") : ""}`;
  qs.set("name", name);
  await page.goto(`${server.harness}?${qs}`);
  let last = "";
  for (;;) {
    const h = await page.evaluate(() => window.__harness || {}).catch(() => ({}));
    if (h.progress && h.progress !== last && /0\/|5\/|0$/.test(h.progress.split("/")[0].slice(-1) + "/")) { last = h.progress; process.stdout.write(`\r[${e} ${browser.version()}] ${h.progress}   `); }
    if (h.done) { console.log(`\r[${e} ${browser.version()}] ${h.progress} done in ${((Date.now() - t0) / 1000).toFixed(0)} s -> ${h.file || h.failed}${h.errors ? `, ${h.errors} errors` : ""}, ${pageErrors} page errors seen by Playwright`); break; }
    await sleep(1000);
  }
  if (flag("print-env")) console.log(await page.locator("#status").textContent());
  await browser.close();
}
await server.close();

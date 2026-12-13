// Shared helpers for the spike runners (S08, S10, S17).
import { chromium, firefox, webkit } from "playwright";
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

export const here = join(dirname(fileURLToPath(import.meta.url)), "..");
export const OUT = join(here, "out");
export const RESULTS = join(here, "results");
mkdirSync(OUT, { recursive: true });
mkdirSync(RESULTS, { recursive: true });
export const manifest = () => JSON.parse(readFileSync(join(here, "fixtures/manifest.json"), "utf8"));
export const args = process.argv.slice(2);
export const opt = (k, d) => { const a = args.find((x) => x.startsWith(`--${k}=`)); return a ? a.slice(k.length + 3) : d; };
export const flag = (k) => args.includes(`--${k}`);
export const ENGINES = { chromium, firefox, webkit, chrome: chromium };
export async function launch(name, extra = {}) {
  const type = ENGINES[name];
  return type.launch({ headless: !flag("headed"), ...(name === "chrome" ? { channel: "chrome" } : {}), ...extra });
}
export const withTimeout = (p, ms, what) => Promise.race([p, new Promise((_, rej) => setTimeout(() => rej(new Error(`timeout ${ms} ms: ${what}`)), ms))]);
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const writeJson = (file, data) => writeFileSync(file, JSON.stringify(data, null, 1) + "\n");
// Context options per P6 preset, as recommended by S17 (results/s17-emulation.md): viewport and
// deviceScaleFactor everywhere, hasTouch on tablets and phones, and no isMobile. Playwright 1.66 accepts
// isMobile in all three engines (it makes them honour <meta name=viewport>), but with it Chromium reports
// no Layout Instability entries (criterion 1's CI method), Firefox's setViewportSize hangs on pages wider
// than the viewport (criterion 4 pages, the #9 swap), and Chromium/WebKit fire an extra resize event
// with the old size on each swap. The missing meta viewport is caught by a static lint instead (#6).
export function contextFor(engine, preset, { isMobile = false } = {}) {
  const touch = preset.class !== "laptop";
  const o = { viewport: { width: preset.width, height: preset.height }, deviceScaleFactor: preset.dpr, hasTouch: touch };
  if (touch && isMobile) o.isMobile = true;
  return o;
}
// Run `fn` over items with at most `n` in flight.
export async function pool(items, n, fn) {
  let next = 0;
  await Promise.all(Array.from({ length: Math.min(n, items.length) }, async () => { while (next < items.length) { const i = next++; await fn(items[i], i); } }));
}

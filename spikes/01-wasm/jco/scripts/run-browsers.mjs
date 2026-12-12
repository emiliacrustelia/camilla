// Stages the page, glue and corpus into out/web, serves them on loopback and
// runs the probe in Chromium, Firefox and WebKit via Playwright.
// Writes out/results/<browser>/NNN.<fn>.html, float-probe.json, meta.json.
import { chromium, firefox, webkit } from 'playwright';
import { copyFileSync, mkdirSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { serve } from './serve.mjs';

const files = readFileSync('out/corpus.txt', 'utf8').split('\n').filter(Boolean);
rmSync('out/web/corpus', { recursive: true, force: true });
mkdirSync('out/web/corpus', { recursive: true });
const manifest = files.map((path, index) => {
  const staged = `${String(index).padStart(3, '0')}.md`;
  copyFileSync(path, join('out/web/corpus', staged));
  return { index, path, staged };
});
writeFileSync('out/web/corpus/manifest.json', JSON.stringify(manifest));
copyFileSync('web/index.html', 'out/web/index.html');
copyFileSync('web/main.js', 'out/web/main.js');

const server = await serve('out/web');
const { port } = server.address();
const base = `http://127.0.0.1:${port}/`;
console.log(`serving out/web on ${base}`);

const only = process.argv[2];
for (const type of [chromium, firefox, webkit]) {
  if (only && type.name() !== only) continue;
  const browser = await type.launch({ headless: true });
  const page = await browser.newPage();
  const external = [];
  page.on('request', (r) => { if (!r.url().startsWith(base)) external.push(r.url()); });
  page.on('pageerror', (e) => console.error(type.name(), 'pageerror', e.message));
  await page.goto(base);
  await page.waitForFunction(() => document.getElementById('status')?.textContent === 'ready');
  const out = await page.evaluate(() => window.s05run());
  const dir = join('out/results', type.name());
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  for (const r of out.results) {
    writeFileSync(join(dir, `${String(r.index).padStart(3, '0')}.${r.fn}.html`), Buffer.from(r.html, 'utf8'));
  }
  writeFileSync(join(dir, 'float-probe.json'), JSON.stringify(out.floats, null, 2));
  const meta = {
    browser: type.name(), version: browser.version(), userAgent: out.userAgent,
    coreSha: out.coreSha, elapsedMs: out.elapsedMs, externalRequests: external,
    inBrowserSha: out.results.map(({ index, fn, sha256, len }) => ({ index, fn, sha256, len })),
  };
  writeFileSync(join(dir, 'meta.json'), JSON.stringify(meta, null, 2));
  console.log(`${type.name()} ${browser.version()}: ${out.results.length} outputs in ${out.elapsedMs.toFixed(1)} ms; core sha256 ${out.coreSha}; external requests: ${external.length}`);
  await browser.close();
}
server.close();

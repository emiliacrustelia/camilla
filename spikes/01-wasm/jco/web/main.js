// S05 browser side: runs the jco-transpiled (sync instantiation, no WASI)
// probe component over the staged corpus. Exposes window.s05run() for
// Playwright. Everything is served from a loopback static server; no CDN.
import { instantiate } from './glue/probe.js';

const hex = (buf) => [...new Uint8Array(buf)].map((b) => b.toString(16).padStart(2, '0')).join('');
const sha256 = async (bytes) => hex(await crypto.subtle.digest('SHA-256', bytes));

window.s05run = async () => {
  const coreBytes = await (await fetch('./glue/probe.core.wasm')).arrayBuffer();
  const coreSha = await sha256(coreBytes);
  const core = await WebAssembly.compile(coreBytes);
  const make = () => instantiate(() => core, {}); // no imports
  const manifest = await (await fetch('./corpus/manifest.json')).json();
  // ignoreBOM keeps a leading U+FEFF, as Rust's read_to_string does.
  const dec = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });
  const enc = new TextEncoder();
  const results = [];
  const t0 = performance.now();
  for (const entry of manifest) {
    const srcBytes = await (await fetch(`./corpus/${entry.staged}`)).arrayBuffer();
    const src = dec.decode(srcBytes);
    for (const fn of ['pulldown', 'comrak']) {
      const inst = make(); // fresh instance per call, as in the wasmtime runner
      const html = fn === 'pulldown' ? inst.renderPulldown(src) : inst.renderComrak(src);
      const bytes = enc.encode(html);
      results.push({ index: entry.index, fn, sha256: await sha256(bytes), len: bytes.length, html });
    }
  }
  const elapsedMs = performance.now() - t0;
  const inst = make();
  const names = inst.floatProbeNames();
  const floats = {};
  for (const seed of [0, 7]) {
    const v = inst.floatProbe(seed);
    floats[`seed${seed}`] = names.map((n, j) => [n, v[j].toString(16).padStart(16, '0')]);
  }
  document.getElementById('status').textContent = 'done';
  return { coreSha, results, floats, elapsedMs, userAgent: navigator.userAgent };
};
document.getElementById('status').textContent = 'ready';

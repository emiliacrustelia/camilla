// Hashes every engine's output bytes with the same code (node:crypto SHA-256)
// and compares them against wasmtime-canon (the reference). Also checks that
// each browser's in-page SHA-256 matches the bytes written here, and diffs
// the float probe across engines. Prints Markdown tables; writes out/report.json.
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const sha = (b) => createHash('sha256').update(b).digest('hex');
const files = readFileSync('out/corpus.txt', 'utf8').split('\n').filter(Boolean);
const REF = 'wasmtime-canon';
const engines = ['wasmtime-canon', 'wasmtime-default', 'wasmtime-nan-only', 'wasmtime-rsd-only', 'chromium', 'firefox', 'webkit']
  .filter((e) => existsSync(join('out/results', e)));
const browsers = engines.filter((e) => !e.startsWith('wasmtime'));

const report = { wasm: {}, rows: [], mismatches: [], inPageShaMismatch: [], floats: {} };
report.wasm.component = sha(readFileSync('out/probe.wasm'));
report.wasm.core = sha(readFileSync('out/web/glue/probe.core.wasm'));

console.log(`component sha256 ${report.wasm.component}`);
console.log(`core module sha256 ${report.wasm.core}\n`);
console.log(`| # | Input | Bytes in | Parser | Bytes out | SHA-256 (${REF}, first 16) | ${engines.filter((e) => e !== REF).join(' | ')} |`);
console.log(`|---|---|--:|---|--:|---|${engines.filter((e) => e !== REF).map(() => ':-:').join('|')}|`);
for (let i = 0; i < files.length; i++) {
  const inBytes = readFileSync(files[i]).length;
  for (const fn of ['pulldown', 'comrak']) {
    const name = `${String(i).padStart(3, '0')}.${fn}.html`;
    const ref = readFileSync(join('out/results', REF, name));
    const refSha = sha(ref);
    const cells = [];
    for (const e of engines.filter((x) => x !== REF)) {
      const s = sha(readFileSync(join('out/results', e, name)));
      cells.push(s === refSha ? 'match' : 'DIFF');
      if (s !== refSha) report.mismatches.push({ input: files[i], fn, engine: e });
    }
    report.rows.push({ index: i, input: files[i], fn, inBytes, outBytes: ref.length, sha256: refSha, cells });
    console.log(`| ${i} | ${files[i].replace('../../../', '')} | ${inBytes} | ${fn} | ${ref.length} | \`${refSha.slice(0, 16)}\` | ${cells.join(' | ')} |`);
  }
}
for (const b of browsers) {
  const meta = JSON.parse(readFileSync(join('out/results', b, 'meta.json'), 'utf8'));
  for (const r of meta.inBrowserSha) {
    const onDisk = sha(readFileSync(join('out/results', b, `${String(r.index).padStart(3, '0')}.${r.fn}.html`)));
    if (onDisk !== r.sha256) report.inPageShaMismatch.push({ browser: b, ...r });
  }
  if (meta.coreSha !== report.wasm.core) report.inPageShaMismatch.push({ browser: b, core: meta.coreSha });
}
console.log(`\noutput mismatches vs ${REF}: ${report.mismatches.length}`);
console.log(`in-page SHA-256 vs written bytes mismatches: ${report.inPageShaMismatch.length}`);

// Float probe: one row per probe whose value differs between any engines.
const fp = Object.fromEntries(engines.map((e) => [e, JSON.parse(readFileSync(join('out/results', e, 'float-probe.json'), 'utf8'))]));
for (const seed of ['seed0', 'seed7']) {
  const n = fp[REF][seed].length;
  console.log(`\nfloat-probe ${seed}: rows that differ between engines`);
  console.log(`| Probe | ${engines.join(' | ')} |\n|---|${engines.map(() => '---').join('|')}|`);
  let diffs = 0;
  for (let j = 0; j < n; j++) {
    const vals = engines.map((e) => fp[e][seed][j][1]);
    if (new Set(vals).size > 1) {
      diffs++;
      console.log(`| ${fp[REF][seed][j][0]} | ${vals.map((v) => `\`${v}\``).join(' | ')} |`);
    }
  }
  console.log(`(${diffs} of ${n} probes differ)`);
  report.floats[seed] = Object.fromEntries(engines.map((e) => [e, fp[e][seed]]));
}
writeFileSync('out/report.json', JSON.stringify(report, null, 2));

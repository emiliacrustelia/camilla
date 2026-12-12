// Deterministic generator for the large S05 stress inputs (no randomness).
// Writes corpus/generated/*.md. Run: node scripts/gen-corpus.mjs
import { mkdirSync, writeFileSync, readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';

const out = 'corpus/generated';
mkdirSync(out, { recursive: true });

// 1. Long document (~2 MiB): every hand-written stress file and the
//    annotation examples, repeated with numbered sections.
const parts = [];
const sources = [
  ...readdirSync('corpus').filter((f) => f.endsWith('.md')).sort().map((f) => join('corpus', f)),
  ...readdirSync('../../../planning/design/annotation_ref/examples').filter((f) => f.endsWith('.md')).sort()
    .map((f) => join('../../../planning/design/annotation_ref/examples', f)),
];
const texts = sources.map((p) => readFileSync(p, 'utf8'));
let n = 0;
while (parts.join('').length < 2 * 1024 * 1024) {
  const t = texts[n % texts.length];
  parts.push(`\n\n## Section ${n} ${'é✓日'.repeat(n % 5)}\n\n${t}\n\n[^s${n}]: footnote ${n}\n\nRef[^s${n}].\n`);
  n++;
}
writeFileSync(join(out, 'long-2mib.md'), parts.join(''));

// 2. Big table: 3000 rows x 6 columns with mixed alignment and unicode.
let tbl = '| # | name | ü | 日本 | `code` | ~~x~~ |\n|--:|:--|:-:|---|---|---|\n';
for (let i = 0; i < 3000; i++) tbl += `| ${i} | row ${i} *em* | ${'ü'.repeat(i % 7)} | ${'日'.repeat(i % 4)} | \`${i * 7}\` | ~~${i % 3}~~ |\n`;
writeFileSync(join(out, 'table-3000.md'), tbl);

// 3. Deeply nested lists (200 levels) and a wide list (20000 items).
let deep = '';
for (let i = 0; i < 200; i++) deep += `${'  '.repeat(i)}- level ${i} [${i % 2 ? 'x' : ' '}] item\n`;
writeFileSync(join(out, 'nested-200.md'), deep);
let wide = '';
for (let i = 0; i < 20000; i++) wide += i % 3 === 0 ? `${i + 1}. ordered ${i}\n` : `- [${i % 2 ? 'x' : ' '}] task ${i} **b**\n`;
writeFileSync(join(out, 'list-20000.md'), wide);

// 4. Deep block quotes (300) and nested emphasis runs.
writeFileSync(join(out, 'quote-300.md'), '> '.repeat(300) + 'deep\n\n' + '*a '.repeat(3000) + '\n\n' + '**b '.repeat(3000) + '\n');

// 5. Every BMP scalar value except surrogates, 64 per line, plus a sample of astral planes.
let cps = '';
for (let c = 0x20; c <= 0xFFFF; c++) {
  if (c >= 0xD800 && c <= 0xDFFF) continue;
  cps += String.fromCodePoint(c);
  if (c % 64 === 63) cps += '\n\n';
}
for (let c = 0x10000; c <= 0x10FFFF; c += 0x101) cps += String.fromCodePoint(c);
writeFileSync(join(out, 'all-bmp.md'), cps + '\n');

console.log('generated', readdirSync(out).sort().join(' '));

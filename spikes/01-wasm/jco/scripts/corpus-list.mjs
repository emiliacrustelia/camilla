// Writes out/corpus.txt: every annotation example, every hand-written stress
// file, the generated stress files and the planning design docs (real long
// documents, read-only). Paths are relative to spikes/01-wasm/jco.
import { mkdirSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
const dirs = [
  '../../../planning/design/annotation_ref/examples',
  'corpus',
  'corpus/generated',
  '../../../planning/design',
];
const files = dirs.flatMap((d) => readdirSync(d).filter((f) => f.endsWith('.md')).sort().map((f) => join(d, f)));
mkdirSync('out', { recursive: true });
writeFileSync('out/corpus.txt', files.join('\n') + '\n');
console.log(`${files.length} corpus files -> out/corpus.txt`);

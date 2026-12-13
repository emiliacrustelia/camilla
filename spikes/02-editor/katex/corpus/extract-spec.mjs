// S11: extract every formula from the annotation spec's cases and examples (spec §1.8, §3.5).
// Uses the oracle's own tokenizer: `annref.py render` emits `.math` elements holding the TeX
// (HTML-escaped, without delimiters). Invalid cases are retried with their L2 markers removed,
// so formulas from e01/e02/e20/e25 are still collected.
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const ref = join(here, "../../../../planning/design/annotation_ref");
const tmp = mkdtempSync(join(tmpdir(), "s11-"));

const unescape = (s) =>
  s.replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"').replace(/&#x27;/g, "'").replace(/&#39;/g, "'").replace(/&amp;/g, "&");

function render(source) {
  const f = join(tmp, "entry.md");
  writeFileSync(f, source);
  try {
    return execFileSync("python3", ["-I", join(ref, "annref.py"), "render", f], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
  } catch {
    return null;
  }
}

// Remove L2 markers `[]{...}` and the notes part, which then has nothing to attach to.
const stripMarkers = (s) => s.replace(/\[\]\{[^}]*\}/g, "").replace(/::: notes\n[\s\S]*?\n:::\n/, "");

const sources = [];
for (const name of readdirSync(join(ref, "cases")).sort()) {
  const text = readFileSync(join(ref, "cases", name), "utf8");
  const m = text.match(/^----- source\n([\s\S]*?)(?=^----- )/m);
  if (m) sources.push({ origin: `cases/${name}`, source: m[1] });
}
for (const name of readdirSync(join(ref, "examples")).sort())
  sources.push({ origin: `examples/${name}`, source: readFileSync(join(ref, "examples", name), "utf8") });

const seen = new Map();
const log = [];
for (const { origin, source } of sources) {
  if (!source.includes("$")) continue;
  let html = render(source), how = "as is";
  if (html === null) { html = render(stripMarkers(source)); how = "markers stripped"; }
  if (html === null) { log.push({ origin, how: "not renderable, skipped" }); continue; }
  let n = 0;
  for (const m of html.matchAll(/class="math math-(inline|display)">([^<]*)</g)) {
    const tex = unescape(m[2]);
    const key = `${m[1]}\u0000${tex}`;
    n++;
    if (seen.has(key)) seen.get(key).origins.push(origin);
    else seen.set(key, { mode: m[1], tex, origins: [origin] });
  }
  log.push({ origin, how, formulas: n });
}
rmSync(tmp, { recursive: true, force: true });

const items = [...seen.values()].map((x, i) => ({ id: `s${String(i + 1).padStart(2, "0")}`, ...x }));
writeFileSync(join(here, "spec.json"), JSON.stringify({ generatedFrom: "planning/design/annotation_ref (annref.py render)", log, items }, null, 2) + "\n");
console.log(`spec corpus: ${items.length} distinct formulas from ${log.filter((l) => l.formulas).length} sources`);
for (const l of log) console.log(`  ${l.origin}: ${l.how}${l.formulas !== undefined ? `, ${l.formulas} formulas` : ""}`);

// Runs the annotation oracle (planning/design/annotation_ref/annref.py check) for a fixture.
// "case:<name>" writes the case's entry text to a temp file; "source:<file>" uses e2e/sources.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, "../../..");
const ref = join(repo, "planning/design/annotation_ref");
const scratch = mkdtempSync(join(process.env.S03_TMP || tmpdir(), "s03-oracle-"));

export function entryFile(oracle) {
  const [kind, name] = oracle.split(":");
  if (kind === "source") return join(here, "sources", name);
  const text = readFileSync(join(ref, "cases", name + ".case"), "utf8");
  const m = text.match(/^source-file:\s*(\S+)/m);
  if (m) return resolve(join(ref, "cases"), m[1]);
  const src = text.split(/^----- source\n/m)[1].split(/^----- expect\n/m)[0];
  const f = join(scratch, name + ".md");
  writeFileSync(f, src);
  return f;
}

export function oracle(oracleRef) {
  const file = entryFile(oracleRef);
  const out = execFileSync("python3", ["-I", "-B", join(ref, "annref.py"), "check", file], { encoding: "utf8" });
  const j = JSON.parse(out);
  return { file, segments: j.segments, focus: j.focus };
}

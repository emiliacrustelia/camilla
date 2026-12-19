// The Node half of the jco determinism smoke (01 §3.6 item 4c; DEC-10,
// DEC-16, DEC-22; phase 15 task 9): reads the determinism corpus
// (tests/determinism/), builds each step's arguments, and writes the
// output. It ports crates/module-host/tests/determinism.rs, whose module
// docs define the case and output formats; the functions here keep its
// names and its checks, so the two read the same case the same way and
// write the same bytes.
//
// Environment: `CAMILLA_REPO`, the repository root, with
// `target/render-core.wasm` and `target/glue/<its sha256>/` (`cargo xtask
// build-wasm`, `cargo xtask transpile`). `cargo xtask ui e2e` sets it.

import { createHash } from "node:crypto";
import { readFile, readdir } from "node:fs/promises";
import { join } from "node:path";

import type { Json, Prepared } from "./runner";

type JsonObject = { [key: string]: Json };

// --- Which cases run -----------------------------------------------------------

/** The cases the smoke runs: all of them. A new case in the corpus fails
 *  `dec10_jco_corpus_is_covered_or_excluded` until it is listed here or in
 *  `EXCLUDED`. `generated-500` runs through an exact port of the wasmtime
 *  runner's generator (`generatedSnapshot`); its expected hash checks the
 *  port. */
export const COVERED: readonly string[] = [
  "assembly",
  "diagnostics",
  "drafts",
  "generated-500",
  "headers-and-config",
  "later-phases",
  "publish-view",
  "site-queries",
  "snapshot-delta",
  "snapshot-load",
  "unicode",
];

/** Cases left out, each with its reason. None today. */
export const EXCLUDED: Readonly<Record<string, string>> = {};

// --- Paths -----------------------------------------------------------------------

export interface Corpus {
  /** The case names found in `tests/determinism/cases/`, sorted. */
  readonly names: readonly string[];
  /** `tests/determinism/expected.json`. */
  readonly expected: Readonly<Record<string, string>>;
  /** `target/glue/<sha256 of target/render-core.wasm>/`. */
  readonly glue: string;
  /** The core modules in `glue`, which `getCoreModule` is asked for. */
  readonly coreModules: readonly string[];
  /** Reads a case and builds its steps. */
  prepare(name: string): Promise<Prepared[]>;
}

/** sha256 of `data` (a string as UTF-8), in hex. */
export const sha256Hex = (data: string | Uint8Array): string => createHash("sha256").update(data).digest("hex");

export async function loadCorpus(): Promise<Corpus> {
  const repo = process.env["CAMILLA_REPO"] ?? "";
  if (repo === "") {
    throw new Error("set CAMILLA_REPO (cargo xtask ui e2e does)");
  }
  const dir = join(repo, "tests/determinism");
  const names = (await readdir(join(dir, "cases")))
    .filter((f) => f.endsWith(".json"))
    .map((f) => f.slice(0, -".json".length))
    .sort();
  const expected = JSON.parse(await readFile(join(dir, "expected.json"), "utf8")) as Record<string, string>;
  let wasm: Uint8Array;
  try {
    wasm = await readFile(join(repo, "target/render-core.wasm"));
  } catch {
    throw new Error("no target/render-core.wasm: run `cargo xtask build-wasm`, then `cargo xtask transpile`");
  }
  const glue = join(repo, "target/glue", sha256Hex(wasm));
  let files: string[];
  try {
    files = await readdir(glue);
  } catch {
    throw new Error(`no glue for this render-core.wasm in ${glue}: run \`cargo xtask transpile\``);
  }
  return {
    names,
    expected,
    glue,
    coreModules: files.filter((f) => f.endsWith(".wasm")).sort(),
    async prepare(name) {
      const text = await readFile(join(dir, "cases", `${name}.json`), "utf8");
      return prepareCase(name, text);
    },
  };
}

// --- Canonical JSON ----------------------------------------------------------------

const UTF8 = new TextEncoder();

/** Orders strings by their UTF-8 bytes, as Rust's `String` does. */
function byUtf8(a: string, b: string): number {
  const x = UTF8.encode(a);
  const y = UTF8.encode(b);
  for (let i = 0; i < Math.min(x.length, y.length); i++) {
    const d = (x[i] ?? 0) - (y[i] ?? 0);
    if (d !== 0) {
      return d;
    }
  }
  return x.length - y.length;
}

/** Canonical JSON, as the wasmtime runner's `canonical`: keys sorted by
 *  UTF-8 bytes, no whitespace, integers only. `JSON.stringify` escapes a
 *  string as serde_json does (`\"`, `\\`, `\b\f\n\r\t`, other controls as
 *  lowercase `\u00xx`, nothing else). With no float in the corpus, it is
 *  also what `serde_json::to_vec` writes for a snapshot or delta: serde_json
 *  here has no `preserve_order`, so its objects are sorted maps. */
export function canonical(v: Json): string {
  if (v === null) {
    return "null";
  }
  if (typeof v === "boolean") {
    return v ? "true" : "false";
  }
  if (typeof v === "number") {
    if (!Number.isSafeInteger(v) || Object.is(v, -0)) {
      throw new Error(`a float reached the determinism output: ${String(v)}`);
    }
    return String(v);
  }
  if (typeof v === "string") {
    return JSON.stringify(v);
  }
  if (Array.isArray(v)) {
    return `[${v.map(canonical).join(",")}]`;
  }
  const keys = Object.keys(v).sort(byUtf8);
  return `{${keys.map((k) => `${JSON.stringify(k)}:${canonical(v[k] ?? null)}`).join(",")}}`;
}

/** The output: one canonical line per step, between `[` and `]`. */
export function outputOf(steps: readonly Prepared[], results: readonly Json[]): string {
  const lines = steps.map((s, i) => canonical({ call: s.call, result: results[i] ?? null }));
  return `[\n${lines.join(",\n")}\n]\n`;
}

/** Short hashes of each output line, as the wasmtime runner prints them on
 *  a mismatch, to find the step that differs. */
export function stepHashes(output: string): string {
  return output
    .split("\n")
    .filter((l) => l.startsWith("{"))
    .map((l, i) => `    step ${String(i)}: ${sha256Hex(l.endsWith(",") ? l.slice(0, -1) : l).slice(0, 12)}`)
    .join("\n");
}

// --- Case files ------------------------------------------------------------------------

const isObject = (v: Json | undefined): v is JsonObject => typeof v === "object" && v !== null && !Array.isArray(v);

/** `Value::get(key)`: a member of an object, else nothing. */
const member = (v: Json | undefined, key: string): Json | undefined =>
  isObject(v) && Object.hasOwn(v, key) ? v[key] : undefined;

/** A JSON number in the case text that `JSON.parse` would change: a float
 *  (serde_json keeps `1.0` apart from `1`) or an integer past 2^53. */
function checkNumbers(name: string, text: string): void {
  const outsideStrings = text.replace(/"(?:[^"\\]|\\.)*"/gu, '""');
  for (const m of outsideStrings.matchAll(/-?[0-9][0-9.eE+-]*/gu)) {
    const n = m[0];
    if (!/^-?(?:0|[1-9][0-9]*)$/u.test(n) || !Number.isSafeInteger(Number(n)) || n === "-0") {
      throw new Error(`case ${name}: the number ${n} isn't a safe integer, which this port can't keep exact`);
    }
  }
}

/** A text: a string, or an array of lines, each ending with `\n`. */
function text(v: Json | undefined): string | undefined {
  if (typeof v === "string") {
    return v;
  }
  if (Array.isArray(v)) {
    let out = "";
    for (const line of v) {
      if (typeof line !== "string") {
        return undefined;
      }
      out += `${line}\n`;
    }
    return out;
  }
  return undefined;
}

/** Replaces line arrays under `source`, `config` and `lock` with their
 *  text, anywhere in a snapshot or a delta. */
function expandTexts(v: Json): Json {
  if (Array.isArray(v)) {
    return v.map(expandTexts);
  }
  if (isObject(v)) {
    const out: JsonObject = {};
    for (const [k, item] of Object.entries(v)) {
      if ((k === "source" || k === "config" || k === "lock") && Array.isArray(item)) {
        const t = text(item);
        if (t === undefined) {
          throw new Error(`\`${k}\` must be an array of lines`);
        }
        out[k] = t;
      } else {
        out[k] = expandTexts(item);
      }
    }
    return out;
  }
  return v;
}

const toHex = (b: Uint8Array): string => Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");

/** One step of a case, for argument lookups with good failure messages. */
class Step {
  constructor(
    readonly name: string,
    readonly index: number,
    readonly call: string,
    readonly args: JsonObject,
  ) {}

  fail(what: string): never {
    throw new Error(`case ${this.name} step ${String(this.index)} (${this.call}): ${what}`);
  }

  /** Refuses keys this call doesn't take, so a typo fails loudly. */
  only(allowed: readonly string[]): void {
    for (const k of Object.keys(this.args)) {
      if (k !== "call" && k !== "note" && k !== "repeat" && !allowed.includes(k)) {
        this.fail(`unknown argument ${JSON.stringify(k)}`);
      }
    }
  }

  get(key: string): Json | undefined {
    return member(this.args, key);
  }

  string(key: string): string {
    return text(this.get(key)) ?? this.fail(`needs a string ${JSON.stringify(key)}`);
  }

  optString(key: string): string | null {
    const v = this.get(key);
    return v === undefined || v === null ? null : this.string(key);
  }
}

/** `strings`: an array of strings, or empty when absent or not an array. */
function strings(step: Step, v: Json | undefined): string[] {
  if (!Array.isArray(v)) {
    return [];
  }
  return v.map((s) => (typeof s === "string" ? s : step.fail(`expected a string, got ${JSON.stringify(s)}`)));
}

/** `opt_str`: the string, or none for anything else. */
const optStr = (v: Json | undefined): string | null => (typeof v === "string" ? v : null);

/** `Value::as_u64` then `u32::try_from(…).unwrap()`. */
function u32(step: Step, v: Json | undefined): number | null {
  if (typeof v !== "number" || !Number.isInteger(v) || v < 0) {
    return null;
  }
  return v <= 0xffff_ffff ? v : step.fail(`${String(v)} doesn't fit a u32`);
}

/** The step's `query`, as the glue's `query` record. */
function queryFrom(step: Step): Json {
  const raw = step.get("query");
  let q: JsonObject = {};
  if (raw !== undefined) {
    if (!isObject(raw)) {
      return step.fail("`query` must be an object");
    }
    q = raw;
  }
  const known = ["modules", "path-prefix", "tags-all", "series", "where-eq", "order-by", "limit"];
  for (const k of Object.keys(q)) {
    if (!known.includes(k)) {
      step.fail(`unknown query field ${JSON.stringify(k)}`);
    }
  }
  const pairs = member(q, "where-eq");
  const whereEq = Array.isArray(pairs)
    ? pairs.map((p) => {
        const [k, v] = Array.isArray(p) ? p : [];
        return typeof k === "string" && typeof v === "string" ? [k, v] : step.fail("a `where-eq` item is a [key, json] pair");
      })
    : [];
  return {
    modules: strings(step, member(q, "modules")),
    pathPrefix: optStr(member(q, "path-prefix")),
    tagsAll: strings(step, member(q, "tags-all")),
    series: optStr(member(q, "series")),
    whereEq,
    orderBy: strings(step, member(q, "order-by")),
    limit: u32(step, member(q, "limit")),
  };
}

/** The step's `diagnostic`, as the glue's `diagnostic` record; `{i}` in its
 *  message becomes the repetition number. */
function diagnosticFrom(step: Step, repetition: number): Json {
  const d = step.get("diagnostic");
  if (!isObject(d)) {
    return step.fail("needs an object `diagnostic`");
  }
  const severity = member(d, "severity");
  if (severity !== "error" && severity !== "warning" && severity !== "info") {
    return step.fail(`bad severity ${JSON.stringify(severity ?? null)}`);
  }
  const r = member(d, "range");
  const bound = (x: Json | undefined): number =>
    u32(step, x) ?? step.fail(`a range bound must be an integer, got ${JSON.stringify(x ?? null)}`);
  return {
    severity,
    code: optStr(member(d, "code")) ?? "",
    message: (optStr(member(d, "message")) ?? "").replaceAll("{i}", String(repetition)),
    entry: optStr(member(d, "entry")),
    part: optStr(member(d, "part")),
    field: optStr(member(d, "field")),
    range: Array.isArray(r) ? [bound(r[0]), bound(r[1])] : null,
  };
}

function profileFrom(step: Step): string {
  const p = step.string("profile");
  return ["inline", "block", "note", "fragment"].includes(p) ? p : step.fail(`unknown profile ${JSON.stringify(p)}`);
}

/** A `[a, b]` pair of strings, as `pair.get(0)`, `pair.get(1)` read it. */
function stringPair(v: Json): [string, string] | undefined {
  if (!Array.isArray(v)) {
    return undefined;
  }
  const [a, b] = v;
  return typeof a === "string" && typeof b === "string" ? [a, b] : undefined;
}

/** The step's `output`, as the glue's `output` record, with each aux file's
 *  bytes as hex (the worker turns them into a Uint8Array). */
function outputFrom(step: Step): Json {
  // `"output": null` is present: it gives no page and no aux files.
  const o = step.get("output");
  if (o === undefined) {
    return step.fail("needs `output`");
  }
  const s =(v: Json | undefined, k: string): string | null => optStr(member(v, k));
  const p = member(o, "page");
  let page: Json = null;
  if (p !== undefined && p !== null) {
    const h = member(p, "head") ?? null;
    const libraries = member(p, "libraries");
    page = {
      main: s(p, "main") ?? "",
      head: {
        title: s(h, "title") ?? "",
        description: s(h, "description"),
        image: s(h, "image"),
        imageAlt: s(h, "image-alt"),
        published: s(h, "published"),
        modified: s(h, "modified"),
      },
      libraries: Array.isArray(libraries) ? libraries.filter((l) => typeof l === "string") : [],
      searchIndex: null,
    };
  }
  const aux = member(o, "aux-files");
  const auxFiles = Array.isArray(aux)
    ? aux.map((pair) => {
        const nt = stringPair(pair) ?? step.fail("an aux file is a [name, text] pair");
        return [nt[0], toHex(UTF8.encode(nt[1]))];
      })
    : [];
  return { page, auxFiles };
}

/** The step's `resources`: `[key, path]` pairs, as `shared-file` records. */
function sharedFilesFrom(step: Step): Json {
  const r = step.get("resources");
  if (!Array.isArray(r)) {
    return [];
  }
  return r.map((pair) => {
    const kp = stringPair(pair) ?? step.fail("a resource is a [key, path] pair");
    return { key: kp[0], path: kp[1] };
  });
}

/** The bytes a `snapshot.load` or `snapshot.apply-delta` step sends, as
 *  hex: `raw` as UTF-8, `raw-hex`, a `generate`d site, or the object
 *  serialized as serde_json does. */
function payload(step: Step, objectKey: string): string {
  const raw = step.get("raw");
  if (raw !== undefined) {
    return typeof raw === "string" ? toHex(UTF8.encode(raw)) : step.fail("`raw` must be a string");
  }
  const h = step.get("raw-hex");
  if (h !== undefined) {
    return typeof h === "string" && /^(?:[0-9a-fA-F]{2})*$/u.test(h) ? h.toLowerCase() : step.fail("bad `raw-hex`");
  }
  const g = step.get("generate");
  if (isObject(g)) {
    const seed = member(g, "seed");
    const entries = member(g, "entries");
    const profile = member(g, "profile");
    if (typeof seed !== "number" || typeof entries !== "number" || typeof profile !== "string") {
      return step.fail("`generate` needs `seed`, `entries` and `profile`");
    }
    return toHex(UTF8.encode(generatedSnapshot(BigInt(seed), entries, profile)));
  }
  const v = step.get(objectKey);
  if (isObject(v)) {
    return toHex(UTF8.encode(canonical(expandTexts(v))));
  }
  return step.fail(`needs \`${objectKey}\`, \`raw\`, \`raw-hex\` or \`generate\``);
}

/** One run's arguments for `step`, in the glue's shapes (`run_step`). */
function argsFor(step: Step, repetition: number): Json[] {
  switch (step.call) {
    case "snapshot.load":
      step.only(["snapshot", "raw", "raw-hex", "generate"]);
      return [payload(step, "snapshot")];
    case "snapshot.apply-delta":
      step.only(["delta", "raw", "raw-hex"]);
      return [payload(step, "delta")];
    case "snapshot.enter-call":
      step.only(["module-id", "instance"]);
      return [{ moduleId: step.string("module-id"), instance: step.optString("instance") }];
    case "snapshot.exit-call":
    case "site.config":
    case "build.publish-view":
      step.only([]);
      return [];
    case "diagnostics.report":
      step.only(["diagnostic"]);
      return [diagnosticFrom(step, repetition)];
    case "site.get":
    case "site.header":
    case "editor.render-preview":
    case "build.fragments":
      step.only(["id"]);
      return [step.string("id")];
    case "site.find":
      step.only(["query"]);
      return [queryFrom(step)];
    case "content.plain-text":
      step.only(["src", "profile"]);
      return [step.string("src"), profileFrom(step)];
    case "editor.parse-entry":
      step.only(["source"]);
      return [step.string("source")];
    case "editor.serialize-entry":
      step.only(["model"]);
      return [step.string("model")];
    case "build.assemble-page":
      step.only(["id", "output", "resources"]);
      return [step.string("id"), outputFrom(step), sharedFilesFrom(step)];
    default:
      return step.fail(`unknown call ${JSON.stringify(step.call)}`);
  }
}

/** Reads a case and builds every step's runs (`run_case`). */
export function prepareCase(name: string, caseText: string): Prepared[] {
  checkNumbers(name, caseText);
  const json = JSON.parse(caseText) as Json;
  const steps = member(json, "steps");
  if (!Array.isArray(steps)) {
    throw new Error(`case ${name}: no \`steps\` array`);
  }
  return steps.map((raw, index): Prepared => {
    if (!isObject(raw)) {
      throw new Error(`case ${name} step ${String(index)}: not an object`);
    }
    const call = member(raw, "call");
    if (typeof call !== "string") {
      throw new Error(`case ${name} step ${String(index)}: no \`call\``);
    }
    const step = new Step(name, index, call, raw);
    const repeat = step.get("repeat");
    if (repeat === undefined) {
      return { call, repeat: false, runs: [argsFor(step, 0)] };
    }
    if (typeof repeat !== "number" || !Number.isSafeInteger(repeat) || repeat < 0) {
      return step.fail("bad `repeat`");
    }
    return { call, repeat: true, runs: Array.from({ length: repeat }, (_, i) => argsFor(step, i)) };
  });
}

// --- Generated site ----------------------------------------------------------------

const U64 = (1n << 64n) - 1n;

/** SplitMix64, as the wasmtime runner's: u64 arithmetic in BigInt. */
class SplitMix64 {
  constructor(private state: bigint) {}

  next(): bigint {
    this.state = (this.state + 0x9e37_79b9_7f4a_7c15n) & U64;
    let z = this.state;
    z = ((z ^ (z >> 30n)) * 0xbf58_476d_1ce4_e5b9n) & U64;
    z = ((z ^ (z >> 27n)) * 0x94d0_49bb_1331_11ebn) & U64;
    return z ^ (z >> 31n);
  }

  below(n: number): number {
    return Number(this.next() % BigInt(n));
  }

  between(lo: number, hi: number): number {
    return lo + this.below(hi - lo + 1);
  }

  chance(percent: number): boolean {
    return this.below(100) < percent;
  }

  pick(xs: readonly string[]): string {
    const x = xs[this.below(xs.length)];
    if (x === undefined) {
      throw new Error("pick from an empty list");
    }
    return x;
  }
}

// The runner's lists, with every non-ASCII character escaped, so an editor
// can't renormalize them (`Café` must stay NFD).
const SECTIONS = ["blog", "notes", "food", "travel", "日記", "café", "مدونة"];
const SUBFOLDERS = ["2025", "2026", "archive"];
const MODULES = ["core.blog@1", "core.page@1", "me.recipe@1", "core.blog", "core.page@2"];
const TAGS = ["rust", "wasm", "web", "日本語", "عربي", "émoji\u{1f389}", "notes", "z"];
const WORDS = [
  "margins",
  "Café",
  "Café",
  "東京",
  "数据",
  "\u{1f600}",
  "\u{1f44d}\u{1f3fd}",
  "\u{1f469}‍\u{1f469}‍\u{1f467}",
  "\u{1f1ef}\u{1f1f5}",
  "שלום",
  "مرحبا",
  "‏rtl‏",
  "naïve",
  "Straße",
  "ǅemal",
  "ΣΊΣΥΦΟΣ",
  "*bold*",
  "`code`",
  "x^2",
];

function words(rng: SplitMix64, lo: number, hi: number): string {
  const n = rng.between(lo, hi);
  return Array.from({ length: n }, () => rng.pick(WORDS)).join(" ");
}

/** `{x:0w}`: zero-padded to `w` digits. */
const pad = (x: number, w: number): string => String(x).padStart(w, "0");

/** The wasmtime runner's `generated_snapshot`, call for call: a site of `n`
 *  entries from `seed`, as snapshot JSON (01 §3.5, DEC-21). */
export function generatedSnapshot(seed: bigint, n: number, profile: string): string {
  const rng = new SplitMix64(seed);
  const entries: Json[] = [];
  const files = ["_source/_site/config.toml", "_source/media/cover.png", "_source/media/unused.png"];
  for (let i = 0; i < n; i++) {
    let folder = `_source/${rng.pick(SECTIONS)}`;
    if (rng.chance(20)) {
      folder = `${folder}/${rng.pick(SUBFOLDERS)}`;
    }
    const path = `${folder}/e${pad(i, 3)}.md`;
    const module = rng.pick(MODULES);
    let front = "";
    if (i % 53 !== 52) {
      const id = i % 67 === 66 ? Math.floor(i / 2) : i;
      front += `id = 'g${pad(id, 3)}'\n`;
    }
    front += `module = '${module}'\n`;
    if (rng.chance(85)) {
      const y = rng.between(2019, 2026);
      const m = rng.between(1, 12);
      const d = rng.between(1, 28);
      front += `date = ${String(y)}-${pad(m, 2)}-${pad(d, 2)}`;
      if (rng.chance(30)) {
        const h = rng.between(0, 23);
        const min = rng.between(0, 59);
        const zone = rng.chance(50) ? "Z" : "+05:30";
        front += `T${pad(h, 2)}:${pad(min, 2)}:00${zone}`;
      }
      front += "\n";
    }
    if (rng.chance(10)) {
      front += "draft = true\n";
    } else if (rng.chance(5)) {
      front += "draft = false\n";
    }
    const tags: string[] = [];
    const tagDraws = rng.below(4);
    for (let k = 0; k < tagDraws; k++) {
      const t = rng.pick(TAGS);
      if (!tags.includes(t)) {
        tags.push(t);
      }
    }
    if (tags.length > 0) {
      front += `tags = [${tags.map((t) => `'${t}'`).join(", ")}]\n`;
    }
    if (rng.chance(25)) {
      front += `series = 's${String(rng.between(1, 5))}'\n`;
      const p = rng.between(1, 20);
      front += rng.chance(30) ? `part = ${String(p)}.5\n` : `part = ${String(p)}\n`;
    }
    if (rng.chance(30)) {
      front += `rating = ${String(rng.between(1, 5))}\n`;
    }
    if (rng.chance(10)) {
      front += `image = 'cover-${String(i)}.png'\n`;
      if (rng.chance(50)) {
        files.push(`${folder}/cover-${String(i)}.png`);
      }
    }
    if (module.startsWith("me.recipe")) {
      const serves = rng.between(2, 8);
      const time = rng.between(5, 90);
      front += `\n[recipe]\nserves = ${String(serves)}\ntime = '${String(time)} min'\n`;
    }
    let source = `+++\n${front}+++\n::: title\n${words(rng, 1, 4)}\n:::\n`;
    if (rng.chance(30)) {
      source += `::: subtitle\n${words(rng, 1, 3)}\n:::\n`;
    }
    let body = `Text ${String(i)}. ${words(rng, 0, 6)}`;
    if (rng.chance(30)) {
      body += `\n\n![figure](img-${String(i)}.png)`;
      if (rng.chance(70)) {
        files.push(`${folder}/img-${String(i)}.png`);
      }
    }
    if (rng.chance(10)) {
      body += "\n\n![remote](https://example.org/x.png)";
    }
    source += `::: body\n${body}\n:::\n`;
    entries.push({ path, source });
  }
  return canonical({
    version: 1,
    profile,
    entries,
    config:
      'url = "https://example.org/"\ntitle = "Generated"\nlang = "en"\n' +
      'citation-style = "apa"\ndefault-image = "media/cover.png"\n',
    lock: null,
    manifests: [],
    files,
  });
}

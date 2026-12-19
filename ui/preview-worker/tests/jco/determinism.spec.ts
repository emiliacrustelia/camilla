// The jco determinism smoke (01 §3.6 item 4c; DEC-10, DEC-16, DEC-22;
// phase 15 task 9), in Chromium, Firefox and WebKit.
//
// The calls that crates/module-host/tests/determinism.rs makes through
// render-core.wasm in wasmtime run here through render-core's jco glue,
// inside a dedicated Web Worker (01 §7.3: where the preview runs it). Each
// case's output must hash to its entry in tests/determinism/expected.json,
// so the browser's bytes equal wasmtime's. Both sides load the same
// snapshots with the same profile, so no URL normalization is needed.
//
// A page, its worker script, the glue and its core modules are served from
// a made-up origin through `page.route`; nothing else answers, and the
// container has no network. Run it with `cargo xtask ui e2e -- tests/jco`
// after `cargo xtask build-wasm` and `cargo xtask transpile`
// (docs/dev/ui.md). It needs no `camilla` binary.

import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";

import { type Page, type Route, type Worker as PlaywrightWorker, expect, test } from "@playwright/test";

import { COVERED, type Corpus, EXCLUDED, loadCorpus, outputOf, sha256Hex, stepHashes } from "./corpus";
import { type Json, loadState, runSteps } from "./runner";

const ORIGIN = "http://jco.test";

/** The page: it only starts the module worker. */
const PAGE = `<!doctype html>
<meta charset="utf-8">
<title>jco determinism smoke</title>
<script type="module">globalThis.jcoWorker = new Worker("/worker.js", { type: "module" });</script>
`;

/** The worker script: imports the glue and compiles its core modules, then
 *  sets `renderCore`, a function that instantiates render-core afresh, or
 *  `renderCoreError` (runner.ts). The glue asks for its core modules
 *  synchronously, so they are compiled first. */
const workerScript = (coreModules: readonly string[]): string => `
const CORE = ${JSON.stringify(coreModules)};
(async () => {
  const { instantiate } = await import("/glue/component.js");
  const compiled = new Map();
  for (const name of CORE) {
    compiled.set(name, await WebAssembly.compileStreaming(fetch("/glue/" + name)));
  }
  const getCoreModule = (name) => {
    const m = compiled.get(name);
    if (m === undefined) {
      throw new Error("the glue asked for an unknown core module " + name);
    }
    return m;
  };
  // render-core imports nothing (01 §1.2): the imports object is empty.
  return () => instantiate(getCoreModule, {});
})().then(
  (fresh) => { globalThis.renderCore = fresh; },
  (e) => { globalThis.renderCoreError = String((e && e.stack) || e); },
);
`;

async function serve(route: Route, corpus: Corpus): Promise<void> {
  const path = new URL(route.request().url()).pathname;
  const js = "text/javascript; charset=utf-8";
  if (path === "/") {
    await route.fulfill({ contentType: "text/html; charset=utf-8", body: PAGE });
  } else if (path === "/worker.js") {
    await route.fulfill({ contentType: js, body: workerScript(corpus.coreModules) });
  } else if (path === "/glue/component.js") {
    await route.fulfill({ contentType: js, path: join(corpus.glue, "component.js") });
  } else if (path.startsWith("/glue/") && corpus.coreModules.includes(path.slice("/glue/".length))) {
    // `application/wasm`, which `compileStreaming` requires.
    await route.fulfill({ contentType: "application/wasm", path: join(corpus.glue, path.slice("/glue/".length)) });
  } else {
    await route.fulfill({ status: 404, body: "" });
  }
}

let corpus: Corpus;
let page: Page | undefined;
let worker: PlaywrightWorker;

// One page and one worker per engine; each case gets a fresh render-core
// instance in it, as the wasmtime runner gives each case a fresh Store.
test.beforeAll(async ({ browser }) => {
  corpus = await loadCorpus();
  page = await browser.newPage();
  const c = corpus;
  await page.route(`${ORIGIN}/**`, (route) => serve(route, c));
  const started = page.waitForEvent("worker");
  await page.goto(`${ORIGIN}/`);
  const w = await started;
  worker = w;
  // Wait until the worker has compiled render-core (runner.ts explains why
  // this polls a synchronous function).
  const deadline = Date.now() + 30_000;
  for (let state = await w.evaluate(loadState); state !== "ready"; state = await w.evaluate(loadState)) {
    if (state !== "loading" || Date.now() > deadline) {
      throw new Error(`render-core didn't load in the worker: ${state}`);
    }
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
});

test.afterAll(async () => {
  await page?.close();
});

/** Every case in the corpus is either run here or left out with a reason
 *  (corpus.ts), and every case run has an expected hash. */
test("dec10_jco_corpus_is_covered_or_excluded", () => {
  expect([...COVERED, ...Object.keys(EXCLUDED)].sort()).toEqual(corpus.names);
  for (const name of COVERED) {
    expect(corpus.expected[name], `tests/determinism/expected.json has ${name}`).toMatch(/^[0-9a-f]{64}$/u);
  }
});

for (const name of COVERED) {
  test(`dec10_jco_matches_wasmtime_${name.replaceAll("-", "_")}`, async () => {
    const steps = await corpus.prepare(name);
    const results = JSON.parse(await worker.evaluate(runSteps, JSON.stringify(steps))) as Json[];
    const output = outputOf(steps, results);
    const hash = sha256Hex(output);
    const want = corpus.expected[name];
    let note = "";
    if (hash !== want) {
      // For a diff against wasmtime's output, which `UPDATE_GOLDEN=1 cargo
      // test -p module-host --test determinism --locked` writes to
      // target/determinism/<case>.json.
      const dir = process.env["CAMILLA_E2E_OUT"] ?? "test-results";
      const file = join(dir, `jco-${test.info().project.name}-${name}.json`);
      await mkdir(dir, { recursive: true });
      await writeFile(file, output);
      note = `\nThe worker's output is in ${file} (<target>/ui/e2e-results/ on the host). Step hashes:\n${stepHashes(output)}`;
    }
    expect(hash, `${name}: the worker's output hash differs from wasmtime's${note}`).toBe(want);
  });
}

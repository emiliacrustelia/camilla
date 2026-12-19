// The preview worker (01 §7.1–§7.3; E5; DEC-10, DEC-14 D1, D6; 04 M9,
// T3.6). Served from `/ui/worker/preview.js`, whose own CSP is the only one
// that may compile wasm; it reaches nothing but the capability route.
//
// - `init` compiles render-core and every module's core wasm in parallel
//   (`compileStreaming`), unless the client hands back modules compiled by
//   a previous worker, imports the jco glue, and instantiates render-core
//   once: it lives as long as the worker and holds the snapshot.
// - `load` takes the editor snapshot and loads it as a `preview` one with
//   the capability prefix (phase 15 decision C), so drafts show and the
//   page's URLs go through `/p/{cap}/`.
// - `delta` applies one change; `render` renders one entry: its module in
//   fresh instances ([`ModuleHost`]), then `build.assemble-page`.
// - Messages are handled one at a time, in order; the client's watchdog
//   times each.
// - After every call, a memory past 256 MiB ends the worker
//   (`E-BUDGET-MEMORY`); a trap inside render-core rebuilds it from the
//   snapshot and the deltas since.

import { MEMORY_LIMIT_BYTES, RENDER_CORE_DEADLINE_MS, largestMemory } from "./budget";
import {
  type Call,
  type CodeSource,
  type Glue,
  ModuleHost,
  type RenderCoreExports,
  type WitDiagnostic,
  type WitOutput,
  Stopped,
  fromWit,
  hasPayload,
  hostError,
  load,
  outputProblems,
  renderCoreErrors,
} from "./host";
import type {
  Bundle,
  BundleModule,
  Compiled,
  Diagnostic,
  FromWorker,
  GlueUrls,
  ToWorker,
} from "./worker-protocol";

interface Scope {
  postMessage(m: FromWorker): void;
  onmessage: ((e: MessageEvent<ToWorker>) => void) | null;
}

const scope = globalThis as unknown as Scope;
const utf8 = new TextEncoder();

let bundle: Bundle | null = null;
const compiled = new Map<string, WebAssembly.Module>();
const glues = new Map<string, Glue>();
let modules = new Map<string, BundleModule>();
let rc: RenderCoreExports | null = null;
let rcInstances: WebAssembly.Instance[] = [];
let rcPoisoned = false;
/** What render-core holds, to rebuild it after a trap. */
let snapshotBytes: Uint8Array | null = null;
let deltas: Uint8Array[] = [];
let currentGen: number | null = null;

function post(m: FromWorker): void {
  scope.postMessage(m);
}

const code: CodeSource = {
  glue(url) {
    const g = glues.get(url);
    if (g === undefined) {
      throw new Error(`no glue was loaded from ${url}`);
    }
    return g;
  },
  core(url) {
    const m = compiled.get(url);
    if (m === undefined) {
      throw new Error(`no core module was compiled from ${url}`);
    }
    return m;
  },
};

const host = new ModuleHost({
  rc: () => {
    if (rc === null) {
      throw new Error("render-core isn't loaded");
    }
    return rc;
  },
  code,
  onFrame: (module) => {
    if (currentGen !== null) {
      post({ t: "frame", gen: currentGen, module });
    }
  },
  onRenderCoreTrap: () => {
    rcPoisoned = true;
  },
});

function glueUrls(b: Bundle): GlueUrls[] {
  const out = [b["render-core"].glue];
  for (const m of b.modules) {
    if (m.glue !== null) {
      out.push(m.glue);
    }
  }
  return out;
}

async function init(b: Bundle, cached: Compiled): Promise<void> {
  bundle = b;
  modules = new Map(b.modules.map((m) => [m.id, m]));
  for (const [url, m] of Object.entries(cached)) {
    compiled.set(url, m);
  }
  const fresh: Compiled = {};
  const all = glueUrls(b);
  const cores = [...new Set(all.flatMap((g) => Object.values(g.core)))].filter((u) => !compiled.has(u));
  const scripts = [...new Set(all.map((g) => g.js))].filter((u) => !glues.has(u));
  await Promise.all([
    ...cores.map(async (url) => {
      const m = await WebAssembly.compileStreaming(fetch(url, { credentials: "omit" }));
      compiled.set(url, m);
      fresh[url] = m;
    }),
    ...scripts.map(async (url) => {
      const g = (await import(/* @vite-ignore */ url)) as Glue;
      glues.set(url, g);
    }),
  ]);
  instantiateRenderCore();
  post({ t: "ready", compiled: fresh });
}

function instantiateRenderCore(): void {
  if (bundle === null) {
    throw new Error("no bundle");
  }
  const g = bundle["render-core"].glue;
  rcInstances = [];
  rc = code.glue(g.js).instantiate(
    (name) => {
      const url = g.core[name];
      if (url === undefined) {
        throw new Error(`render-core's glue asked for ${name}, which the bundle doesn't list`);
      }
      return code.core(url);
    },
    {},
    (module, imports) => {
      const inst = new WebAssembly.Instance(module, imports);
      rcInstances.push(inst);
      return inst;
    },
  ) as RenderCoreExports;
  rcPoisoned = false;
}

/** A fresh render-core with the snapshot and the deltas since (the server
 *  rebuilds render-core after any trap of its own). */
function rebuildRenderCore(): void {
  instantiateRenderCore();
  if (rc !== null && snapshotBytes !== null) {
    rc.snapshot.load(snapshotBytes);
    for (const d of deltas) {
      rc.snapshot.applyDelta(d);
    }
  }
}

/** The editor snapshot as a `preview` one with the capability prefix. */
function previewSnapshot(text: string, prefix: string): Uint8Array | Diagnostic {
  let v: unknown;
  try {
    v = JSON.parse(text);
  } catch (e) {
    return hostError("E-SNAPSHOT", `the snapshot isn't JSON: ${e instanceof Error ? e.message : String(e)}`, null);
  }
  if (typeof v !== "object" || v === null || Array.isArray(v)) {
    return hostError("E-SNAPSHOT", "the snapshot isn't a JSON object", null);
  }
  return utf8.encode(JSON.stringify({ ...v, profile: "preview", prefix }));
}

/** render-core's errors from a thrown value; a trap also marks it for a
 *  rebuild. */
function rcFailure(e: unknown, entry: string | null): Diagnostic[] {
  const ds = renderCoreErrors(e, entry);
  if (ds !== null) {
    return ds;
  }
  rcPoisoned = true;
  return [hostError("E-MODULE-TRAP", `render-core stopped: ${e instanceof Error ? e.message : String(e)}`, entry)];
}

/** Runs a render-core call that answers `applied`. */
function apply(f: (r: RenderCoreExports) => void): Diagnostic[] | null {
  if (rc === null) {
    return [hostError("E-SNAPSHOT", "render-core isn't loaded", null)];
  }
  try {
    f(rc);
    return null;
  } catch (e) {
    return rcFailure(e, null);
  }
}

function onLoad(text: string): void {
  if (bundle === null) {
    return;
  }
  const bytes = previewSnapshot(text, bundle.prefix);
  if (!(bytes instanceof Uint8Array)) {
    post({ t: "applied", ok: false, diagnostics: [bytes] });
    return;
  }
  const errors = apply((r) => {
    r.snapshot.load(bytes);
  });
  if (errors === null) {
    snapshotBytes = bytes;
    deltas = [];
  }
  after(null);
  post({ t: "applied", ok: errors === null, diagnostics: errors ?? [] });
}

function onDelta(text: string): void {
  const bytes = utf8.encode(text);
  const errors = apply((r) => {
    r.snapshot.applyDelta(bytes);
  });
  if (errors === null) {
    deltas.push(bytes);
  }
  after(null);
  post({ t: "applied", ok: errors === null, diagnostics: errors ?? [] });
}

/** After every call: the memory check (01 §4.3), then a rebuild if
 *  render-core trapped. `true` if the worker must go. */
function after(gen: number | null, more: readonly WebAssembly.Instance[] = []): boolean {
  const bytes = largestMemory([...rcInstances, ...more]);
  if (bytes > MEMORY_LIMIT_BYTES) {
    post({ t: "over-memory", gen, bytes });
    return true;
  }
  if (rcPoisoned) {
    try {
      rebuildRenderCore();
    } catch (e) {
      post({ t: "broken", gen, message: `render-core couldn't be rebuilt: ${e instanceof Error ? e.message : String(e)}` });
      return true;
    }
  }
  return false;
}

/** The shared files of a page under the prefix: the module chain's
 *  libraries, then the runtime and KaTeX (phase 18). */
function sharedFiles(b: Bundle, m: BundleModule): { key: string; path: string }[] {
  const all = [...m.libraries, ...b.runtime, ...(b.katex === null ? [] : [b.katex])];
  return all
    .filter((f) => f.url.startsWith(b.prefix))
    .map((f) => ({ key: f.key, path: f.url.slice(b.prefix.length) }));
}

function onRender(gen: number, id: string): void {
  const fail = (diagnostics: Diagnostic[]): void => {
    post({ t: "failed", gen, id, diagnostics });
  };
  if (rc === null || bundle === null) {
    fail([hostError("E-SNAPSHOT", "the preview isn't loaded", id)]);
    return;
  }
  const r = rc;
  let inst;
  let spec: string;
  try {
    inst = r.build.instance(id);
    spec = r.site.get(id)?.module ?? "";
  } catch (e) {
    const ds = rcFailure(e, id);
    if (!after(gen)) {
      fail(ds);
    }
    return;
  }
  const moduleId = spec.split("@")[0] ?? "";
  const head = modules.get(moduleId);
  const loaded = load(modules, moduleId);
  if (head === undefined || !("glue" in loaded)) {
    const why = "glue" in loaded ? { code: "E-MODULE-LOCK", message: `${moduleId} isn't in the site lock` } : loaded;
    fail([hostError(why.code, why.message, id)]);
    return;
  }
  post({ t: "started", gen, deadlineMs: loaded.deadlineMs });
  currentGen = gen;
  const call: Call = { instance: id, stack: [], diagnostics: [], instances: [], numbers: null, returned: 0 };
  let out: WitOutput | null = null;
  try {
    out = host.frame(call, loaded, (renderer) => {
      try {
        return renderer.render(inst);
      } catch (e) {
        if (hasPayload(e)) {
          const ds = Array.isArray(e.payload) ? e.payload : [e.payload];
          ModuleHost.mergeModuleErrors(call, ds as WitDiagnostic[], loaded.id);
          return null;
        }
        throw e;
      }
    });
  } catch (e) {
    call.diagnostics.push(
      e instanceof Stopped
        ? e.diagnostic
        : hostError("E-MODULE-TRAP", `rendering ${id} stopped: ${e instanceof Error ? e.message : String(e)}`, null),
    );
  } finally {
    currentGen = null;
  }
  if (after(gen, call.instances)) {
    return;
  }
  if (out === null) {
    fail(call.diagnostics);
    return;
  }
  const problems = outputProblems(out, loaded.id, id);
  if (problems.length > 0) {
    fail([...call.diagnostics, ...problems]);
    return;
  }
  // Assembly only runs render-core: its own budget (phase 15 decision F).
  post({ t: "started", gen, deadlineMs: RENDER_CORE_DEADLINE_MS });
  let assembled;
  try {
    assembled = r.build.assemblePage(id, out, sharedFiles(bundle, head));
  } catch (e) {
    const ds = rcFailure(e, id);
    if (!after(gen)) {
      fail([...call.diagnostics, ...ds]);
    }
    return;
  }
  if (after(gen)) {
    return;
  }
  post({
    t: "rendered",
    gen,
    id,
    html: assembled.html,
    path: assembled.path,
    diagnostics: [...call.diagnostics, ...assembled.warnings.map((d) => fromWit(d, "render-core"))],
    numbers: call.numbers,
  });
}

async function handle(m: ToWorker): Promise<void> {
  switch (m.t) {
    case "init":
      try {
        await init(m.bundle, m.compiled);
      } catch (e) {
        post({ t: "fatal", message: e instanceof Error ? e.message : String(e) });
      }
      break;
    case "load":
      onLoad(m.snapshot);
      break;
    case "delta":
      onDelta(m.delta);
      break;
    case "render":
      onRender(m.gen, m.id);
      break;
    default:
      break;
  }
}

let queue: Promise<void> = Promise.resolve();
scope.onmessage = (e) => {
  const m = e.data;
  queue = queue.then(() => handle(m));
};

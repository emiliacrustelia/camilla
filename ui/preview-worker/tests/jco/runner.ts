// The browser half of the jco determinism smoke (01 §3.6 item 4c; DEC-10,
// DEC-16; phase 15 task 9). `runSteps` runs in a dedicated Web Worker,
// where the preview runs render-core (01 §7.3). The spec hands it to
// Playwright's `worker.evaluate`, which sends the function's source text,
// so it must close over nothing: every helper is nested inside it, and
// only the types live at module level (they are erased).
//
// It instantiates render-core afresh from its jco glue, makes each call,
// and writes each result as a JSON value exactly as
// crates/module-host/tests/determinism.rs writes it: options as `null`,
// `result` as `{"ok": …}` or `{"err": [diagnostics]}`, `list<u8>` as hex,
// and the one f64 (`entry-summary.part`) as `{"f64-bits": "0x…"}`. The
// Node side (corpus.ts) turns those values into the canonical output lines.

/** A JSON value. */
export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

/** One step as the worker runs it. */
export interface Prepared {
  /** `<interface>.<function>`, as in the case file. */
  readonly call: string;
  /** The case gave `repeat`: the step's result is the list of every run's. */
  readonly repeat: boolean;
  /** Each run's arguments, already in the glue's shapes (camelCase
   *  records, `null` for none); `list<u8>` values are hex strings. */
  readonly runs: readonly (readonly Json[])[];
}

// The glue's JS shapes for what the corpus calls (target/glue/<sha>/
// component.js): camelCase fields, `undefined` for none, enums as their
// WIT names, tuples as arrays, `list<u8>` as a Uint8Array. An `err` is
// thrown as a `ComponentError` whose own `payload` is the error value.

interface GlueDiagnostic {
  severity: string;
  code: string;
  message: string;
  entry: string | undefined;
  part: string | undefined;
  field: string | undefined;
  range: [number, number] | undefined;
}

interface GlueSummary {
  id: string;
  path: string;
  url: string;
  module: string;
  title: string;
  subtitle: string | undefined;
  date: string | undefined;
  tags: string[];
  series: string | undefined;
  part: number | undefined;
}

interface GlueQuery {
  modules: string[];
  pathPrefix: string | undefined;
  tagsAll: string[];
  series: string | undefined;
  whereEq: [string, string][];
  orderBy: string[];
  limit: number | undefined;
}

interface GlueOutput {
  page:
    | {
        main: string;
        head: {
          title: string;
          description: string | undefined;
          image: string | undefined;
          imageAlt: string | undefined;
          published: string | undefined;
          modified: string | undefined;
        };
        libraries: string[];
        searchIndex: GlueQuery | undefined;
      }
    | undefined;
  auxFiles: [string, Uint8Array][];
}

interface GlueAssembled {
  path: string;
  html: string;
  plan: string;
  resources: string[];
  warnings: GlueDiagnostic[];
  index: string | undefined;
}

/** render-core's exports, as far as the corpus calls them. Arguments the
 *  Node side built are passed through as they are (`unknown`). */
export interface RenderCore {
  snapshot: {
    load(data: Uint8Array): undefined;
    applyDelta(data: Uint8Array): undefined;
    enterCall(caller: unknown): undefined;
    exitCall(): GlueDiagnostic[];
  };
  diagnostics: { report(d: unknown): undefined };
  site: {
    get(id: string): GlueSummary | undefined;
    find(q: unknown): GlueSummary[];
    header(id: string): string | undefined;
    config(): string;
  };
  content: { plainText(src: string, profile: string): string };
  editor: {
    parseEntry(source: string): string;
    serializeEntry(model: string): string;
    renderPreview(id: string): GlueOutput;
  };
  build: {
    publishView(): { carry: string[]; localOnly: string[] };
    assemblePage(id: string, out: unknown, resources: unknown): GlueAssembled;
    fragments(id: string): string | undefined;
  };
}

/** What the worker script (determinism.spec.ts) puts on the worker's
 *  global object once it has loaded the glue: a function that instantiates
 *  render-core afresh on every call, or why loading failed.
 *
 *  `loadState` and `runSteps` are synchronous, and these are plain values
 *  rather than a promise, on purpose: in Firefox, a promise that
 *  `worker.evaluate` waits on settled about 5 s late whenever the worker
 *  had no other task queued (seen on 2026-12-18 with Playwright 1.66.0). */
export interface WorkerGlobal {
  renderCore?: () => RenderCore;
  renderCoreError?: string;
}

/** `ready`, `loading`, or `error: <why>`, for the spec to poll. */
export function loadState(): string {
  const scope = globalThis as unknown as WorkerGlobal;
  if (scope.renderCore !== undefined) {
    return "ready";
  }
  return scope.renderCoreError === undefined ? "loading" : `error: ${scope.renderCoreError}`;
}

/** Runs one case's steps in a fresh render-core instance and returns the
 *  results as a JSON array (one value per step), as text. */
export function runSteps(preparedJson: string): string {
  const scope = globalThis as unknown as WorkerGlobal;
  if (scope.renderCore === undefined) {
    throw new Error("render-core isn't loaded in the worker yet (poll loadState first)");
  }
  // A new instance per case, as the wasmtime runner makes a new Store. The
  // glue instantiates synchronously: render-core has no async imports.
  const rc = scope.renderCore();

  const str = (v: Json | undefined): string => {
    if (typeof v !== "string") {
      throw new Error(`expected a string argument, got ${JSON.stringify(v ?? null)}`);
    }
    return v;
  };
  const bytes = (hex: string): Uint8Array => {
    const out = new Uint8Array(hex.length / 2);
    for (let i = 0; i < out.length; i++) {
      out[i] = parseInt(hex.slice(2 * i, 2 * i + 2), 16);
    }
    return out;
  };
  const toHex = (b: Uint8Array): string => Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
  // `{:#018x}` of the IEEE-754 bits, as the wasmtime runner writes them.
  const f64 = (x: number): Json => {
    const view = new DataView(new ArrayBuffer(8));
    view.setFloat64(0, x);
    return { "f64-bits": `0x${view.getBigUint64(0).toString(16).padStart(16, "0")}` };
  };
  const opt = (v: string | undefined): Json => v ?? null;

  const diagnostic = (d: GlueDiagnostic): Json => ({
    severity: d.severity,
    code: d.code,
    message: d.message,
    entry: opt(d.entry),
    part: opt(d.part),
    field: opt(d.field),
    range: d.range === undefined ? null : [d.range[0], d.range[1]],
  });
  const summary = (e: GlueSummary): Json => ({
    id: e.id,
    path: e.path,
    url: e.url,
    module: e.module,
    title: e.title,
    subtitle: opt(e.subtitle),
    date: opt(e.date),
    tags: [...e.tags],
    series: opt(e.series),
    part: e.part === undefined ? null : f64(e.part),
  });
  const query = (q: GlueQuery): Json => ({
    modules: [...q.modules],
    "path-prefix": opt(q.pathPrefix),
    "tags-all": [...q.tagsAll],
    series: opt(q.series),
    "where-eq": q.whereEq.map(([k, v]) => [k, v]),
    "order-by": [...q.orderBy],
    limit: q.limit ?? null,
  });
  const output = (o: GlueOutput): Json => ({
    page:
      o.page === undefined
        ? null
        : {
            main: o.page.main,
            head: {
              title: o.page.head.title,
              description: opt(o.page.head.description),
              image: opt(o.page.head.image),
              "image-alt": opt(o.page.head.imageAlt),
              published: opt(o.page.head.published),
              modified: opt(o.page.head.modified),
            },
            libraries: [...o.page.libraries],
            "search-index": o.page.searchIndex === undefined ? null : query(o.page.searchIndex),
          },
    "aux-files": o.auxFiles.map(([name, b]) => [name, toHex(b)]),
  });
  // The wasmtime runner writes these five fields of `assembled`, not `index`.
  const assembled = (a: GlueAssembled): Json => ({
    path: a.path,
    html: a.html,
    plan: a.plan,
    resources: [...a.resources],
    warnings: a.warnings.map(diagnostic),
  });
  // `result<T, list<diagnostic>>`: the glue returns T or throws a
  // ComponentError with the diagnostics as its `payload`.
  const result = <T>(call: () => T, ok: (v: T) => Json): Json => {
    let value: T;
    try {
      value = call();
    } catch (e) {
      const payload: unknown =
        e instanceof Error && Object.hasOwn(e, "payload") && "payload" in e ? e.payload : undefined;
      if (Array.isArray(payload)) {
        return { err: (payload as GlueDiagnostic[]).map(diagnostic) };
      }
      throw e;
    }
    return { ok: ok(value) };
  };

  const run = (call: string, a: readonly Json[]): Json => {
    switch (call) {
      case "snapshot.load":
        return result(
          () => {
            rc.snapshot.load(bytes(str(a[0])));
          },
          () => null,
        );
      case "snapshot.apply-delta":
        return result(
          () => {
            rc.snapshot.applyDelta(bytes(str(a[0])));
          },
          () => null,
        );
      case "snapshot.enter-call":
        rc.snapshot.enterCall(a[0]);
        return null;
      case "snapshot.exit-call":
        return rc.snapshot.exitCall().map(diagnostic);
      case "diagnostics.report":
        rc.diagnostics.report(a[0]);
        return null;
      case "site.get": {
        const e = rc.site.get(str(a[0]));
        return e === undefined ? null : summary(e);
      }
      case "site.find":
        return rc.site.find(a[0]).map(summary);
      case "site.header":
        return opt(rc.site.header(str(a[0])));
      case "site.config":
        return rc.site.config();
      case "build.publish-view":
        return result(
          () => rc.build.publishView(),
          (p) => ({ carry: [...p.carry], "local-only": [...p.localOnly] }),
        );
      case "content.plain-text":
        return rc.content.plainText(str(a[0]), str(a[1]));
      case "editor.parse-entry":
        return result(() => rc.editor.parseEntry(str(a[0])), (m) => m);
      case "editor.serialize-entry":
        return result(() => rc.editor.serializeEntry(str(a[0])), (s) => s);
      case "editor.render-preview":
        return result(() => rc.editor.renderPreview(str(a[0])), output);
      case "build.assemble-page": {
        // The Node side sends the aux files' bytes as hex.
        const out = a[1] as { page: Json; auxFiles: [string, string][] };
        const glueOut = { page: out.page, auxFiles: out.auxFiles.map(([n, h]) => [n, bytes(h)]) };
        return result(() => rc.build.assemblePage(str(a[0]), glueOut, a[2]), assembled);
      }
      case "build.fragments":
        return result(() => rc.build.fragments(str(a[0])), (j) => opt(j));
      default:
        throw new Error(`unknown call ${JSON.stringify(call)}`);
    }
  };

  const steps = JSON.parse(preparedJson) as Prepared[];
  const results: Json[] = [];
  steps.forEach((step, index) => {
    try {
      const each = step.runs.map((args) => run(step.call, args));
      results.push(step.repeat ? each : (each[0] ?? null));
    } catch (e) {
      // A trap, or a glue error that isn't a `result` error: the wasmtime
      // runner fails the case on the same.
      throw new Error(`step ${String(index)} (${step.call}) failed in the worker: ${String(e)}`, { cause: e });
    }
  });
  return JSON.stringify(results);
}

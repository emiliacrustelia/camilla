// The preview's module host (01 §2.4, §4.2–§4.4, §7.3; DEC-9, DEC-10,
// DEC-20 D2): what `crates/module-host` does on the server, over jco glue.
//
// - Each top-level call gets **fresh module instances**, from the compiled
//   core modules; nothing carries over between calls.
// - A module's imports are render-core's own exports, passed straight
//   through (both glues use jco's conventions), limited to the manifest's
//   `capabilities.imports`; `parent` goes to the parent's renderer in its
//   own fresh instance. Nothing else is provided: no WASI, ever.
// - Every module frame, parents included, is bracketed with render-core's
//   `enter-call` / `exit-call`, and the frame's diagnostics are attributed
//   as the server does: the module's, except render-core's own
//   `E-MODULE-DIAGNOSTIC` and `W-TX-MISSING`.
// - The chain is at most 8 deep and never re-enters a module; an
//   over-depth or missing parent is refused as data, as on the server.
// - A trap anywhere stops the top-level call with a diagnostic naming the
//   innermost module and the instance. A trap inside render-core marks it
//   poisoned, and the worker rebuilds it before the next call.

import {
  MAX_AUX_FILE_BYTES,
  MAX_AUX_FILES,
  MAX_CHAIN_DEPTH,
  MAX_MODULE_DIAGNOSTICS,
  MAX_OUTPUT_BYTES,
  MAX_OUTPUT_MAIN_BYTES,
  MAX_RETURN_BYTES,
} from "./budget";
import type { BundleModule, Diagnostic, GlueUrls } from "./worker-protocol";

// --- WIT values as jco gives them (`option` is `undefined` or absent) ---

export interface WitDiagnostic {
  severity: string;
  code: string;
  message: string;
  entry?: string | null | undefined;
  part?: string | null | undefined;
  field?: string | null | undefined;
  range?: [number, number] | null | undefined;
}

export interface WitInstance {
  id: string;
  path: string;
  header: string;
  sections: [string, string][];
}

export interface WitPage {
  main: string;
  [k: string]: unknown;
}

export interface WitOutput {
  page?: WitPage | null | undefined;
  auxFiles: [string, Uint8Array][];
}

export interface WitAssembled {
  path: string;
  html: string;
  plan: string;
  resources: string[];
  warnings: WitDiagnostic[];
  index?: string | null | undefined;
}

type Fns = Record<string, (...args: never[]) => unknown>;

/** render-core's exports, as its glue's `instantiate` returns them. */
export interface RenderCoreExports {
  readonly snapshot: {
    load(data: Uint8Array): void;
    applyDelta(data: Uint8Array): void;
    enterCall(caller: { moduleId: string; instance?: string | undefined }): void;
    exitCall(): WitDiagnostic[];
  };
  readonly build: {
    instance(id: string): WitInstance;
    assemblePage(id: string, out: WitOutput, resources: { key: string; path: string }[]): WitAssembled;
  };
  readonly site: Fns & { get(id: string): { module: string } | undefined | null };
  readonly content: Fns;
  readonly assets: Fns;
  readonly transclusion: Fns;
  readonly diagnostics: Fns;
}

/** A transpiled component (`component.js`). */
export interface Glue {
  instantiate(
    getCoreModule: (name: string) => WebAssembly.Module,
    imports: Record<string, object>,
    instantiateCore?: (module: WebAssembly.Module, imports: WebAssembly.Imports) => WebAssembly.Instance,
  ): unknown;
}

interface RendererExports {
  readonly renderer: {
    describe(): string;
    validate(inst: WitInstance): WitDiagnostic[];
    render(inst: WitInstance): WitOutput;
  };
}

/** How the host reaches compiled code: the imported glue for a URL and
 *  the compiled core module for a URL. */
export interface CodeSource {
  glue(url: string): Glue;
  core(url: string): WebAssembly.Module;
}

// --- Errors ---

/** jco's convention: an `err` crosses as a thrown value whose own
 *  `payload` is the error. Anything else thrown is a trap. */
export function hasPayload(e: unknown): e is { payload: unknown } {
  return typeof e === "object" && e !== null && Object.prototype.hasOwnProperty.call(e, "payload");
}

/** An `err` the host returns to a module (a refused `parent.render`). */
class Refusal extends Error {
  declare readonly payload: WitDiagnostic[];
  constructor(payload: WitDiagnostic[]) {
    super("refused");
    Object.defineProperty(this, "payload", { value: payload, enumerable: true });
  }
}

/** A top-level call stopped (a trap), with its diagnostic. */
export class Stopped extends Error {
  constructor(readonly diagnostic: Diagnostic) {
    super(diagnostic.message);
  }
}

// --- Diagnostics ---

const SEVERITIES = new Set(["error", "warning", "info"]);

export function fromWit(d: WitDiagnostic, origin: string): Diagnostic {
  return {
    severity: SEVERITIES.has(d.severity) ? (d.severity as Diagnostic["severity"]) : "error",
    code: d.code,
    message: d.message,
    entry: d.entry ?? null,
    part: d.part ?? null,
    field: d.field ?? null,
    range: d.range ?? null,
    origin,
  };
}

export function hostError(code: string, message: string, entry: string | null): Diagnostic {
  return { severity: "error", code, message, entry, part: null, field: null, range: null, origin: "host" };
}

/** render-core's warning that a transclusion's source is missing (spec
 *  §7.2, TR2), written into the frame of the module that asked. */
const W_TX_MISSING = "W-TX-MISSING";
/** render-core's notice for a report past its cap or refused. */
const E_MODULE_DIAGNOSTIC = "E-MODULE-DIAGNOSTIC";

/** A frame's diagnostics from `exit-call`, attributed (DEC-20 D2) as
 *  module-host's `attribute_frame` does. */
export function attributeFrame(ds: readonly WitDiagnostic[], moduleId: string): Diagnostic[] {
  return ds.map((d) =>
    fromWit(d, d.code === E_MODULE_DIAGNOSTIC || d.code === W_TX_MISSING ? "render-core" : `module:${moduleId}`),
  );
}

/** render-core's errors from a thrown `err`, or `null` for a trap. */
export function renderCoreErrors(e: unknown, entry: string | null): Diagnostic[] | null {
  if (!hasPayload(e)) {
    return null;
  }
  const p = e.payload;
  const list = Array.isArray(p) ? (p as WitDiagnostic[]) : [p as WitDiagnostic];
  return list.map((d) => {
    const x = fromWit(d, "render-core");
    return x.entry === null && entry !== null ? { ...x, entry } : x;
  });
}

// --- Output checks (module-host's `check_aux_name`, `output_over_caps`) ---

const RESERVED = ["index.html", "index.json", "fragments.json"];
const AUX_EXT = [".xml", ".json", ".txt"];

/** Why `name` isn't an aux file name, or `null`: one segment, `.xml`,
 *  `.json` or `.txt`, never a name the host writes (04 M8, T4.3). The
 *  build applies the full `SafePath` rules too. */
export function auxNameProblem(name: string): string | null {
  // eslint-disable-next-line no-control-regex
  if (name === "" || name === "." || name === ".." || /[\\:\u0000-\u001f\u007f]/u.test(name)) {
    return `${JSON.stringify(name)} isn't a safe path`;
  }
  if (name.includes("/")) {
    return `${JSON.stringify(name)} isn't one path segment`;
  }
  if (RESERVED.includes(name.toLowerCase())) {
    return `${JSON.stringify(name)} is a name the host writes`;
  }
  if (!AUX_EXT.some((x) => name.length > x.length && name.endsWith(x))) {
    return `${JSON.stringify(name)} doesn't end in .xml, .json or .txt`;
  }
  return null;
}

const utf8 = new TextEncoder();

export function outputProblems(o: WitOutput, moduleId: string, instance: string): Diagnostic[] {
  const out: Diagnostic[] = [];
  for (const [name] of o.auxFiles) {
    const p = auxNameProblem(name);
    if (p !== null) {
      out.push(hostError("E-AUX-NAME", `${moduleId} returned an aux file ${p}`, null));
    }
  }
  if (out.length > 0) {
    return out;
  }
  const refuse = (what: string): Diagnostic =>
    hostError("E-BUDGET", `${moduleId} (${instance}) returned ${what}`, null);
  const mib = (n: number): number => n / (1024 * 1024);
  const main = o.page === null || o.page === undefined ? 0 : utf8.encode(o.page.main).length;
  if (main > MAX_OUTPUT_MAIN_BYTES) {
    out.push(refuse(`a page part of ${String(main)} bytes; the limit is ${String(mib(MAX_OUTPUT_MAIN_BYTES))} MiB`));
  }
  if (o.auxFiles.length > MAX_AUX_FILES) {
    out.push(refuse(`${String(o.auxFiles.length)} aux files; the limit is ${String(MAX_AUX_FILES)}`));
  }
  let total = main;
  for (const [name, data] of o.auxFiles) {
    total += data.length;
    if (data.length > MAX_AUX_FILE_BYTES) {
      out.push(
        refuse(
          `the aux file ${JSON.stringify(name)} of ${String(data.length)} bytes; the limit is ${String(mib(MAX_AUX_FILE_BYTES))} MiB`,
        ),
      );
    }
  }
  if (total > MAX_OUTPUT_BYTES) {
    out.push(refuse(`${String(total)} bytes in all; the limit is ${String(mib(MAX_OUTPUT_BYTES))} MiB`));
  }
  return out;
}

// --- Frames ---

/** A module ready to run: its id, the code of its renderer's owner (the
 *  nearest in its chain with one), that owner's imports, and the loaded
 *  module after the owner, as module-host's `load` builds it. */
export interface Loaded {
  readonly id: string;
  readonly deadlineMs: number;
  readonly glue: GlueUrls;
  readonly imports: readonly string[];
  readonly parent: Loaded | null;
}

/** Why a module can't be loaded, as the server says it (engine's
 *  `chain`: `E-MODULE-LOCK`, `E-MODULE-CHAIN`). */
export interface LoadError {
  readonly code: string;
  readonly message: string;
}

/** Resolves module `id` from the bundle (every module the lock resolves),
 *  or says why it can't. */
export function load(modules: ReadonlyMap<string, BundleModule>, id: string): Loaded | LoadError {
  const head = modules.get(id);
  if (head === undefined) {
    return { code: "E-MODULE-LOCK", message: `${id} isn't in the site lock` };
  }
  const chain: BundleModule[] = [];
  const seen = new Set<string>();
  let m = head;
  for (;;) {
    if (seen.has(m.id)) {
      return { code: "E-MODULE-CHAIN", message: `${id}'s chain loops at ${m.id}` };
    }
    seen.add(m.id);
    chain.push(m);
    if (m.parent === null) {
      break;
    }
    const next = modules.get(m.parent.id);
    if (next === undefined || next.version !== m.parent.version) {
      return { code: "E-MODULE-LOCK", message: `${m.parent.id} ${m.parent.version} isn't in the site lock` };
    }
    m = next;
  }
  const k = chain.findIndex((m) => m.glue !== null);
  const owner = chain[k];
  if (owner === undefined || owner.glue === null) {
    return { code: "E-MODULE-CHAIN", message: `no module in ${id}'s chain has a renderer` };
  }
  const after = chain[k + 1];
  let parent: Loaded | null = null;
  if (after !== undefined) {
    const p = load(modules, after.id);
    if (!("glue" in p)) {
      return p;
    }
    parent = p;
  }
  return { id: head.id, deadlineMs: head["deadline-ms"], glue: owner.glue, imports: owner.imports, parent };
}

/** One top-level call's state. */
export interface Call {
  readonly instance: string;
  readonly stack: string[];
  readonly diagnostics: Diagnostic[];
  /** Every core instance the call created, for the memory check. */
  readonly instances: WebAssembly.Instance[];
  /** The first `content.annotated` numbers, for the margin UI. */
  numbers: string | null;
  /** Bytes returned to the call's modules so far ([`returnedBytes`]). */
  returned: number;
}

export interface HostOptions {
  readonly rc: () => RenderCoreExports;
  readonly code: CodeSource;
  /** A frame was entered (its module) or left (`null`). */
  readonly onFrame?: (module: string | null) => void;
  /** render-core trapped: rebuild it before the next call. */
  readonly onRenderCoreTrap: () => void;
  /** The return cap; tests lower it. Default [`MAX_RETURN_BYTES`]. */
  readonly returnLimit?: number;
}

const PACKAGE = "site:module/";

/** The UTF-8 length of `s`, as jco encodes it (a lone surrogate becomes
 *  U+FFFD, three bytes). */
function utf8Length(s: string): number {
  let n = 0;
  for (let i = 0; i < s.length; i += 1) {
    const c = s.charCodeAt(i);
    if (c < 0x80) {
      n += 1;
    } else if (c < 0x800) {
      n += 2;
    } else if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
      const d = s.charCodeAt(i + 1);
      if (d >= 0xdc00 && d <= 0xdfff) {
        n += 4;
        i += 1;
      } else {
        n += 3;
      }
    } else {
      n += 3;
    }
  }
  return n;
}

/** The bytes a value carries into a module (04 M9): the UTF-8 length of
 *  every string and the length of every byte list, as module-host's
 *  `Returned` counts them. jco gives an enum case as a string, so enum
 *  names count here too: a few bytes more than the server counts, never
 *  fewer. */
export function returnedBytes(v: unknown): number {
  if (typeof v === "string") {
    return utf8Length(v);
  }
  if (ArrayBuffer.isView(v)) {
    return v.byteLength;
  }
  if (Array.isArray(v)) {
    let n = 0;
    for (const x of v as unknown[]) {
      n += returnedBytes(x);
    }
    return n;
  }
  if (typeof v === "object" && v !== null) {
    let n = 0;
    for (const x of Object.values(v)) {
      n += returnedBytes(x);
    }
    return n;
  }
  return 0;
}

export class ModuleHost {
  readonly #o: HostOptions;

  constructor(options: HostOptions) {
    this.#o = options;
  }

  /** Runs `f` on a fresh instance of `m`'s renderer in a frame (01 §4.4):
   *  `enter-call`, `f`, `exit-call`. A module's `err` passes through as
   *  thrown data; a trap becomes [`Stopped`]. */
  frame<T>(call: Call, m: Loaded, f: (r: RendererExports["renderer"]) => T): T {
    const rc = this.#o.rc();
    call.stack.push(m.id);
    this.#o.onFrame?.(m.id);
    try {
      this.#guardRc(() => {
        rc.snapshot.enterCall({ moduleId: m.id, instance: call.instance });
      });
      const exports = this.#instantiate(call, m) as RendererExports;
      return f(exports.renderer);
    } catch (e) {
      if (hasPayload(e) || e instanceof Stopped) {
        throw e;
      }
      throw new Stopped(
        hostError(
          "E-MODULE-TRAP",
          `module ${m.id} stopped while rendering ${call.instance}: ${e instanceof Error ? e.message : String(e)}`,
          null,
        ),
      );
    } finally {
      call.stack.pop();
      this.#o.onFrame?.(null);
      try {
        call.diagnostics.push(...attributeFrame(rc.snapshot.exitCall(), m.id));
      } catch {
        // render-core is gone; the call has already stopped.
        this.#o.onRenderCoreTrap();
      }
    }
  }

  /** Counts `v` against the call's return cap; past it the call stops
   *  with `E-BUDGET-RETURN`, as module-host's `charge` does. */
  #charge(call: Call, m: Loaded, v: unknown): void {
    call.returned += returnedBytes(v);
    const limit = this.#o.returnLimit ?? MAX_RETURN_BYTES;
    if (call.returned > limit) {
      throw new Stopped(
        hostError(
          "E-BUDGET-RETURN",
          `module ${m.id} received more than ${String(limit)} bytes from the host while rendering ${call.instance}`,
          null,
        ),
      );
    }
  }

  #guardRc<T>(f: () => T): T {
    try {
      return f();
    } catch (e) {
      if (!hasPayload(e)) {
        this.#o.onRenderCoreTrap();
      }
      throw e;
    }
  }

  /** render-core's interface for a module: each function passed through,
   *  a trap marking render-core poisoned, and what it returns (an `err`'s
   *  payload too) counted against the return cap. */
  #through(iface: Fns, call: Call, name: string, m: Loaded): Fns {
    const out: Fns = {};
    for (const [fname, fn] of Object.entries(iface)) {
      if (typeof fn !== "function") {
        continue;
      }
      out[fname] = (...args: never[]) => {
        let r: unknown;
        try {
          r = this.#guardRc(() => fn(...args));
        } catch (e) {
          if (hasPayload(e)) {
            this.#charge(call, m, e.payload);
          }
          throw e;
        }
        this.#charge(call, m, r);
        if (name === "content" && fname === "annotated" && call.numbers === null) {
          const numbers = (r as { numbers?: unknown }).numbers;
          if (typeof numbers === "string") {
            call.numbers = numbers;
          }
        }
        return r;
      };
    }
    return out;
  }

  #instantiate(call: Call, m: Loaded): unknown {
    const rc = this.#o.rc();
    const provided: Record<string, object> = {
      content: this.#through(rc.content, call, "content", m),
      site: this.#through(rc.site, call, "site", m),
      assets: this.#through(rc.assets, call, "assets", m),
      transclusion: this.#through(rc.transclusion, call, "transclusion", m),
      diagnostics: this.#through(rc.diagnostics, call, "diagnostics", m),
      parent: this.#parent(call, m),
    };
    // Only what the manifest asks for (01 §4.2); `types` has no functions.
    const imports: Record<string, object> = { [`${PACKAGE}types`]: {} };
    for (const key of m.imports) {
      const iface = key.startsWith(PACKAGE) ? provided[key.slice(PACKAGE.length)] : undefined;
      if (iface !== undefined) {
        imports[key] = iface;
      }
    }
    const glue = this.#o.code.glue(m.glue.js);
    return glue.instantiate(
      (name) => {
        const url = m.glue.core[name];
        if (url === undefined) {
          throw new Error(`the glue asked for ${name}, which the bundle doesn't list`);
        }
        return this.#o.code.core(url);
      },
      imports,
      (module, imp) => {
        const inst = new WebAssembly.Instance(module, imp);
        call.instances.push(inst);
        return inst;
      },
    );
  }

  /** `parent.*` (DEC-9): the parent's renderer in a fresh instance of its
   *  own, or a refusal as data. Over-depth and re-entry are kept as host
   *  errors too, so a module that drops the refusal still fails; a root's
   *  missing parent isn't (falling back is legitimate, 01 §4.2). */
  #parent(call: Call, m: Loaded): object {
    const refusal = (code: string, message: string, record: boolean): WitDiagnostic => {
      if (record) {
        call.diagnostics.push(hostError(code, message, call.instance));
      }
      return { severity: "error", code, message, entry: call.instance };
    };
    const run = <T>(f: (r: RendererExports["renderer"]) => T, refused: (d: WitDiagnostic) => T): T => {
      const p = m.parent;
      if (p === null) {
        return refused(refusal("E-MODULE-NO-PARENT", `${m.id} called parent.* but has no parent`, false));
      }
      if (call.stack.includes(p.id)) {
        return refused(
          refusal(
            "E-MODULE-CHAIN",
            `${p.id} is already running in this call; a module never re-enters itself`,
            true,
          ),
        );
      }
      if (call.stack.length >= MAX_CHAIN_DEPTH) {
        return refused(
          refusal(
            "E-MODULE-DEPTH",
            `calling ${p.id} would make the chain ${String(call.stack.length + 1)} deep; at most ${String(MAX_CHAIN_DEPTH)} are allowed`,
            true,
          ),
        );
      }
      // A parent's result counts against the cap; a refusal, built by the
      // host, doesn't (module-host's `parent_call`).
      const v = this.frame(call, p, f);
      this.#charge(call, m, v);
      return v;
    };
    return {
      describe: () => run((r) => r.describe(), () => "null"),
      validate: (inst: WitInstance) => run((r) => r.validate(inst), (d) => [d]),
      render: (inst: WitInstance) =>
        run(
          (r) => r.render(inst),
          (d) => {
            throw new Refusal([d]);
          },
        ),
    };
  }

  /** The module's returned errors, at most [`MAX_MODULE_DIAGNOSTICS`],
   *  skipping any the host already reported (module-host's
   *  `merge_module_diags`). */
  static mergeModuleErrors(call: Call, ds: readonly WitDiagnostic[], moduleId: string): void {
    let kept = 0;
    let dropped = 0;
    for (const d of ds) {
      if (call.diagnostics.some((h) => h.origin === "host" && h.code === d.code && h.message === d.message)) {
        continue;
      }
      if (kept === MAX_MODULE_DIAGNOSTICS) {
        dropped += 1;
        continue;
      }
      kept += 1;
      call.diagnostics.push(fromWit(d, `module:${moduleId}`));
    }
    if (dropped > 0) {
      call.diagnostics.push(
        hostError(
          E_MODULE_DIAGNOSTIC,
          `module ${moduleId} returned ${String(dropped)} more diagnostics than the ${String(MAX_MODULE_DIAGNOSTICS)} allowed; they were dropped`,
          null,
        ),
      );
    }
  }
}

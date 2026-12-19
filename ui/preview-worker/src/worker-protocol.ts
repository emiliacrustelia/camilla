// Messages between `PreviewClient` (the editor's main thread) and the
// preview worker (01 §7.1–§7.3), and the preview bundle they share. Both
// ends are the editor's own code; module code runs only inside wasm.

/** A diagnostic as the editor shows it (01 §3.1; DEC-20 D2): WIT's fields
 *  plus who reported it, `render-core`, `module:<id>` or `host`. */
export interface Diagnostic {
  readonly severity: "error" | "warning" | "info";
  readonly code: string;
  readonly message: string;
  readonly entry: string | null;
  readonly part: string | null;
  readonly field: string | null;
  readonly range: readonly [number, number] | null;
  readonly origin: string;
}

/** A component's browser code under the capability prefix: its jco glue
 *  and its core wasm files by the name the glue asks for. */
export interface GlueUrls {
  readonly js: string;
  readonly core: Readonly<Record<string, string>>;
}

/** A file the bundle serves by key (`lib:<owner>/<file>`). */
export interface KeyedUrl {
  readonly key: string;
  readonly url: string;
}

/** One module the lock resolves (`GET /api/v1/preview/bundle`). */
export interface BundleModule {
  readonly id: string;
  readonly version: string;
  /** The package's sha256, the lock's value. */
  readonly sha256: string;
  readonly parent: { readonly id: string; readonly version: string } | null;
  /** Its `capabilities.imports`, as the glue keys them
   *  (`site:module/content`). */
  readonly imports: readonly string[];
  /** The effective `limits.deadline-ms` (01 §4.3). */
  readonly "deadline-ms": number;
  /** `null` for a module without its own renderer: the nearest
   *  ancestor's runs (01 §2.4). */
  readonly glue: GlueUrls | null;
  /** The effective manifest's library files, ancestors first. */
  readonly libraries: readonly KeyedUrl[];
  readonly editor: unknown;
}

/** `GET /api/v1/preview/bundle` (01 §6.2, §7.1). */
export interface Bundle {
  /** `/p/<cap>/`. */
  readonly prefix: string;
  readonly rev: string;
  readonly "render-core": { readonly wasm: string; readonly glue: GlueUrls };
  readonly modules: readonly BundleModule[];
  /** The page runtime's scripts and KaTeX (phase 18; empty until then). */
  readonly runtime: readonly KeyedUrl[];
  readonly katex: KeyedUrl | null;
}

/** Compiled core modules by URL; structured-cloneable, so a respawned
 *  worker needn't compile again (01 §7.3). A URL names its file's hash. */
export type Compiled = Record<string, WebAssembly.Module>;

export type ToWorker =
  | { readonly t: "init"; readonly bundle: Bundle; readonly compiled: Compiled }
  /** The editor snapshot's JSON text; the worker loads it as `preview`. */
  | { readonly t: "load"; readonly snapshot: string }
  /** A snapshot delta's JSON text (`{"version": 1, "ops": [...]}`). */
  | { readonly t: "delta"; readonly delta: string }
  | { readonly t: "render"; readonly gen: number; readonly id: string };

export type FromWorker =
  /** Init is done: what it compiled, for the client to keep. */
  | { readonly t: "ready"; readonly compiled: Compiled }
  /** Init failed; the worker is useless. */
  | { readonly t: "fatal"; readonly message: string }
  /** A snapshot load or a delta finished. */
  | { readonly t: "applied"; readonly ok: boolean; readonly diagnostics: readonly Diagnostic[] }
  /** A render began: its effective deadline, for the watchdog. */
  | { readonly t: "started"; readonly gen: number; readonly deadlineMs: number }
  /** A module frame was entered (its id) or left (`null`), so the
   *  watchdog can name the module that ran out of time. */
  | { readonly t: "frame"; readonly gen: number; readonly module: string | null }
  | {
      readonly t: "rendered";
      readonly gen: number;
      readonly id: string;
      readonly html: string;
      /** The page's folder from the site root (`blog/x/`). */
      readonly path: string;
      readonly diagnostics: readonly Diagnostic[];
      /** `content.annotated`'s numbers, for the margin UI (spec §4.2). */
      readonly numbers: string | null;
    }
  | {
      readonly t: "failed";
      readonly gen: number;
      readonly id: string;
      readonly diagnostics: readonly Diagnostic[];
    }
  /** A memory went past its limit after a call (`E-BUDGET-MEMORY`); the
   *  worker must be replaced. */
  | { readonly t: "over-memory"; readonly gen: number | null; readonly bytes: number }
  /** render-core trapped and couldn't be rebuilt; the worker must be
   *  replaced. */
  | { readonly t: "broken"; readonly gen: number | null; readonly message: string };

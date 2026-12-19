// `PreviewClient`: the editor's handle on the preview worker (01 §7.1–§7.3;
// E5; 04 T3.6; phase 15 decision F).
//
// - Local edits and feed deltas go to the worker as they come; the render
//   they cause is debounced (~100 ms) and generation-numbered, and a result
//   older than the latest request is dropped. One render is in flight at a
//   time; requests made meanwhile collapse into the next one.
// - The watchdog: the worker answers its messages in order, so the client
//   times the oldest unanswered one: compiling everything 60 s, a snapshot
//   load and each delta replayed after a respawn 10 s, a live delta 2 s,
//   and a render its module's deadline from when the worker says it began
//   (10 s until then). Past it, the worker is terminated and respawned with
//   the snapshot, after a backoff of 250 ms doubling to 8 s that a
//   successful render resets. A memory over its limit, and a message from
//   the worker that can't be read, respawn it the same way. The render
//   that failed isn't retried: the next change asks again.
// - A new worker compiles its own modules: none comes to the page, whose
//   CSP allows no wasm (phase 15 CONFLICT D).
// - Nothing here waits on the server (E5): the host fetches the snapshot
//   and feeds deltas; the worker never sees the session token.

import { Backoff, MAX_DEADLINE_MS, RENDER_CORE_DEADLINE_MS, deadlineMs, utf8Length } from "./budget";
import type { Bundle, Diagnostic, FromWorker, ToWorker } from "./worker-protocol";

/** The debounce before a render (01 §7.2). */
export const DEBOUNCE_MS = 100;
/** How long the worker may take to compile and instantiate everything. */
export const BOOT_TIMEOUT_MS = 60_000;
/** Kept for a respawn: at most this many deltas, or bytes of them, after
 *  the snapshot; past that the host is asked for a fresh snapshot. The
 *  server keeps the same (`MAX_KEPT_DELTAS`, `MAX_KEPT_DELTA_BYTES`). */
export const MAX_KEPT_DELTAS = 256;
export const MAX_KEPT_DELTA_BYTES = 32 * 1024 * 1024;

/** The subset of `Worker` the client uses, so tests can fake it. */
export interface WorkerLike {
  postMessage(message: ToWorker): void;
  terminate(): void;
  onmessage: ((e: MessageEvent<FromWorker>) => void) | null;
  onerror: ((e: Event) => void) | null;
  onmessageerror: ((e: MessageEvent) => void) | null;
}

export type PreviewResult =
  | {
      readonly ok: true;
      readonly gen: number;
      readonly id: string;
      readonly html: string;
      readonly path: string;
      readonly diagnostics: readonly Diagnostic[];
      readonly numbers: string | null;
    }
  | {
      readonly ok: false;
      readonly gen: number;
      readonly id: string;
      readonly diagnostics: readonly Diagnostic[];
    };

export type ClientProblem =
  /** The worker was replaced: why, and how long until the new one. */
  | { readonly kind: "respawn"; readonly reason: string; readonly waitMs: number }
  /** The snapshot or a delta was refused, or the log of deltas is too
   *  long: the host should fetch the snapshot and call `reload`. */
  | { readonly kind: "reload"; readonly diagnostics: readonly Diagnostic[] }
  /** The worker can't start (a compile or instantiate error). */
  | { readonly kind: "fatal"; readonly message: string };

export interface PreviewClientOptions {
  /** The worker script, `/ui/worker/preview.js`: the one path the
   *  worker CSP is sent on. */
  readonly workerUrl: string;
  readonly bundle: Bundle;
  /** The editor snapshot's JSON text (`/preview/snapshot`'s `snapshot`). */
  readonly snapshot: string;
  readonly onResult: (r: PreviewResult) => void;
  readonly onProblem?: (p: ClientProblem) => void;
  readonly debounceMs?: number;
  /** Makes a worker; a module `Worker` by default. */
  readonly spawn?: (url: string) => WorkerLike;
}

/** A message the worker still owes an answer to. */
type Owed =
  | { readonly kind: "init" | "load" | "delta"; readonly ms: number }
  | { readonly kind: "render"; readonly gen: number; readonly id: string; ms: number; started: boolean };

function hostDiagnostic(code: string, message: string, entry: string | null): Diagnostic {
  return {
    severity: "error",
    code,
    message,
    entry,
    part: null,
    field: null,
    range: null,
    origin: "host",
  };
}

function defaultSpawn(url: string): WorkerLike {
  return new Worker(url, { type: "module" }) as unknown as WorkerLike;
}

export class PreviewClient {
  readonly #o: PreviewClientOptions;
  #bundle: Bundle;
  #snapshot: string;
  #deltas: string[] = [];
  #deltaBytes = 0;

  #worker: WorkerLike | null = null;
  #owed: Owed[] = [];
  #watchdog: ReturnType<typeof setTimeout> | undefined;
  #respawnTimer: ReturnType<typeof setTimeout> | undefined;
  readonly #backoff = new Backoff();
  #fatal = false;

  #id: string | null = null;
  /** The latest render asked for. */
  #gen = 0;
  /** The modules running in the render in flight, innermost last. */
  #frames: string[] = [];
  #debounce: ReturnType<typeof setTimeout> | undefined;
  #disposed = false;

  constructor(options: PreviewClientOptions) {
    this.#o = options;
    this.#bundle = options.bundle;
    this.#snapshot = options.snapshot;
    this.#spawn();
  }

  /** Renders entry `id` now, and again after every later change. */
  open(id: string): void {
    this.#id = id;
    this.#request(0);
  }

  /** A change to the snapshot, a local edit or a feed delta from someone
   *  else (a delta's JSON text); the open entry renders again after the
   *  debounce. */
  apply(delta: string): void {
    this.#deltas.push(delta);
    this.#deltaBytes += utf8Length(delta);
    if (this.#deltas.length > MAX_KEPT_DELTAS || this.#deltaBytes > MAX_KEPT_DELTA_BYTES) {
      this.#o.onProblem?.({ kind: "reload", diagnostics: [] });
    }
    this.#post({ t: "delta", delta }, { kind: "delta", ms: RENDER_CORE_DEADLINE_MS });
    this.#request(this.#o.debounceMs ?? DEBOUNCE_MS);
  }

  /** A fresh snapshot (a `rev` gap, `{reset: true}`, or a `reload`
   *  problem); the open entry renders again at once. */
  reload(snapshot: string): void {
    this.#snapshot = snapshot;
    this.#deltas = [];
    this.#deltaBytes = 0;
    this.#post({ t: "load", snapshot }, { kind: "load", ms: MAX_DEADLINE_MS });
    this.#request(0);
  }

  /** New module code (a module installed, linked or removed): a new
   *  worker for the new bundle. */
  replaceBundle(bundle: Bundle, snapshot: string): void {
    this.#bundle = bundle;
    this.#snapshot = snapshot;
    this.#deltas = [];
    this.#deltaBytes = 0;
    this.#fatal = false;
    clearTimeout(this.#respawnTimer);
    this.#respawnTimer = undefined;
    this.#kill();
    this.#spawn();
    this.#request(0);
  }

  dispose(): void {
    this.#disposed = true;
    clearTimeout(this.#debounce);
    clearTimeout(this.#respawnTimer);
    this.#kill();
  }

  #spawn(): void {
    if (this.#disposed || this.#fatal) {
      return;
    }
    const w = (this.#o.spawn ?? defaultSpawn)(this.#o.workerUrl);
    this.#worker = w;
    this.#owed = [];
    w.onmessage = (e) => {
      if (this.#worker === w) {
        this.#fromWorker(e.data);
      }
    };
    w.onerror = () => {
      if (this.#worker === w) {
        const module = this.#frames.at(-1);
        this.#fail(
          "E-MODULE-TRAP",
          module === undefined
            ? "the preview worker stopped with an error"
            : `module ${module} stopped the preview worker with an error`,
        );
      }
    };
    // A message that can't be deserialized would otherwise vanish, and the
    // client would wait for it until the watchdog (CONFLICT D; 04 M9).
    w.onmessageerror = () => {
      if (this.#worker === w) {
        this.#fail("E-MODULE-TRAP", "a message from the preview worker couldn't be read");
      }
    };
    this.#post({ t: "init", bundle: this.#bundle }, { kind: "init", ms: BOOT_TIMEOUT_MS });
    this.#post({ t: "load", snapshot: this.#snapshot }, { kind: "load", ms: MAX_DEADLINE_MS });
    for (const delta of this.#deltas) {
      this.#post({ t: "delta", delta }, { kind: "delta", ms: MAX_DEADLINE_MS });
    }
  }

  /** Posts `m` and starts timing it if it is the oldest owed answer. While
   *  a respawn waits there is no worker: the change is in the log the next
   *  one replays. */
  #post(m: ToWorker, owed: Owed): void {
    if (this.#worker === null) {
      return;
    }
    this.#worker.postMessage(m);
    this.#owed.push(owed);
    if (this.#owed.length === 1) {
      this.#time();
    }
  }

  /** Asks for a render of the open entry after `wait` ms of quiet. */
  #request(wait: number): void {
    if (this.#id === null) {
      return;
    }
    this.#gen += 1;
    clearTimeout(this.#debounce);
    this.#debounce = setTimeout(() => {
      this.#debounce = undefined;
      this.#send();
    }, wait);
  }

  /** Sends the latest request unless a render is in flight: then it goes
   *  when that one lands (whose result is stale and dropped). */
  #send(): void {
    const id = this.#id;
    if (id === null || this.#owed.some((o) => o.kind === "render")) {
      return;
    }
    const gen = this.#gen;
    this.#post({ t: "render", gen, id }, { kind: "render", gen, id, ms: MAX_DEADLINE_MS, started: false });
  }

  #fromWorker(m: FromWorker): void {
    const head = this.#owed[0];
    switch (m.t) {
      case "ready":
        if (head?.kind === "init") {
          this.#answered();
        }
        break;
      case "fatal":
        this.#fatal = true;
        this.#kill();
        this.#o.onProblem?.({ kind: "fatal", message: m.message });
        break;
      case "applied":
        if (head?.kind === "load" || head?.kind === "delta") {
          this.#answered();
          if (!m.ok) {
            this.#o.onProblem?.({ kind: "reload", diagnostics: m.diagnostics });
          }
        }
        break;
      case "started":
        if (head?.kind === "render" && head.gen === m.gen) {
          head.started = true;
          head.ms = deadlineMs(m.deadlineMs);
          this.#frames = [];
          this.#time();
        }
        break;
      case "frame":
        if (head?.kind === "render" && head.gen === m.gen) {
          if (m.module === null) {
            this.#frames.pop();
          } else {
            this.#frames.push(m.module);
          }
        }
        break;
      case "rendered":
      case "failed":
        if (head?.kind === "render" && head.gen === m.gen) {
          this.#answered();
          if (m.t === "rendered") {
            this.#backoff.reset();
          }
          if (m.gen === this.#gen) {
            this.#o.onResult(
              m.t === "rendered"
                ? {
                    ok: true,
                    gen: m.gen,
                    id: m.id,
                    html: m.html,
                    path: m.path,
                    diagnostics: m.diagnostics,
                    numbers: m.numbers,
                  }
                : { ok: false, gen: m.gen, id: m.id, diagnostics: m.diagnostics },
            );
          } else if (this.#debounce === undefined) {
            this.#send(); // that result was stale; the latest request goes now
          }
        }
        break;
      case "broken":
        this.#fail("E-MODULE-TRAP", m.message);
        break;
      case "over-memory": {
        const render = this.#owed.find((o) => o.kind === "render");
        const what =
          render?.kind === "render" && render.gen === m.gen ? `rendering ${render.id}` : "updating the preview";
        this.#fail("E-BUDGET-MEMORY", `a memory reached ${String(m.bytes)} bytes while ${what}, past its limit`);
        break;
      }
      default:
        break;
    }
  }

  /** The head of the queue was answered: time the next one. */
  #answered(): void {
    this.#owed.shift();
    this.#time();
  }

  /** The watchdog (T3.6) on the oldest owed answer. */
  #time(): void {
    clearTimeout(this.#watchdog);
    this.#watchdog = undefined;
    const head = this.#owed[0];
    if (head === undefined) {
      return;
    }
    this.#watchdog = setTimeout(() => {
      this.#watchdog = undefined;
      this.#fail("E-BUDGET-DEADLINE", this.#overdue(head));
    }, head.ms);
  }

  #overdue(o: Owed): string {
    switch (o.kind) {
      case "init":
        return "the preview's code didn't compile in time";
      case "load":
        return "the snapshot didn't load in time";
      case "delta":
        return "a change didn't apply in time";
      case "render": {
        if (!o.started) {
          return `rendering ${o.id} didn't start in time`;
        }
        const module = this.#frames.at(-1);
        const what = `ran past its ${String(o.ms)} ms deadline`;
        return module === undefined
          ? `rendering ${o.id} ${what}`
          : `module ${module} stopped while rendering ${o.id}: it ${what}`;
      }
    }
  }

  /** Ends the render owed (if any) with `code`, then respawns after the
   *  backoff. */
  #fail(code: string, message: string): void {
    const render = this.#owed.find((o) => o.kind === "render");
    this.#kill();
    if (render?.kind === "render" && render.gen === this.#gen) {
      this.#o.onResult({
        ok: false,
        gen: render.gen,
        id: render.id,
        diagnostics: [hostDiagnostic(code, message, render.id)],
      });
    }
    const waitMs = this.#backoff.take();
    this.#o.onProblem?.({ kind: "respawn", reason: message, waitMs });
    this.#respawnTimer = setTimeout(() => {
      this.#respawnTimer = undefined;
      this.#spawn();
      // A request made since goes now; the failed one isn't retried.
      if (render?.kind !== "render" || render.gen !== this.#gen) {
        this.#send();
      }
    }, waitMs);
  }

  #kill(): void {
    clearTimeout(this.#watchdog);
    this.#watchdog = undefined;
    this.#owed = [];
    this.#frames = [];
    if (this.#worker !== null) {
      this.#worker.onmessage = null;
      this.#worker.onerror = null;
      this.#worker.terminate();
      this.#worker = null;
    }
  }
}

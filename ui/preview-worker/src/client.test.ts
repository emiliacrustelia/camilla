// PreviewClient: debounce, generations, the watchdog and respawn
// (01 §7.2, §7.3; 04 T3.6; phase 15 decision F).

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { utf8Length } from "./budget";
import {
  MAX_KEPT_DELTA_BYTES,
  PreviewClient,
  type PreviewResult,
  type ClientProblem,
  type WorkerLike,
} from "./client";
import type { Bundle, FromWorker, ToWorker } from "./worker-protocol";

const BUNDLE: Bundle = {
  prefix: "/p/cap/",
  rev: "e-1",
  "render-core": {
    wasm: "/p/cap/rc/x.wasm",
    glue: { js: "/p/cap/g/x/component.js", core: { "component.core.wasm": "/p/cap/g/x/component.core.wasm" } },
  },
  modules: [],
  runtime: [],
  katex: null,
};

class FakeWorker implements WorkerLike {
  readonly sent: ToWorker[] = [];
  terminated = false;
  onmessage: ((e: MessageEvent<FromWorker>) => void) | null = null;
  onerror: ((e: Event) => void) | null = null;
  onmessageerror: ((e: MessageEvent) => void) | null = null;

  postMessage(m: ToWorker): void {
    this.sent.push(m);
  }

  terminate(): void {
    this.terminated = true;
  }

  reply(m: FromWorker): void {
    this.onmessage?.({ data: m } as MessageEvent<FromWorker>);
  }

  /** Answers init and the load (and any replayed deltas). */
  boot(): void {
    this.reply({ t: "ready" });
    for (const m of this.sent) {
      if (m.t === "load" || m.t === "delta") {
        this.reply({ t: "applied", ok: true, diagnostics: [] });
      }
    }
  }

  renders(): Extract<ToWorker, { t: "render" }>[] {
    return this.sent.filter((m): m is Extract<ToWorker, { t: "render" }> => m.t === "render");
  }
}

function setup(): {
  client: PreviewClient;
  workers: FakeWorker[];
  results: PreviewResult[];
  problems: ClientProblem[];
} {
  const workers: FakeWorker[] = [];
  const results: PreviewResult[] = [];
  const problems: ClientProblem[] = [];
  const client = new PreviewClient({
    workerUrl: "/ui/worker/preview.js",
    bundle: BUNDLE,
    snapshot: '{"version":1,"profile":"editor"}',
    onResult: (r) => results.push(r),
    onProblem: (p) => problems.push(p),
    spawn: () => {
      const w = new FakeWorker();
      workers.push(w);
      return w;
    },
  });
  return { client, workers, results, problems };
}

function rendered(gen: number, id = "e1"): FromWorker {
  return { t: "rendered", gen, id, html: `<p>${String(gen)}</p>`, path: "e1/", diagnostics: [], numbers: null };
}

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

/** The item at `i` (negative counts from the end), which must exist. */
function nth<T>(xs: readonly T[], i: number): T {
  const x = xs.at(i);
  if (x === undefined) {
    throw new Error(`no item ${String(i)}`);
  }
  return x;
}

describe("PreviewClient", () => {
  it("01 §7.1: boots the worker with the bundle, then the snapshot", () => {
    const { workers } = setup();
    expect(workers[0]?.sent.map((m) => m.t)).toEqual(["init", "load"]);
  });

  it("01 §7.2: debounces edits (~100 ms) into one render", () => {
    const { client, workers } = setup();
    const w = nth(workers, 0);
    w.boot();
    client.open("e1");
    vi.advanceTimersByTime(0);
    expect(w.renders()).toHaveLength(1);
    w.reply({ t: "started", gen: 1, deadlineMs: 2000 });
    w.reply(rendered(1));
    client.apply('{"version":1,"ops":[1]}');
    vi.advanceTimersByTime(50);
    client.apply('{"version":1,"ops":[2]}');
    vi.advanceTimersByTime(99);
    expect(w.renders()).toHaveLength(1);
    vi.advanceTimersByTime(1);
    expect(w.renders()).toHaveLength(2);
    expect(w.sent.filter((m) => m.t === "delta")).toHaveLength(2);
  });

  it("01 §7.2: a stale result is dropped and the latest request goes", () => {
    const { client, workers, results } = setup();
    const w = nth(workers, 0);
    w.boot();
    client.open("e1");
    vi.advanceTimersByTime(0);
    client.apply('{"version":1,"ops":[]}');
    vi.advanceTimersByTime(100);
    // One render in flight: the second waits.
    expect(w.renders().map((r) => r.gen)).toEqual([1]);
    w.reply({ t: "started", gen: 1, deadlineMs: 2000 });
    w.reply(rendered(1));
    expect(results).toEqual([]);
    expect(w.renders().map((r) => r.gen)).toEqual([1, 2]);
    w.reply({ t: "applied", ok: true, diagnostics: [] });
    w.reply({ t: "started", gen: 2, deadlineMs: 2000 });
    w.reply(rendered(2));
    expect(results.map((r) => r.gen)).toEqual([2]);
  });

  it("t3_6_runaway_render_respawns: past the deadline the worker goes", () => {
    const { client, workers, results, problems } = setup();
    const w = nth(workers, 0);
    w.boot();
    client.apply('{"version":1,"ops":["d"]}');
    w.reply({ t: "applied", ok: true, diagnostics: [] });
    client.open("e1");
    vi.advanceTimersByTime(100);
    const gen = nth(w.renders(), 0).gen;
    w.reply({ t: "started", gen, deadlineMs: 2000 });
    w.reply({ t: "frame", gen, module: "t.loop" });
    vi.advanceTimersByTime(1999);
    expect(w.terminated).toBe(false);
    vi.advanceTimersByTime(1);
    expect(w.terminated).toBe(true);
    expect(results).toHaveLength(1);
    const r = nth(results, 0);
    expect(r.ok).toBe(false);
    expect(r.diagnostics[0]).toMatchObject({
      code: "E-BUDGET-DEADLINE",
      origin: "host",
      entry: "e1",
      message: "module t.loop stopped while rendering e1: it ran past its 2000 ms deadline",
    });
    expect(problems).toContainEqual(expect.objectContaining({ kind: "respawn", waitMs: 250 }));
    vi.advanceTimersByTime(249);
    expect(workers).toHaveLength(1);
    vi.advanceTimersByTime(1);
    expect(workers).toHaveLength(2);
    // The snapshot and the delta are replayed; the failed render isn't.
    expect(nth(workers, 1).sent.map((m) => m.t)).toEqual(["init", "load", "delta"]);
  });

  it("t3_6: the respawn backoff doubles to 8 s and a success resets it", () => {
    const { client, workers, problems } = setup();
    const waits: number[] = [];
    for (let i = 0; i < 7; i += 1) {
      const w = nth(workers, -1);
      w.boot();
      client.open("e1");
      vi.advanceTimersByTime(0);
      const gen = nth(w.renders(), -1).gen;
      w.reply({ t: "started", gen, deadlineMs: 10 });
      vi.advanceTimersByTime(10);
      const p = problems.at(-1);
      waits.push(p?.kind === "respawn" ? p.waitMs : -1);
      vi.advanceTimersByTime(p?.kind === "respawn" ? p.waitMs : 0);
    }
    expect(waits).toEqual([250, 500, 1000, 2000, 4000, 8000, 8000]);
    const w = nth(workers, -1);
    w.boot();
    client.open("e1");
    vi.advanceTimersByTime(0);
    const gen = nth(w.renders(), -1).gen;
    w.reply({ t: "started", gen, deadlineMs: 10 });
    w.reply(rendered(gen));
    client.open("e1");
    vi.advanceTimersByTime(0);
    const next = nth(w.renders(), -1).gen;
    w.reply({ t: "started", gen: next, deadlineMs: 10 });
    vi.advanceTimersByTime(10);
    const p = problems.at(-1);
    expect(p?.kind === "respawn" ? p.waitMs : -1).toBe(250);
  });

  it("t3_6_memory_over_budget: E-BUDGET-MEMORY and a respawn", () => {
    const { client, workers, results, problems } = setup();
    const w = nth(workers, 0);
    w.boot();
    client.open("e1");
    vi.advanceTimersByTime(0);
    w.reply({ t: "started", gen: 1, deadlineMs: 2000 });
    w.reply({ t: "over-memory", gen: 1, bytes: 300 * 1024 * 1024 });
    expect(w.terminated).toBe(true);
    expect(results[0]?.diagnostics[0]?.code).toBe("E-BUDGET-MEMORY");
    expect(problems[0]?.kind).toBe("respawn");
  });

  it("decision F: a render that never starts gets 10 s", () => {
    const { client, workers, results } = setup();
    const w = nth(workers, 0);
    w.boot();
    client.open("e1");
    vi.advanceTimersByTime(0);
    vi.advanceTimersByTime(9_999);
    expect(w.terminated).toBe(false);
    vi.advanceTimersByTime(1);
    expect(w.terminated).toBe(true);
    expect(results[0]?.diagnostics[0]?.message).toBe("rendering e1 didn't start in time");
  });

  it("decision F: a snapshot load gets 10 s, a live delta 2 s", () => {
    const { client, workers } = setup();
    const w = nth(workers, 0);
    w.reply({ t: "ready" });
    vi.advanceTimersByTime(9_999);
    expect(w.terminated).toBe(false);
    w.reply({ t: "applied", ok: true, diagnostics: [] });
    client.apply('{"version":1,"ops":[]}');
    vi.advanceTimersByTime(1_999);
    expect(w.terminated).toBe(false);
    vi.advanceTimersByTime(1);
    expect(w.terminated).toBe(true);
  });

  it("decision F: a render's deadline is the manifest's, clamped to 10 s", () => {
    // A worker that reports 60 s is still stopped at 10 s, like the
    // server (security re-review nit).
    const { client, workers } = setup();
    const w = nth(workers, 0);
    w.boot();
    client.open("e1");
    vi.advanceTimersByTime(0);
    const gen = nth(w.renders(), 0).gen;
    w.reply({ t: "started", gen, deadlineMs: 60_000 });
    vi.advanceTimersByTime(9_999);
    expect(w.terminated).toBe(false);
    vi.advanceTimersByTime(1);
    expect(w.terminated).toBe(true);
  });

  it("04 M9: kept deltas are counted in UTF-8 bytes, as jco sends them", () => {
    expect(utf8Length("a\u00e9\u20ac\u{1f600}\ud800")).toBe(1 + 2 + 3 + 4 + 3);
    // One delta just over the cap in UTF-8 bytes, though its UTF-16 length
    // is a third of that: the host is asked to reload.
    const count = Math.floor(MAX_KEPT_DELTA_BYTES / 3) + 1;
    const wide = setup();
    nth(wide.workers, 0).boot();
    wide.client.apply("\u20ac".repeat(count));
    expect(wide.problems).toContainEqual({ kind: "reload", diagnostics: [] });
    // The same length in ASCII is under it.
    const narrow = setup();
    nth(narrow.workers, 0).boot();
    narrow.client.apply("a".repeat(count));
    expect(narrow.problems).toEqual([]);
  });

  it("01 §7.2: a refused delta asks the host for the snapshot", () => {
    const { client, workers, problems } = setup();
    const w = nth(workers, 0);
    w.boot();
    client.apply('{"version":1,"ops":["bad"]}');
    w.reply({
      t: "applied",
      ok: false,
      diagnostics: [
        {
          severity: "error",
          code: "E-SNAPSHOT",
          message: "x",
          entry: null,
          part: null,
          field: null,
          range: null,
          origin: "render-core",
        },
      ],
    });
    expect(problems[0]).toMatchObject({ kind: "reload" });
    client.reload('{"version":1,"profile":"editor","entries":[]}');
    expect(w.sent.at(-1)).toEqual({ t: "load", snapshot: '{"version":1,"profile":"editor","entries":[]}' });
  });

  it("CONFLICT D: a respawned worker gets the bundle only, and compiles its own modules", () => {
    // Firefox checks the page's CSP, which allows no wasm (04 M3), when the
    // page receives a compiled module: nothing compiled crosses the page.
    const { client, workers } = setup();
    const w = nth(workers, 0);
    expect(w.sent[0]).toStrictEqual({ t: "init", bundle: BUNDLE });
    w.reply({ t: "ready" });
    w.reply({ t: "over-memory", gen: null, bytes: 1 });
    vi.advanceTimersByTime(250);
    expect(nth(workers, 1).sent[0]).toStrictEqual({ t: "init", bundle: BUNDLE });
    client.dispose();
    expect(nth(workers, 1).terminated).toBe(true);
  });

  it("CONFLICT D: a message from the worker that can't be read fails the render and respawns", () => {
    const { client, workers, results, problems } = setup();
    const w = nth(workers, 0);
    w.boot();
    client.open("e1");
    vi.advanceTimersByTime(0);
    w.reply({ t: "started", gen: 1, deadlineMs: 2000 });
    w.onmessageerror?.({} as MessageEvent);
    expect(w.terminated).toBe(true);
    expect(results.map((r) => [r.ok, r.ok ? null : r.diagnostics[0]?.code])).toEqual([[false, "E-MODULE-TRAP"]]);
    expect(problems).toEqual([
      { kind: "respawn", reason: "a message from the preview worker couldn't be read", waitMs: 250 },
    ]);
    vi.advanceTimersByTime(250);
    expect(nth(workers, 1).sent[0]).toStrictEqual({ t: "init", bundle: BUNDLE });
    // A late event from the old worker changes nothing.
    w.onmessageerror?.({} as MessageEvent);
    expect(problems).toHaveLength(1);
  });

  it("a worker that can't start is not respawned", () => {
    const { client, workers, problems } = setup();
    nth(workers, 0).reply({ t: "fatal", message: "no wasm" });
    expect(problems).toEqual([{ kind: "fatal", message: "no wasm" }]);
    client.open("e1");
    vi.advanceTimersByTime(60_000);
    expect(workers).toHaveLength(1);
  });
});

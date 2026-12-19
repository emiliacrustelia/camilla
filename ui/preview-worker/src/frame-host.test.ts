// The frame host's handshake and frame lifecycle (01 §7.4; 04 M4, T3.1,
// T3.5), over stub windows, iframes and ports: the unit tests run in Node,
// with no DOM package (04 M21).

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { FrameHost, type FrameProblem, HELLO, MAX_RECREATIONS } from "./frame-host";
import type { ToFrame } from "./frame-protocol";

const ORIGIN = "http://127.0.0.1:4000";
const PREFIX = "/p/cap/";

class FakePort {
  onmessage: ((m: MessageEvent<unknown>) => void) | null = null;
  readonly sent: ToFrame[] = [];
  closed = false;
  postMessage(m: ToFrame): void {
    this.sent.push(m);
  }
  close(): void {
    this.closed = true;
  }
  /** The frame sends `data` over the channel. */
  send(data: unknown): void {
    this.onmessage?.({ data } as MessageEvent<unknown>);
  }
}

class FakeIframe {
  readonly attrs = new Map<string, string>();
  contentWindow: object | null = {};
  hidden = false;
  src = "";
  removed = false;
  #onLoad: (() => void) | null = null;
  setAttribute(k: string, v: string): void {
    this.attrs.set(k, v);
  }
  addEventListener(type: string, f: () => void): void {
    if (type === "load") {
      this.#onLoad = f;
    }
  }
  remove(): void {
    this.removed = true;
  }
  load(): void {
    this.#onLoad?.();
  }
}

interface World {
  host: FrameHost;
  frames: FakeIframe[];
  focus: string[];
  navigate: string[];
  problems: FrameProblem[];
  shown: number;
  opened: unknown[][];
  /** Posts a window message, as a frame's `parent.postMessage` would. */
  post: (e: { source: unknown; origin: string; ports: FakePort[]; data: unknown }) => void;
  /** The frame at `i` says hello correctly; returns its port. */
  hello: (i: number) => FakePort;
}

let world: World;

function nonceOf(f: FakeIframe): string {
  return f.src.slice(f.src.indexOf("#") + 1);
}

beforeEach(() => {
  let listener: ((e: MessageEvent<unknown>) => void) | null = null;
  const frames: FakeIframe[] = [];
  const opened: unknown[][] = [];
  vi.stubGlobal("window", {
    addEventListener: (_t: string, f: (e: MessageEvent<unknown>) => void) => {
      listener = f;
    },
    removeEventListener: () => {
      listener = null;
    },
    open: (...a: unknown[]) => {
      opened.push(a);
      return null;
    },
  });
  vi.stubGlobal("document", {
    createElement: () => {
      const f = new FakeIframe();
      frames.push(f);
      return f;
    },
  });
  let n = 0;
  const w: World = {
    host: undefined as unknown as FrameHost,
    frames,
    focus: [],
    navigate: [],
    problems: [],
    shown: 0,
    opened,
    post: (e) => listener?.(e as unknown as MessageEvent<unknown>),
    hello: (i) => {
      const f = frames[i];
      if (f === undefined) {
        throw new Error(`no frame ${String(i)}`);
      }
      const port = new FakePort();
      w.post({ source: f.contentWindow, origin: "null", ports: [port], data: { type: HELLO, nonce: nonceOf(f) } });
      return port;
    },
  };
  w.host = new FrameHost({
    container: { append: () => undefined } as unknown as HTMLElement,
    prefix: PREFIX,
    origin: ORIGIN,
    nonce: () => `nonce${String(++n)}`,
    onFocusField: (f) => w.focus.push(f),
    onNavigate: (p) => w.navigate.push(p),
    onProblem: (p) => w.problems.push(p),
    onShown: () => {
      w.shown += 1;
    },
  });
  world = w;
});

afterEach(() => {
  world.host.dispose();
  vi.unstubAllGlobals();
});

/** Shows a page and completes frame `i`'s handshake and `shown`. */
function showAndSwap(i: number): FakePort {
  world.host.show(`<p>${String(i)}</p>`);
  const port = world.hello(i);
  port.send({ type: "shown" });
  return port;
}

describe("FrameHost", () => {
  it("m4_frame_is_sandboxed_on_frame_html_with_a_nonce", () => {
    world.host.show("<p>x</p>");
    const f = world.frames[0];
    expect(f?.attrs.get("sandbox")).toBe("allow-scripts");
    expect(f?.attrs.get("referrerpolicy")).toBe("no-referrer");
    expect(f?.src).toBe(`${PREFIX}frame.html#nonce1`);
    expect(f?.hidden).toBe(true);
  });

  it("m4_hello_from_the_pending_frame_gets_the_page", () => {
    world.host.show("<p>x</p>");
    const port = world.hello(0);
    expect(port.sent).toEqual([{ type: "render", html: "<p>x</p>", media: [] }]);
  });

  it("m4_hello_is_refused_from_another_source_origin_nonce_or_port_count", () => {
    world.host.show("<p>x</p>");
    const f = world.frames[0];
    if (f === undefined) {
      throw new Error("no frame");
    }
    const hello = { type: HELLO, nonce: "nonce1" };
    const tries: { source: unknown; origin: string; ports: FakePort[]; data: unknown }[] = [
      { source: {}, origin: "null", ports: [new FakePort()], data: hello },
      { source: null, origin: "null", ports: [new FakePort()], data: hello },
      { source: f.contentWindow, origin: ORIGIN, ports: [new FakePort()], data: hello },
      { source: f.contentWindow, origin: "null", ports: [new FakePort()], data: { type: HELLO, nonce: "nonce2" } },
      { source: f.contentWindow, origin: "null", ports: [new FakePort()], data: { ...hello, extra: 1 } },
      { source: f.contentWindow, origin: "null", ports: [], data: hello },
      { source: f.contentWindow, origin: "null", ports: [new FakePort(), new FakePort()], data: hello },
    ];
    for (const t of tries) {
      world.post(t);
    }
    for (const t of tries) {
      for (const p of t.ports) {
        expect(p.sent).toEqual([]);
        expect(p.onmessage).toBeNull();
      }
    }
    // The real hello still works afterwards.
    expect(world.hello(0).sent).toHaveLength(1);
  });

  it("m4_a_hello_with_no_source_is_refused_when_the_frame_has_no_window", () => {
    world.host.show("<p>x</p>");
    const f = world.frames[0];
    if (f === undefined) {
      throw new Error("no frame");
    }
    // An iframe that is detached has no window, and a hello with no source
    // must not match it (security re-review nit).
    f.contentWindow = null;
    const port = new FakePort();
    world.post({ source: null, origin: "null", ports: [port], data: { type: HELLO, nonce: nonceOf(f) } });
    expect(port.sent).toEqual([]);
    expect(port.onmessage).toBeNull();
    f.contentWindow = {};
    expect(world.hello(0).sent).toHaveLength(1);
  });

  it("m4_only_the_first_hello_counts", () => {
    world.host.show("<p>x</p>");
    const first = world.hello(0);
    const second = world.hello(0);
    expect(first.sent).toHaveLength(1);
    expect(second.sent).toEqual([]);
    expect(second.onmessage).toBeNull();
  });

  it("t3_5_only_shown_counts_from_a_pending_frame", () => {
    world.host.show("<p>x</p>");
    const port = world.hello(0);
    port.send({ type: "navigate", path: "blog/" });
    port.send({ type: "focus-field", field: "body" });
    port.send({ type: "open-link", href: "https://example.org/" });
    expect(world.navigate).toEqual([]);
    expect(world.focus).toEqual([]);
    expect(world.opened).toEqual([]);
    port.send({ type: "shown" });
    expect(world.shown).toBe(1);
    expect(world.frames[0]?.hidden).toBe(false);
    port.send({ type: "navigate", path: "blog/" });
    port.send({ type: "focus-field", field: "body" });
    port.send({ type: "focus-field", field: "<script>" });
    port.send({ type: "nonsense" });
    expect(world.navigate).toEqual(["blog/"]);
    expect(world.focus).toEqual(["body"]);
  });

  it("t3_1_a_replaced_frame_is_dropped_and_heard_no_more", () => {
    const old = showAndSwap(0);
    const inFlight = old.onmessage;
    const current = showAndSwap(1);
    expect(world.frames[0]?.removed).toBe(true);
    expect(old.closed).toBe(true);
    expect(old.onmessage).toBeNull();
    // A message already queued on the old port changes nothing.
    inFlight?.({ data: { type: "navigate", path: "old/" } } as MessageEvent<unknown>);
    inFlight?.({ data: { type: "shown" } } as MessageEvent<unknown>);
    expect(world.navigate).toEqual([]);
    expect(world.shown).toBe(2);
    current.send({ type: "navigate", path: "new/" });
    expect(world.navigate).toEqual(["new/"]);
  });

  it("t3_1_a_second_load_drops_the_frame_and_recreates_it_at_most_3_times", () => {
    const port = showAndSwap(0);
    world.frames[0]?.load();
    expect(world.problems).toEqual([]);
    for (let i = 0; i < MAX_RECREATIONS; i += 1) {
      const f = world.frames[i];
      if (i > 0) {
        f?.load();
        world.hello(i).send({ type: "shown" });
      }
      f?.load();
      expect(f?.removed).toBe(true);
    }
    expect(port.closed).toBe(true);
    world.frames[MAX_RECREATIONS]?.load();
    world.hello(MAX_RECREATIONS).send({ type: "shown" });
    world.frames[MAX_RECREATIONS]?.load();
    expect(world.problems).toEqual([
      ...Array.from({ length: MAX_RECREATIONS }, () => ({ kind: "navigated", recreated: true })),
      { kind: "navigated", recreated: false },
    ]);
    expect(world.frames).toHaveLength(MAX_RECREATIONS + 1);
    // The navigated frame's channel is gone: nothing it sends arrives.
    port.send({ type: "navigate", path: "evil/" });
    expect(world.navigate).toEqual([]);
  });

  it("m4_open_link_opens_only_safe_external_urls_with_noopener", () => {
    const port = showAndSwap(0);
    for (const href of [
      "javascript:alert(1)",
      "data:text/html,x",
      `${ORIGIN}/p/cap/s/`,
      "https://user:pw@example.org/",
      "/relative",
    ]) {
      port.send({ type: "open-link", href });
    }
    expect(world.opened).toEqual([]);
    port.send({ type: "open-link", href: "https://example.org/a" });
    expect(world.opened).toEqual([["https://example.org/a", "_blank", "noopener,noreferrer"]]);
  });

  it("m4_a_frame_that_never_says_hello_is_dropped", () => {
    vi.useFakeTimers();
    try {
      world.host.show("<p>x</p>");
      vi.advanceTimersByTime(10_000);
      expect(world.frames[0]?.removed).toBe(true);
      expect(world.problems).toEqual([{ kind: "no-hello" }]);
      const late = world.hello(0);
      expect(late.sent).toEqual([]);
    } finally {
      vi.useRealTimers();
    }
  });
});

// The preview dev page (phase 15 task 10, decision G): mounts the worker
// and the frame for the Playwright tests. Test-only and unstyled; served
// at `/ui/dev/preview/` only by a build with the `dev-pages` feature.
//
// Edits in the text box go to the worker as local deltas: nothing reaches
// the server while editing (E5), which the e2e tests check. The page keeps
// what the tests read in `window.previewDev`.

import { PreviewClient, type PreviewResult } from "../src/client";
import { FeedFollower } from "../src/feed";
import { FrameHost } from "../src/frame-host";
import type { Bundle, Diagnostic } from "../src/worker-protocol";

interface DevState {
  status: "loading" | "ready" | "error";
  /** The capability prefix, for the tests that open `/p/` top-level. */
  prefix: string;
  /** Results, oldest first. */
  results: { ok: boolean; gen: number; id: string; diagnostics: readonly Diagnostic[] }[];
  /** Pages shown, oldest first. */
  shown: number;
  /** Milliseconds from an edit to its page on screen. */
  latencies: number[];
  /** What the frame asked for. */
  focus: string[];
  navigate: string[];
  links: string[];
  problems: unknown[];
}

const dev: DevState = {
  status: "loading",
  prefix: "",
  results: [],
  shown: 0,
  latencies: [],
  focus: [],
  navigate: [],
  links: [],
  problems: [],
};
Object.assign(globalThis, { previewDev: dev });

const token = sessionStorage.getItem("camilla.session") ?? "";

async function api(path: string, signal?: AbortSignal): Promise<unknown> {
  const r = await fetch(`/api/v1${path}`, {
    headers: { "X-Camilla-Token": token },
    credentials: "same-origin",
    cache: "no-store",
    ...(signal === undefined ? {} : { signal }),
  });
  if (!r.ok) {
    throw new Error(`${path} answered ${String(r.status)}`);
  }
  return r.json();
}

function el<T extends HTMLElement>(id: string, kind: new () => T): T {
  const e = document.getElementById(id);
  if (!(e instanceof kind)) {
    throw new Error(`#${id} is missing`);
  }
  return e;
}

const status = el("status", HTMLParagraphElement);
const select = el("entry", HTMLSelectElement);
const source = el("source", HTMLTextAreaElement);
const diagnostics = el("diagnostics", HTMLUListElement);
const frames = el("frames", HTMLDivElement);

interface Snap {
  rev: string;
  snapshot: { entries?: { path: string; source: string }[] };
}

async function loadSnapshot(): Promise<Snap> {
  return (await api("/preview/snapshot")) as Snap;
}

function showDiagnostics(ds: readonly Diagnostic[]): void {
  diagnostics.replaceChildren(
    ...ds.map((d) => {
      const li = document.createElement("li");
      li.textContent = `${d.severity} ${d.code} (${d.origin}): ${d.message}`;
      return li;
    }),
  );
}

async function main(): Promise<void> {
  const [bundle, snap, list] = await Promise.all([
    api("/preview/bundle") as Promise<Bundle>,
    loadSnapshot(),
    api("/entries") as Promise<{ id: string | null; path: string }[]>,
  ]);
  dev.prefix = bundle.prefix;
  let sources = new Map((snap.snapshot.entries ?? []).map((e) => [e.path, e.source]));
  let editedAt: number | null = null;

  const host = new FrameHost({
    container: frames,
    prefix: bundle.prefix,
    onFocusField: (f) => dev.focus.push(f),
    onNavigate: (p) => dev.navigate.push(p),
    onOpenLink: (u) => dev.links.push(u),
    onProblem: (p) => dev.problems.push(p),
    onShown: () => {
      dev.shown += 1;
      if (editedAt !== null) {
        dev.latencies.push(performance.now() - editedAt);
        editedAt = null;
      }
    },
  });

  const client = new PreviewClient({
    workerUrl: "/ui/worker/preview.js",
    bundle,
    snapshot: JSON.stringify(snap.snapshot),
    onResult: (r: PreviewResult) => {
      dev.results.push({ ok: r.ok, gen: r.gen, id: r.id, diagnostics: r.diagnostics });
      showDiagnostics(r.diagnostics);
      if (r.ok) {
        host.show(r.html);
      }
    },
    onProblem: (p) => {
      dev.problems.push(p);
      if (p.kind === "reload") {
        void loadSnapshot().then((s) => {
          client.reload(JSON.stringify(s.snapshot));
        });
      }
    },
  });

  const file = (path: string): string => `_source/${path}.md`;
  for (const e of list) {
    if (e.id === null) {
      continue;
    }
    const o = document.createElement("option");
    o.value = e.id;
    o.textContent = e.path;
    o.dataset["file"] = file(e.path);
    select.append(o);
  }
  const current = (): { id: string; file: string } | null => {
    const o = select.selectedOptions[0];
    return o === undefined || o.dataset["file"] === undefined ? null : { id: o.value, file: o.dataset["file"] };
  };
  const openSelected = (): void => {
    const c = current();
    if (c !== null) {
      source.value = sources.get(c.file) ?? "";
      client.open(c.id);
    }
  };
  select.addEventListener("change", openSelected);
  source.addEventListener("input", () => {
    const c = current();
    if (c === null) {
      return;
    }
    editedAt = performance.now();
    sources.set(c.file, source.value);
    client.apply(JSON.stringify({ version: 1, ops: [{ op: "put-entry", path: c.file, source: source.value }] }));
  });

  // Outside edits (01 §7.2). The page never saves, so no echo is its own.
  new FeedFollower(snap.rev, {
    poll: (since, signal) => api(`/changes?since=${encodeURIComponent(since)}&wait=25`, signal),
    isOwn: () => false,
    onDelta: (d) => {
      client.apply(d);
    },
    onReload: async (modules) => {
      const s = await loadSnapshot();
      sources = new Map((s.snapshot.entries ?? []).map((e) => [e.path, e.source]));
      if (modules) {
        client.replaceBundle((await api("/preview/bundle")) as Bundle, JSON.stringify(s.snapshot));
      } else {
        client.reload(JSON.stringify(s.snapshot));
      }
      return s.rev;
    },
    onError: (e) => dev.problems.push(String(e)),
  });

  openSelected();
  dev.status = "ready";
  status.textContent = "Ready";
}

main().catch((e: unknown) => {
  dev.status = "error";
  status.textContent = `Error: ${e instanceof Error ? e.message : String(e)}`;
});

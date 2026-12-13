// S03 spike page: exposes a small API on window.__s03 for the Playwright runner (e2e/run.mjs).
// Probes are recorded before ProseMirror touches the prototypes.
const probes = {
  nativeShadowRootGetSelection: typeof (ShadowRoot.prototype as unknown as { getSelection?: unknown }).getSelection === "function",
  hasGetComposedRanges: typeof (Selection.prototype as unknown as { getComposedRanges?: unknown }).getComposedRanges === "function",
  userAgent: navigator.userAgent,
  vendor: navigator.vendor,
  getComposedRangesCalls: 0,
};
{
  const proto = Selection.prototype as unknown as { getComposedRanges?: (...a: unknown[]) => unknown };
  const orig = proto.getComposedRanges;
  if (orig) proto.getComposedRanges = function (this: Selection, ...a: unknown[]) { probes.getComposedRangesCalls++; return orig.apply(this, a); };
}

import type { Editor, JSONContent } from "@tiptap/core";
import type { EditorView } from "@tiptap/pm/view";
import * as pmView from "@tiptap/pm/view";
// Internal export of prosemirror-view (used by its own tests); not in the .d.ts.
const __parseFromClipboard = (pmView as unknown as Record<string, (...a: unknown[]) => { content: { toJSON(): unknown } } | null>).__parseFromClipboard;
import type { Mark, Node as PMNode } from "@tiptap/pm/model";
import { TextSelection } from "@tiptap/pm/state";
import "./editor-element";
import type { S03Editor } from "./editor-element";
import { fixtures } from "./fixtures";
import { segments } from "./segments";
import { fromPM, toPM } from "./adapter";
import type { SideData } from "./adapter";
import { annotate, setExtent, removeAnnotation, invariantLog, findNote } from "./invariants";

const el = document.getElementById("ed") as S03Editor;
await new Promise<void>((r) => (el.editor ? r() : el.addEventListener("s03-ready", () => r(), { once: true })));
const editor = el.editor as Editor;
const view = (): EditorView => editor.view;
let side: SideData = { front_matter: "", references: "", excerpts: "" };

function loadJSON(json: JSONContent, s?: SideData) {
  const doc = editor.schema.nodeFromJSON(json);
  doc.check();
  const tr = view().state.tr.replaceWith(0, view().state.doc.content.size, doc.content).setMeta("addToHistory", false);
  view().dispatch(tr);
  if (s) side = s;
}

function load(name: string) {
  const f = fixtures.find((x) => x.name === name);
  if (!f) throw new Error("no fixture " + name);
  invariantLog.length = 0;
  loadJSON(f.doc, f.side);
  return { log: [...invariantLog] };
}

// Normalise for RT1: (a) notes order in entryNotes, (b) order of same-type marks in a mark set.
function normalise(json: JSONContent): JSONContent {
  const n = structuredClone(json);
  const walk = (x: JSONContent) => {
    if (x.marks) {
      const key = (m: { type: string; attrs?: Record<string, unknown> }) => m.type + JSON.stringify(m.attrs ?? {});
      const typeOrder = x.marks.map((m) => m.type).filter((t, i, a) => a.indexOf(t) === i);
      x.marks = typeOrder.flatMap((t) => x.marks!.filter((m) => m.type === t).sort((a, b) => key(a).localeCompare(key(b))));
    }
    if (x.type === "entryNotes" && x.content) x.content.sort((a, b) => String(a.attrs!.id).localeCompare(String(b.attrs!.id)));
    x.content?.forEach(walk);
  };
  walk(n);
  return n;
}

function diffPaths(a: unknown, b: unknown, path = "$", out: string[] = []): string[] {
  if (JSON.stringify(a) === JSON.stringify(b)) return out;
  if (a && b && typeof a === "object" && typeof b === "object") {
    const keys = new Set([...Object.keys(a as object), ...Object.keys(b as object)]);
    for (const k of keys) diffPaths((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k], `${path}.${k}`, out);
  } else out.push(`${path}: ${JSON.stringify(a)} != ${JSON.stringify(b)}`);
  return out;
}

function rt1() {
  const D = editor.getJSON();
  const M = fromPM(D, side);
  const back = toPM(M);
  const D2node = editor.schema.nodeFromJSON(back.doc);
  D2node.check();
  const canon = (j: JSONContent) => editor.schema.nodeFromJSON(j).toJSON() as JSONContent;
  const raw = diffPaths(canon(D), canon(back.doc));
  const norm = diffPaths(normalise(canon(D)), normalise(canon(back.doc)));
  const M2 = fromPM(back.doc, back.side);
  return {
    equalExact: raw.length === 0,
    equalUnderRT1: norm.length === 0,
    allowedDiffs: raw.length - norm.length,
    remainingDiffs: norm,
    rawDiffs: raw.slice(0, 10),
    modelStable: diffPaths({ ...M, notes: Object.fromEntries(Object.entries(M.notes).sort()) },
      { ...M2, notes: Object.fromEntries(Object.entries(M2.notes).sort()) }),
    sideEqual: JSON.stringify(back.side) === JSON.stringify(side),
    model: M,
  };
}

// --- selection helpers ---
function composedPM() {
  const sel = document.getSelection() as Selection & { getComposedRanges?: (o: unknown) => StaticRange[] };
  const root = el.shadowRoot!;
  const res: Record<string, unknown> = {
    docSelAnchorInShadow: sel?.anchorNode ? root.contains(sel.anchorNode) : null,
    docSelAnchorNode: sel?.anchorNode ? (sel.anchorNode as Element).nodeName + (sel.anchorNode === el ? "(host)" : "") : null,
  };
  if (sel?.getComposedRanges) {
    const rs = sel.getComposedRanges({ shadowRoots: [root] });
    if (rs.length) {
      const r = rs[0];
      res.composed = {
        inShadow: root.contains(r.startContainer) && root.contains(r.endContainer),
        from: view().posAtDOM(r.startContainer, r.startOffset),
        to: view().posAtDOM(r.endContainer, r.endOffset),
        collapsed: r.collapsed,
      };
    } else res.composed = null;
  }
  const s = view().state.selection;
  res.pm = { anchor: s.anchor, head: s.head, from: s.from, to: s.to };
  return res;
}

function textPos(search: string, offset = 0): number {
  let found = -1;
  view().state.doc.descendants((n, pos) => {
    if (found >= 0) return false;
    if (n.isText && n.text!.includes(search)) { found = pos + n.text!.indexOf(search) + offset; return false; }
    return true;
  });
  if (found < 0) throw new Error("text not found: " + search);
  return found;
}

function marksAt(pos: number): string[] {
  const $p = view().state.doc.resolve(pos);
  const n = $p.nodeAfter;
  return (n?.marks ?? []).map((m: Mark) => m.type.name + (m.attrs.id ? "=" + m.attrs.id : ""));
}

function annRanges(): Record<string, number> {
  // number of annotation IDs and notes, for invariant checks
  const ids = new Set<string>();
  view().state.doc.descendants((n: PMNode) => { n.marks.forEach((m) => m.type.name === "annotation" && ids.add(m.attrs.id)); return true; });
  let notes = 0;
  view().state.doc.descendants((n: PMNode) => { if (n.type.name === "annotationNote") notes++; return true; });
  return { ids: ids.size, notes };
}

function annotationIds(): string[] {
  const ids = new Set<string>();
  view().state.doc.descendants((n: PMNode) => { n.marks.forEach((m) => m.type.name === "annotation" && ids.add(m.attrs.id)); return true; });
  return [...ids].sort();
}

function noteIds(): string[] {
  const out: string[] = [];
  view().state.doc.descendants((n: PMNode) => { if (n.type.name === "annotationNote") out.push(n.attrs.id); return true; });
  return out.sort();
}

(window as unknown as { __s03: unknown }).__s03 = {
  probes, el, editor, view, fixtures: fixtures.map((f) => ({ name: f.name, oracle: f.oracle, note: f.note ?? "" })),
  load, loadJSON, rt1, fromPM: () => fromPM(editor.getJSON(), side),
  segments: () => segments(view().state.doc),
  composedPM, textPos, marksAt, annRanges, annotationIds, noteIds, invariantLog,
  findNote: (id: string) => findNote(view().state.doc, id)?.node.textContent ?? null,
  json: () => editor.getJSON(),
  // Synchronous focus + selection. Tiptap's focus() command defers to requestAnimationFrame
  // and restores its own selection, so tests use the view directly.
  select: (from: number, to = from) => {
    const v = view();
    v.focus();
    v.dispatch(v.state.tr.setSelection(TextSelection.create(v.state.doc, from, to)));
  },
  bodyText: () => {
    let out = "";
    view().state.doc.forEach((n: PMNode) => { if (n.type.name === "entryBody") out = n.textBetween(0, n.content.size, "\n", "[atom]"); });
    return out;
  },
  text: () => view().state.doc.textBetween(0, view().state.doc.content.size, "\n", (n: PMNode) => `[${n.type.name}]`),
  annotate: (from: number, to: number, note = "") => { const r = annotate(view().state, from, to, note); view().dispatch(r.tr); return r.id; },
  setExtent: (id: string, from: number, to: number) => view().dispatch(setExtent(view().state, id, from, to)),
  removeAnnotation: (id: string) => view().dispatch(removeAnnotation(view().state, id)),
  parseFromClipboard: (htmlText: string) => {
    const $pos = view().state.selection.$from;
    const slice = __parseFromClipboard(view(), "", htmlText, false, $pos);
    return slice ? slice.content.toJSON() : null;
  },
};
document.body.dataset.ready = "1";

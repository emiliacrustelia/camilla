// S03 spike: appendTransaction prototype for the invariants I1–I5 (spec §4.5) and the
// same I2/I5 rules for range anchors (§7.7). Throwaway code.
import { Extension } from "@tiptap/core";
import { Plugin, PluginKey } from "@tiptap/pm/state";
import type { EditorState, Transaction } from "@tiptap/pm/state";
import type { Mark, MarkType, Node as PMNode } from "@tiptap/pm/model";
import { BLOCK_ATOMS } from "./schema";

export const SPAN_PARTS = ["entryTitle", "entrySubtitle", "entryBody"];
const ID_MARKS = ["annotation", "anchor"];

/** One indivisible piece of part content, in document order. */
export interface Unit {
  part: string;
  kind: "text" | "inlineAtom" | "blockAtom";
  from: number; // text/inline: start pos; block atom: node pos
  to: number;
  node: PMNode;
  marks: readonly Mark[];
  block: number; // index of the textblock (or block atom) it lives in, for code runs
  code: boolean;
}

export function partUnits(doc: PMNode): Unit[][] {
  const out: Unit[][] = [];
  let blockIdx = 0;
  doc.forEach((partNode, partOffset) => {
    if (!SPAN_PARTS.includes(partNode.type.name)) return;
    const units: Unit[] = [];
    const base = partOffset + 1;
    const visit = (node: PMNode, pos: number): boolean => {
      if (BLOCK_ATOMS.includes(node.type.name) && node.isBlock) {
        blockIdx++;
        units.push({ part: partNode.type.name, kind: "blockAtom", from: pos, to: pos + node.nodeSize, node,
          marks: node.marks, block: blockIdx, code: false });
        return false;
      }
      if (node.isTextblock) {
        blockIdx++;
        const b = blockIdx;
        node.forEach((child, off) => {
          const p = pos + 1 + off;
          units.push({ part: partNode.type.name, kind: child.isText ? "text" : "inlineAtom", from: p,
            to: p + child.nodeSize, node: child, marks: child.marks, block: b,
            code: child.isText && child.marks.some((m) => m.type.name === "code") });
        });
        return false;
      }
      return true;
    };
    if (partNode.isTextblock) {
      visit(partNode, partOffset);
    } else {
      partNode.descendants((n, p) => visit(n, base + p));
    }
    out.push(units);
  });
  return out;
}

const idsOf = (marks: readonly Mark[], type: string) =>
  marks.filter((m) => m.type.name === type).map((m) => m.attrs.id as string);

/** Maximal runs of code-marked text inside one textblock (I5). */
export function codeRuns(units: Unit[]): Unit[][] {
  const runs: Unit[][] = [];
  let cur: Unit[] = [];
  for (const u of units) {
    if (u.code && cur.length && cur[cur.length - 1].block === u.block && cur[cur.length - 1].to === u.from) {
      cur.push(u);
    } else {
      if (cur.length) runs.push(cur);
      cur = u.code ? [u] : [];
    }
  }
  if (cur.length) runs.push(cur);
  return runs;
}

let counter = 0;
export function freshId(doc: PMNode, prefix = "x"): string {
  const used = new Set<string>();
  doc.descendants((n) => {
    for (const m of n.marks) if (m.attrs.id) used.add(m.attrs.id);
    if (n.type.name === "annotationNote") used.add(n.attrs.id);
    if (n.attrs.anchor) used.add(n.attrs.anchor);
    return true;
  });
  let id: string;
  do { id = prefix + (++counter).toString(36) + Math.random().toString(36).slice(2, 5); } while (used.has(id));
  return id;
}

function setMarkOn(tr: Transaction, u: Unit, remove: Mark | null, add: Mark | null) {
  if (u.kind === "blockAtom") {
    if (remove) tr.removeNodeMark(u.from, remove);
    if (add) tr.addNodeMark(u.from, add);
  } else {
    if (remove) tr.removeMark(u.from, u.to, remove);
    if (add) tr.addMark(u.from, u.to, add);
  }
}

function notesNode(doc: PMNode): { node: PMNode; pos: number } {
  let res: { node: PMNode; pos: number } | null = null;
  doc.forEach((n, off) => { if (n.type.name === "entryNotes") res = { node: n, pos: off }; });
  if (!res) throw new Error("no entryNotes");
  return res;
}

export function findNote(doc: PMNode, id: string): { node: PMNode; pos: number } | null {
  const { node, pos } = notesNode(doc);
  let found: { node: PMNode; pos: number } | null = null;
  node.forEach((c, off) => { if (!found && c.attrs.id === id) found = { node: c, pos: pos + 1 + off }; });
  return found;
}

export interface InvariantLog { rule: string; detail: string }
export const invariantLog: InvariantLog[] = [];

export interface PasteInfo { ranges: [number, number][]; oldIds: Set<string> }

/** Run I4 (paste), I1, I5, I2, I3 on `state`; return a transaction with the fixes, or null. */
export function normalise(state: EditorState, paste?: PasteInfo): Transaction | null {
  const tr = state.tr;
  const schema = state.schema;
  const noteCopies: { from: string; to: string }[] = [];

  // I4: any pasted ID that already existed before the paste gets a fresh ID and a copy of its
  // note, even when the pasted copy touches the original range.
  if (paste) {
    for (const [a, b] of paste.ranges) {
      const renames = new Map<string, string>();
      tr.doc.nodesBetween(a, b, (node, pos) => {
        const isBlockAtom = node.isBlock && BLOCK_ATOMS.includes(node.type.name);
        if (!node.isInline && !isBlockAtom) return true;
        if (isBlockAtom && (pos < a || pos + node.nodeSize > b)) return false;
        for (const m of node.marks) {
          if (!ID_MARKS.includes(m.type.name) || !paste.oldIds.has(m.type.name + ":" + m.attrs.id)) continue;
          const key = m.type.name + ":" + m.attrs.id;
          if (!renames.has(key)) {
            const nid = freshId(tr.doc, m.attrs.id + "_");
            renames.set(key, nid);
            if (m.type.name === "annotation") noteCopies.push({ from: m.attrs.id, to: nid });
            invariantLog.push({ rule: "I4", detail: `pasted ${m.type.name} ${m.attrs.id} renamed ${nid}` });
          }
          const nm = m.type.create({ id: renames.get(key) });
          if (isBlockAtom) { tr.removeNodeMark(pos, m); tr.addNodeMark(pos, nm); }
          else { const f = Math.max(pos, a), t = Math.min(pos + node.nodeSize, b); tr.removeMark(f, t, m); tr.addMark(f, t, nm); }
        }
        return !isBlockAtom;
      });
    }
  }

  // I1: annotation/anchor node marks only on block atoms.
  tr.doc.descendants((node, pos) => {
    if (node.isBlock && !BLOCK_ATOMS.includes(node.type.name)) {
      for (const m of node.marks) {
        if (ID_MARKS.includes(m.type.name)) {
          tr.removeNodeMark(pos, m);
          invariantLog.push({ rule: "I1", detail: `stripped ${m.type.name}=${m.attrs.id} from ${node.type.name}` });
        }
      }
    }
    return true;
  });

  // I5: every annotation/anchor covers all of an inline-code run or none of it: snap outward.
  for (const units of partUnits(tr.doc)) {
    for (const run of codeRuns(units)) {
      for (const type of ID_MARKS) {
        const union = new Set(run.flatMap((u) => idsOf(u.marks, type)));
        for (const id of union) {
          for (const u of run) {
            if (!idsOf(u.marks, type).includes(id)) {
              tr.addMark(u.from, u.to, schema.marks[type].create({ id }));
              invariantLog.push({ rule: "I5", detail: `snapped ${type}=${id} over code at ${u.from}` });
            }
          }
        }
      }
    }
  }

  // I2: one continuous range per ID, inside one part. Later ranges get fresh IDs;
  // annotation copies get a copy of the note.
  {
    const parts = partUnits(tr.doc);
    const seq: (Unit | null)[] = [];
    for (const units of parts) { seq.push(...units); seq.push(null); } // null: part separator
    for (const type of ID_MARKS) {
      const ids = new Set<string>();
      for (const u of seq) if (u) idsOf(u.marks, type).forEach((i) => ids.add(i));
      for (const id of ids) {
        const runs: Unit[][] = [];
        let cur: Unit[] = [];
        for (const u of seq) {
          if (u && idsOf(u.marks, type).includes(id)) cur.push(u);
          else if (u === null || (u && !isEmptyGap(u))) { if (cur.length) runs.push(cur); cur = []; }
        }
        if (cur.length) runs.push(cur);
        for (const run of runs.slice(1)) {
          const nid = freshId(tr.doc, id + "_");
          const oldMark = schema.marks[type].create({ id });
          const newMark = schema.marks[type].create({ id: nid });
          for (const u of run) setMarkOn(tr, u, oldMark, newMark);
          if (type === "annotation") noteCopies.push({ from: id, to: nid });
          invariantLog.push({ rule: "I2", detail: `${type} ${id}: extra range renamed ${nid}` });
        }
      }
    }
  }
  for (const c of noteCopies) {
    const src = findNote(tr.doc, c.from);
    const notes = notesNode(tr.doc);
    const copy = schema.nodes.annotationNote.create({ id: c.to }, src ? src.node.content : null);
    tr.insert(notes.pos + notes.node.nodeSize - 1, copy);
  }

  // I3: one note per span. Notes without marks are deleted; marks without a note are stripped
  // (also I4: pasted marks that arrive without notes); duplicate notes are dropped.
  {
    const covered = new Set<string>();
    tr.doc.descendants((n) => { idsOf(n.marks, "annotation").forEach((i) => covered.add(i)); return true; });
    const notes = notesNode(tr.doc);
    const seen = new Set<string>();
    const del: { from: number; to: number; id: string }[] = [];
    notes.node.forEach((c, off) => {
      const id = c.attrs.id as string;
      if (!covered.has(id) || seen.has(id)) del.push({ from: notes.pos + 1 + off, to: notes.pos + 1 + off + c.nodeSize, id });
      seen.add(id);
    });
    for (const id of covered) {
      if (!seen.has(id)) {
        const m = schema.marks.annotation.create({ id });
        tr.doc.descendants((n, pos) => {
          if (n.marks.some((x) => x.eq(m))) {
            if (n.isText || n.isInline) tr.removeMark(pos, pos + n.nodeSize, m);
            else tr.removeNodeMark(pos, m);
          }
          return true;
        });
        invariantLog.push({ rule: "I3", detail: `stripped marks of ${id}: no note` });
      }
    }
    for (const d of del.reverse()) {
      tr.delete(d.from, d.to);
      invariantLog.push({ rule: "I3", detail: `deleted note ${d.id}: no marks` });
    }
  }

  return tr.docChanged ? tr : null;
}

// Hard breaks are inline atoms without content; they do not interrupt a range in the
// oracle model only if covered. Nothing is treated as an empty gap in this prototype.
function isEmptyGap(_u: Unit): boolean { return false; }

export const invariantsKey = new PluginKey("s03-invariants");

export const Invariants = Extension.create({
  name: "s03Invariants",
  addProseMirrorPlugins() {
    return [new Plugin({
      key: invariantsKey,
      appendTransaction(trs, oldState, newState) {
        if (!trs.some((t) => t.docChanged)) return null;
        // Ranges inserted by paste transactions, mapped to the final document (I4).
        let paste: PasteInfo | undefined;
        trs.forEach((t, i) => {
          if (t.getMeta("uiEvent") !== "paste") return;
          paste ??= { ranges: [], oldIds: new Set() };
          t.steps.forEach((step, j) => {
            step.getMap().forEach((_os, _oe, ns, ne) => {
              let a = t.mapping.slice(j + 1).map(ns, -1), b = t.mapping.slice(j + 1).map(ne, 1);
              for (const later of trs.slice(i + 1)) { a = later.mapping.map(a, -1); b = later.mapping.map(b, 1); }
              if (b > a) paste!.ranges.push([a, b]);
            });
          });
        });
        if (paste) {
          oldState.doc.descendants((n) => { for (const m of n.marks) if (ID_MARKS.includes(m.type.name)) paste!.oldIds.add(m.type.name + ":" + m.attrs.id); return true; });
        }
        const tr = normalise(newState, paste);
        return tr ? tr.setMeta(invariantsKey, true) : null;
      },
    })];
  },
});

// ---- Commands (§4.5): annotate, setExtent, removeAnnotation. ----

/** Snap [from, to) outward over inline code runs (formulas and citations are atoms already). */
export function snapRange(doc: PMNode, from: number, to: number): [number, number] {
  for (const units of partUnits(doc)) {
    for (const run of codeRuns(units)) {
      const a = run[0].from, b = run[run.length - 1].to;
      if (from > a && from < b) from = a;
      if (to > a && to < b) to = b;
    }
  }
  return [from, to];
}

function addIdMark(tr: Transaction, type: MarkType, id: string, from: number, to: number) {
  const mark = type.create({ id });
  tr.doc.nodesBetween(from, to, (node, pos) => {
    if (node.isBlock && BLOCK_ATOMS.includes(node.type.name) && pos >= from && pos + node.nodeSize <= to) {
      tr.addNodeMark(pos, mark);
      return false;
    }
    return true;
  });
  tr.addMark(from, to, mark);
}

export function annotate(state: EditorState, from: number, to: number, noteText = ""): { tr: Transaction; id: string } {
  const [f, t] = snapRange(state.doc, from, to);
  const tr = state.tr;
  const id = freshId(state.doc, "n");
  addIdMark(tr, state.schema.marks.annotation, id, f, t);
  const notes = notesNode(tr.doc);
  tr.insert(notes.pos + notes.node.nodeSize - 1,
    state.schema.nodes.annotationNote.create({ id }, noteText ? state.schema.text(noteText) : null));
  return { tr, id };
}

export function removeIdMarks(tr: Transaction, type: MarkType, id: string) {
  const mark = type.create({ id });
  tr.doc.descendants((n, pos) => {
    if (n.marks.some((m) => m.eq(mark))) {
      if (n.isInline) tr.removeMark(pos, pos + n.nodeSize, mark);
      else tr.removeNodeMark(pos, mark);
    }
    return true;
  });
}

export function setExtent(state: EditorState, id: string, from: number, to: number): Transaction {
  const tr = state.tr;
  const [f, t] = snapRange(state.doc, from, to);
  removeIdMarks(tr, state.schema.marks.annotation, id);
  addIdMark(tr, state.schema.marks.annotation, id, f, t);
  return tr;
}

export function removeAnnotation(state: EditorState, id: string): Transaction {
  const tr = state.tr;
  removeIdMarks(tr, state.schema.marks.annotation, id);
  return tr; // I3 then deletes the note in the appended transaction.
}

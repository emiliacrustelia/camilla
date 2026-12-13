// S03 spike: cover sets per text run, in the shape `annref.py check` prints as `segments`
// and `focus` (spec §3.1). Throwaway code.
import type { Node as PMNode } from "@tiptap/pm/model";
import { partUnits, codeRuns } from "./invariants";
import type { Unit } from "./invariants";

export type Segment = [string, string, string[]];
const PART_NAME: Record<string, string> = { entryTitle: "title", entrySubtitle: "subtitle", entryBody: "body" };
const FMT: Record<string, string> = { bold: "strong", italic: "em", strike: "del", link: "a" };

const annIds = (u: Unit) => u.marks.filter((m) => m.type.name === "annotation").map((m) => m.attrs.id as string).sort();
const fmtPath = (u: Unit) => u.marks.filter((m) => FMT[m.type.name]).map((m) => FMT[m.type.name]).join(">");

function atomText(n: PMNode): string {
  switch (n.type.name) {
    case "inlineMath": return `$${n.attrs.latex}$`;
    case "blockMath": return `$$${n.attrs.latex}$$`;
    case "image": return `![${n.attrs.alt ?? ""}]`;
    case "citation": return `[@${n.attrs.key}${n.attrs.locator ? ", " + n.attrs.locator : ""}]`;
    case "embed": return n.attrs.kind === "tx" ? `[tx:${n.attrs.entry}#${n.attrs.anchor_ref}]` : `[ex:${n.attrs.capture}]`;
    case "codeBlock": return "```" + n.textContent + "```";
    default: return `[${n.type.name}]`;
  }
}

export function segments(doc: PMNode): { segments: Record<string, Segment[]>; focus: Record<string, string[]>; i5Violations: string[] } {
  const out: Record<string, Segment[]> = {};
  const i5Violations: string[] = [];
  for (const units of partUnits(doc)) {
    if (!units.length) continue;
    const name = PART_NAME[units[0].part];
    const runStart = new Map<Unit, Unit[]>();
    for (const r of codeRuns(units)) runStart.set(r[0], r);
    // Draft 3: a range anchor's first atom starts a new segment (annref build_segments `cuts`).
    const cuts = new Set<Unit>();
    const seenAnchor = new Set<string>();
    for (const u of units) {
      for (const m of u.marks) {
        if (m.type.name === "anchor" && !seenAnchor.has(m.attrs.id)) { seenAnchor.add(m.attrs.id); cuts.add(u); }
      }
    }
    const segs: Segment[] = [];
    let prev: { block: number; fmt: string; cover: string; merge: boolean } | null = null;
    for (let i = 0; i < units.length; i++) {
      const u = units[i];
      if (u.code) {
        const run = runStart.get(u)!;
        const covers = run.map((x) => annIds(x).join(","));
        if (new Set(covers).size > 1) i5Violations.push(`${name}: code run at ${u.from} has covers ${covers.join(" | ")}`);
        const cover = [...new Set(run.flatMap(annIds))].sort();
        segs.push(["`" + run.map((x) => x.node.text).join("") + "`", "", cover]);
        i += run.length - 1;
        prev = null;
        continue;
      }
      if (u.kind !== "text") {
        segs.push([atomText(u.node), "", annIds(u)]);
        prev = null;
        continue;
      }
      const fmt = fmtPath(u), cover = annIds(u);
      if (prev && prev.merge && !cuts.has(u) && prev.block === u.block && prev.fmt === fmt && prev.cover === cover.join(",")) {
        segs[segs.length - 1][0] += u.node.text;
      } else {
        segs.push([u.node.text ?? "", fmt, cover]);
      }
      prev = { block: u.block, fmt, cover: cover.join(","), merge: true };
    }
    out[name] = segs;
  }
  const focus: Record<string, string[]> = {};
  for (const name of ["title", "subtitle", "body"]) {
    for (const [text, , cover] of out[name] ?? []) for (const id of cover) (focus[id] ??= []).push(text);
  }
  return { segments: out, focus, i5Violations };
}

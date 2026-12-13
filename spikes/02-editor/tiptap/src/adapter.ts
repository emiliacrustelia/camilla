// S03c: the adapter half of RT1 (spec §4.6, §4.7, §7.7). Maps Tiptap JSON to the neutral,
// mark-based model JSON and back. It knows no source syntax. Throwaway code.
import type { JSONContent } from "@tiptap/core";

export type Inline =
  | { text: string; marks?: string[]; ann?: string[]; anchors?: string[] }
  | { type: "code"; text: string; ann: string[]; anchors?: string[] }
  | { type: "math"; tex: string; ann: string[]; anchors?: string[] }
  | { type: "citation"; key: string; locator: string; ann: string[]; anchors?: string[] }
  | { type: "break" };

export type Block = Record<string, unknown> & { type: string };

export interface Model {
  front_matter: string;
  title: Inline[];
  subtitle: Inline[];
  body: Block[];
  notes: Record<string, Inline[]>;
  anchors: Record<string, { kind: "range" | "block" }>;
  references: string; // raw text kept for the verbatim round trip (§4.6)
  excerpts: string;
}

/** Data the editor keeps next to the ProseMirror document (§7.7 "Not document nodes"). */
export interface SideData { front_matter: string; references: string; excerpts: string }

const FORMATTING = ["bold", "italic", "strike"];

const idsOf = (marks: JSONContent["marks"], type: string): string[] =>
  (marks ?? []).filter((m) => m.type === type).map((m) => m.attrs!.id as string);

function withIds<T extends object>(o: T, marks: JSONContent["marks"], alwaysAnn: boolean) {
  const ann = idsOf(marks, "annotation"), anchors = idsOf(marks, "anchor");
  const r: Record<string, unknown> = { ...(o as Record<string, unknown>) };
  if (ann.length || alwaysAnn) r.ann = ann;
  if (anchors.length) r.anchors = anchors;
  return r;
}

function inlineFromPM(content: JSONContent[] | undefined, anchorsOut: Model["anchors"]): Inline[] {
  const out: Inline[] = [];
  const items = content ?? [];
  for (let i = 0; i < items.length; i++) {
    const n = items[i];
    idsOf(n.marks, "anchor").forEach((a) => (anchorsOut[a] = { kind: "range" }));
    if (n.type === "text") {
      const markNames = (n.marks ?? []).map((m) => m.type);
      if (markNames.includes("link")) throw new Error("adapter prototype: link marks not mapped");
      if (markNames.includes("code")) {
        // A maximal run of code-marked text is one atom (§4.5 I5, §4.6).
        let text = n.text!;
        const ann = idsOf(n.marks, "annotation").join(","), anc = idsOf(n.marks, "anchor").join(",");
        while (i + 1 < items.length && items[i + 1].type === "text" && (items[i + 1].marks ?? []).some((m) => m.type === "code")) {
          const nx = items[i + 1];
          if (idsOf(nx.marks, "annotation").join(",") !== ann || idsOf(nx.marks, "anchor").join(",") !== anc)
            throw new Error("I5 violated: a code run with a boundary inside it cannot be expressed");
          text += nx.text!;
          i++;
        }
        out.push(withIds({ type: "code", text }, n.marks, true) as Inline);
        continue;
      }
      const fmt = markNames.filter((m) => FORMATTING.includes(m));
      const o: Record<string, unknown> = { text: n.text };
      if (fmt.length) o.marks = fmt;
      out.push(withIds(o, n.marks, false) as Inline);
    } else if (n.type === "inlineMath") {
      out.push(withIds({ type: "math", tex: n.attrs!.latex }, n.marks, true) as Inline);
    } else if (n.type === "citation") {
      out.push(withIds({ type: "citation", key: n.attrs!.key, locator: n.attrs!.locator ?? "" }, n.marks, true) as Inline);
    } else if (n.type === "hardBreak") {
      out.push({ type: "break" });
    } else {
      throw new Error("adapter prototype: unmapped inline node " + n.type);
    }
  }
  return out;
}

function blockFromPM(n: JSONContent, anchors: Model["anchors"]): Block {
  const a = n.attrs ?? {};
  const atom = (o: Block) => {
    idsOf(n.marks, "anchor").forEach((x) => (anchors[x] = { kind: "range" }));
    return withIds(o, n.marks, true) as Block;
  };
  let b: Block;
  switch (n.type) {
    case "paragraph": b = { type: "paragraph", content: inlineFromPM(n.content, anchors) }; break;
    case "heading": b = { type: "heading", level: a.level, content: inlineFromPM(n.content, anchors) }; break;
    case "blockquote": b = { type: "blockquote", content: (n.content ?? []).map((c) => blockFromPM(c, anchors)) }; break;
    case "bulletList": case "orderedList":
      b = { type: n.type === "bulletList" ? "bullet_list" : "ordered_list",
        ...(n.type === "orderedList" ? { start: a.start } : {}),
        items: (n.content ?? []).map((li) => (li.content ?? []).map((c) => blockFromPM(c, anchors))) };
      break;
    case "codeBlock": b = atom({ type: "code_block", info: a.language ?? "", text: (n.content ?? []).map((t) => t.text).join("") }); break;
    case "image": b = atom({ type: "picture", src: a.src, alt: a.alt ?? "" }); break;
    case "blockMath": b = atom({ type: "display_math", tex: a.latex }); break;
    case "horizontalRule": b = atom({ type: "rule" }); break;
    case "embed":
      b = a.kind === "tx" ? atom({ type: "transclusion", entry: a.entry, anchor_ref: a.anchor_ref })
        : atom({ type: "excerpt", capture: a.capture });
      break;
    default: throw new Error("adapter prototype: unmapped block " + n.type);
  }
  if (a.anchor_block) { b.anchor_block = a.anchor_block; anchors[a.anchor_block as string] = { kind: "block" }; }
  return b;
}

export function fromPM(doc: JSONContent, side: SideData): Model {
  const anchors: Model["anchors"] = {};
  const part = (t: string) => doc.content!.find((c) => c.type === t)!;
  const notes: Model["notes"] = {};
  for (const note of part("entryNotes").content ?? []) notes[note.attrs!.id] = inlineFromPM(note.content, {});
  return {
    front_matter: side.front_matter,
    title: inlineFromPM(part("entryTitle").content, anchors),
    subtitle: inlineFromPM(part("entrySubtitle").content, anchors),
    body: (part("entryBody").content ?? []).map((b) => blockFromPM(b, anchors)),
    notes,
    anchors,
    references: side.references,
    excerpts: side.excerpts,
  };
}

// ---- toPM ----

const idMarks = (o: { ann?: string[]; anchors?: string[] }) => [
  ...(o.ann ?? []).map((id) => ({ type: "annotation", attrs: { id } })),
  ...(o.anchors ?? []).map((id) => ({ type: "anchor", attrs: { id } })),
];
const marksOrNone = (m: JSONContent["marks"]) => (m && m.length ? { marks: m } : {});

function inlineToPM(items: Inline[]): JSONContent[] {
  return items.map((it): JSONContent => {
    if (!("type" in it)) {
      return { type: "text", text: it.text, ...marksOrNone([...(it.marks ?? []).map((t) => ({ type: t })), ...idMarks(it)]) };
    }
    switch (it.type) {
      case "code": return { type: "text", text: it.text, marks: [{ type: "code" }, ...idMarks(it)] };
      case "math": return { type: "inlineMath", attrs: { latex: it.tex }, ...marksOrNone(idMarks(it)) };
      case "citation": return { type: "citation", attrs: { key: it.key, locator: it.locator }, ...marksOrNone(idMarks(it)) };
      case "break": return { type: "hardBreak" };
    }
  });
}

function blockToPM(b: Block): JSONContent {
  const anchor = b.anchor_block ? { anchor_block: b.anchor_block } : {};
  const nm = marksOrNone(idMarks(b as { ann?: string[]; anchors?: string[] }));
  const content = (c: unknown) => { const x = c as JSONContent[]; return x.length ? { content: x } : {}; };
  switch (b.type) {
    case "paragraph": return { type: "paragraph", attrs: { ...anchor }, ...content(inlineToPM(b.content as Inline[])) };
    case "heading": return { type: "heading", attrs: { level: b.level, ...anchor }, ...content(inlineToPM(b.content as Inline[])) };
    case "blockquote": return { type: "blockquote", attrs: { ...anchor }, content: (b.content as Block[]).map(blockToPM) };
    case "bullet_list": case "ordered_list":
      return { type: b.type === "bullet_list" ? "bulletList" : "orderedList",
        attrs: { ...(b.type === "ordered_list" ? { start: b.start } : {}), ...anchor },
        content: (b.items as Block[][]).map((blocks) => ({ type: "listItem", content: blocks.map(blockToPM) })) };
    case "code_block":
      return { type: "codeBlock", attrs: { language: b.info || null, ...anchor }, ...content(b.text ? [{ type: "text", text: b.text }] : []), ...nm };
    case "picture": return { type: "image", attrs: { src: b.src, alt: b.alt, ...anchor }, ...nm };
    case "display_math": return { type: "blockMath", attrs: { latex: b.tex, ...anchor }, ...nm };
    case "rule": return { type: "horizontalRule", ...nm };
    case "transclusion": return { type: "embed", attrs: { kind: "tx", entry: b.entry, anchor_ref: b.anchor_ref, ...anchor }, ...nm };
    case "excerpt": return { type: "embed", attrs: { kind: "ex", capture: b.capture, ...anchor }, ...nm };
    default: throw new Error("adapter prototype: unmapped model block " + b.type);
  }
}

export function toPM(m: Model): { doc: JSONContent; side: SideData } {
  const part = (type: string, c: JSONContent[]) => (c.length ? { type, content: c } : { type });
  return {
    doc: {
      type: "doc",
      content: [
        part("entryTitle", inlineToPM(m.title)),
        part("entrySubtitle", inlineToPM(m.subtitle)),
        part("entryBody", m.body.map(blockToPM)),
        part("entryNotes", Object.entries(m.notes).map(([id, c]) => ({ type: "annotationNote", attrs: { id }, ...(c.length ? { content: inlineToPM(c) } : {}) }))),
      ],
    },
    side: { front_matter: m.front_matter, references: m.references, excerpts: m.excerpts },
  };
}

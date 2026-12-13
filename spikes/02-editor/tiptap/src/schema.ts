// S03 spike: Tiptap schema for the blog entry (spec §4.1–§4.3, §7.7; DEC-6).
// Throwaway code. No visual design: every element is unstyled.
import { Extension, Mark, Node, getExtensionField, mergeAttributes } from "@tiptap/core";
import type { AnyExtension } from "@tiptap/core";
import { StarterKit } from "@tiptap/starter-kit";
import { Image } from "@tiptap/extension-image";
import { Mathematics } from "@tiptap/extension-mathematics";

// Block atoms that may carry `annotation` / `anchor` node marks (I1, §4.3; embed per §7.7).
export const BLOCK_ATOMS = ["image", "blockMath", "codeBlock", "horizontalRule", "embed"];

// Blocks that take the `anchor` attribute (§7.7 "Block anchor").
const BLOCK_ANCHOR_TYPES = [
  "paragraph", "heading", "bulletList", "orderedList", "blockquote",
  "codeBlock", "image", "blockMath", "embed",
];

// Mark toDOM that wraps inline content in a span and block atoms in a div
// (spec §4.3 "Display": a mark view renders div.ann-edit when the content is not inline).
// Tiptap's renderHTML does not receive ProseMirror's `inline` flag, so the spec's
// toDOM is supplied through extendMarkSchema instead of renderHTML.
function idMark(name: string, cls: string, dataAttr: string) {
  return Mark.create({
    name,
    group: name,
    excludes: "", // several marks of this type, with different ids, can share text and cross
    inclusive: false, // typing at the end does not extend the span
    addAttributes() {
      return {
        id: {
          default: null,
          parseHTML: (el: HTMLElement) => el.getAttribute(dataAttr),
          renderHTML: (attrs: Record<string, any>) => ({ [dataAttr]: attrs.id }),
        },
      };
    },
    parseHTML() {
      return [{ tag: `span.${cls}[${dataAttr}]` }, { tag: `div.${cls}[${dataAttr}]` }];
    },
    extendMarkSchema(ext) {
      if (ext.name !== name) return {};
      return {
        toDOM: (mark: { attrs: { id: string } }, inline: boolean) => [
          inline ? "span" : "div",
          { class: cls, [dataAttr]: mark.attrs.id },
          0,
        ],
      };
    },
  });
}

// §4.2 the annotation mark.
export const Annotation = idMark("annotation", "ann-edit", "data-ann-id");
// §7.7 the range-anchor mark, separate from annotation.
export const Anchor = idMark("anchor", "anchor-edit", "data-anchor-id");

// §7.7 block anchor: a node attribute on block nodes, named anchor_block (user decision 2026-12-12;
// the embed's target is anchor_ref, so the two never share a name).
export const BlockAnchor = Extension.create({
  name: "blockAnchor",
  addGlobalAttributes() {
    return [{
      types: BLOCK_ANCHOR_TYPES,
      attributes: {
        anchor_block: {
          default: null,
          parseHTML: (el: HTMLElement) => el.getAttribute("data-anchor-block"),
          renderHTML: (attrs: Record<string, any>) =>
            attrs.anchor_block ? { "data-anchor-block": attrs.anchor_block } : {},
        },
      },
    }];
  },
});

// §7.7 citation: an inline atom.
export const Citation = Node.create({
  name: "citation",
  group: "inline",
  inline: true,
  atom: true,
  selectable: true,
  addAttributes() {
    return {
      key: { default: "", parseHTML: (el: HTMLElement) => el.getAttribute("data-cite-key") },
      locator: { default: "", parseHTML: (el: HTMLElement) => el.getAttribute("data-cite-locator") ?? "" },
    };
  },
  parseHTML() { return [{ tag: "span[data-cite-key]" }]; },
  renderHTML({ node }) {
    const { key, locator } = node.attrs;
    return ["span", { "data-cite-key": key, "data-cite-locator": locator }, `[@${key}${locator ? ", " + locator : ""}]`];
  },
});

// §7.7 embed: one block atom for transclusions and excerpts.
export const Embed = Node.create({
  name: "embed",
  group: "block",
  atom: true,
  addAttributes() {
    const a = (n: string) => ({ default: null, parseHTML: (el: HTMLElement) => el.getAttribute("data-" + n) });
    return { kind: a("kind"), entry: a("entry"), anchor_ref: a("anchor-ref"), capture: a("capture") };
  },
  parseHTML() { return [{ tag: "div[data-embed]" }]; },
  renderHTML({ node, HTMLAttributes }) {
    const { kind, entry, anchor_ref, capture } = node.attrs;
    const label = kind === "tx" ? `[tx:${entry}#${anchor_ref}]` : `[ex:${capture}]`;
    return ["div", mergeAttributes(HTMLAttributes, {
      "data-embed": "", "data-kind": kind, "data-entry": entry, "data-anchor-ref": anchor_ref, "data-capture": capture,
    }), label];
  },
});

const part = (name: string, tag: string, content: string, marks: string) =>
  Node.create({
    name,
    content,
    marks,
    defining: true,
    isolating: true,
    parseHTML() { return [{ tag: `${tag}[data-part=${name}]` }]; },
    renderHTML() { return [tag, { "data-part": name }, 0]; },
  });

// §4.1 parts.
export const EntryTitle = part("entryTitle", "div", "(text | inlineMath)*", "annotation anchor formatting code");
export const EntrySubtitle = part("entrySubtitle", "div", "(text | inlineMath)*", "annotation anchor formatting code");
export const EntryBody = part("entryBody", "div", "block+", "annotation anchor");
export const EntryNotes = part("entryNotes", "div", "annotationNote*", "");
export const AnnotationNote = Node.create({
  name: "annotationNote",
  content: "(text | inlineMath)*",
  marks: "bold italic code link",
  defining: true,
  addAttributes() {
    return { id: { default: null, parseHTML: (el: HTMLElement) => el.getAttribute("data-note-id"),
      renderHTML: (a: Record<string, any>) => ({ "data-note-id": a.id }) } };
  },
  parseHTML() { return [{ tag: "div[data-note-id]" }]; },
  renderHTML({ HTMLAttributes }) { return ["div", HTMLAttributes, 0]; },
});

// StarterKit does not re-export its members, and adding the sub-packages as direct
// dependencies is out of scope (M21). Take the configured children of the kit and
// extend the ones §4.1 changes.
function kitExtensions(): AnyExtension[] {
  const kit = StarterKit.configure({ underline: false, trailingNode: false, link: { openOnClick: false, autolink: false } });
  const add = getExtensionField<() => AnyExtension[]>(kit, "addExtensions", {
    name: kit.name, options: kit.options, storage: kit.storage,
  } as never);
  return add().map((ext) => {
    switch (ext.name) {
      case "doc":
        return ext.extend({ content: "entryTitle entrySubtitle entryBody entryNotes" });
      case "bold": case "italic": case "strike": case "link":
        return ext.extend({ group: "formatting" });
      case "code":
        // Tiptap default excludes "_" would refuse annotations (§4.1).
        return ext.extend({ excludes: "formatting" });
      case "blockquote": case "listItem":
        return ext.extend({ marks: "annotation anchor" });
      default:
        return ext;
    }
  });
}

export function entryExtensions(extra: AnyExtension[] = []): AnyExtension[] {
  return [
    ...kitExtensions(),
    Image,
    Mathematics.configure({ katexOptions: { throwOnError: false } }),
    EntryTitle, EntrySubtitle, EntryBody, EntryNotes, AnnotationNote,
    Annotation, Anchor, BlockAnchor, Citation, Embed,
    ...extra,
  ];
}

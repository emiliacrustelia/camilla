// S11 path 1: KaTeX through @tiptap/extension-mathematics' node views (the editor, DEC-6/DEC-7).
// The extension calls katex.render(node.attrs.latex, el, katexOptions) and passes the options
// through unchanged, so display mode must be set per node type (BlockMath vs InlineMath).
import { Editor } from "@tiptap/core";
import { StarterKit } from "@tiptap/starter-kit";
import { BlockMath, InlineMath, Mathematics } from "@tiptap/extension-mathematics";
import katex from "katex";
import { KATEX_OPTIONS, optionsFor } from "../options.mjs";

const editor = new Editor({
  element: document.getElementById("editor"),
  extensions: [StarterKit, BlockMath.configure({ katexOptions: optionsFor("display") }), InlineMath.configure({ katexOptions: optionsFor("inline") })],
  content: "<p></p>",
});
// "Naive" set-up from the extension's README: one katexOptions for both node types.
const naive = new Editor({
  element: document.getElementById("editor-naive"),
  extensions: [StarterKit, Mathematics.configure({ katexOptions: { ...KATEX_OPTIONS } })],
  content: "<p></p>",
});

const docFor = (it) => it.mode === "display"
  ? { type: "doc", content: [{ type: "blockMath", attrs: { latex: it.tex } }] }
  : { type: "doc", content: [{ type: "paragraph", content: [{ type: "inlineMath", attrs: { latex: it.tex } }] }] };

function read(ed, it) {
  const root = ed.view.dom;
  if (it.mode === "display") {
    const w = root.querySelector('div[data-type="block-math"]');
    if (w.classList.contains("block-math-error")) return { error: true, html: w.innerHTML };
    return { html: w.querySelector(".block-math-inner").innerHTML };
  }
  const w = root.querySelector('span[data-type="inline-math"]');
  return { error: w.classList.contains("inline-math-error"), html: w.innerHTML };
}

// Results go back as SHA-256 digests (plus the text itself when under 64 kB), one formula per
// call, so megabyte outputs (m27, m28) don't cross the CDP/BiDi channel whole.
const enc = new TextEncoder();
const digest = async (s) => [...new Uint8Array(await crypto.subtle.digest("SHA-256", enc.encode(s)))].map((b) => b.toString(16).padStart(2, "0")).join("");
const pack = async (s) => ({ sha: await digest(s), len: s.length, text: s.length < 65536 ? s : null });

window.s11tiptap = {
  katexVersion: katex.version,
  async runOne(it, { naiveToo = false } = {}) {
    const t0 = performance.now();
    editor.commands.setContent(docFor(it));
    const ms = performance.now() - t0;
    const { html, error } = read(editor, it);
    const r = { id: it.id, mode: it.mode, ms, error: !!error, html: await pack(html), str: await pack(katex.renderToString(it.tex, optionsFor(it.mode))) };
    editor.commands.setContent("<p></p>");
    if (naiveToo) { naive.commands.setContent(docFor(it)); r.naive = await pack(read(naive, it).html); naive.commands.setContent("<p></p>"); }
    return r;
  },
};
window.s11ready = true;

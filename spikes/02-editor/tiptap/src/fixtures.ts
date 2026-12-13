// S03b/S03d: hand-written Tiptap JSON fixtures equivalent to annotation_ref cases.
// Each names the oracle input it is compared against (case file or source under e2e/sources).
import type { JSONContent } from "@tiptap/core";
import type { SideData } from "./adapter";

type M = { type: string; attrs?: Record<string, unknown> };
const ann = (id: string): M => ({ type: "annotation", attrs: { id } });
const anc = (id: string): M => ({ type: "anchor", attrs: { id } });
const bold: M = { type: "bold" };
const italic: M = { type: "italic" };
const code: M = { type: "code" };
const t = (text: string, ...marks: M[]): JSONContent => (marks.length ? { type: "text", text, marks } : { type: "text", text });
const math = (latex: string, ...marks: M[]): JSONContent => ({ type: "inlineMath", attrs: { latex }, ...(marks.length ? { marks } : {}) });
const cite = (key: string, locator: string, ...marks: M[]): JSONContent => ({ type: "citation", attrs: { key, locator }, ...(marks.length ? { marks } : {}) });
const p = (content: JSONContent[], anchor_block?: string): JSONContent => ({ type: "paragraph", ...(anchor_block ? { attrs: { anchor_block } } : {}), content });
const note = (id: string, ...content: JSONContent[]): JSONContent => ({ type: "annotationNote", attrs: { id }, content });
const doc = (title: JSONContent[], subtitle: JSONContent[], body: JSONContent[], notes: JSONContent[]): JSONContent => ({
  type: "doc",
  content: [
    title.length ? { type: "entryTitle", content: title } : { type: "entryTitle" },
    subtitle.length ? { type: "entrySubtitle", content: subtitle } : { type: "entrySubtitle" },
    { type: "entryBody", content: body },
    notes.length ? { type: "entryNotes", content: notes } : { type: "entryNotes" },
  ],
});
const side = (front_matter: string, references = "", excerpts = ""): SideData => ({ front_matter, references, excerpts });
const FM = 'format = "blog-entry/1"';

export interface Fixture { name: string; oracle: string; doc: JSONContent; side: SideData; note?: string }

export const fixtures: Fixture[] = [
  {
    name: "v02_crossing_ab", oracle: "case:v02_crossing_ab", side: side(FM),
    doc: doc([t("Crossing")], [], [
      p([t("One "), t("two ", ann("a")), t("three", ann("a"), ann("b")), t(" four", ann("b")), t(" five.")]),
    ], [note("a", t("Note A.")), note("b", t("Note B."))]),
  },
  {
    name: "v03_nesting", oracle: "case:v03_nesting", side: side(FM),
    doc: doc([t("Nesting")], [], [
      p([t("Alpha ", ann("a")), t("beta", ann("a"), ann("b")), t(" gamma", ann("a")), t(" delta.")]),
    ], [note("a", t("Outer.")), note("b", t("Inner."))]),
  },
  {
    name: "v14_three_way_overlap", oracle: "case:v14_three_way_overlap", side: side(FM),
    doc: doc([t("Chain")], [], [
      p([t("A "), t("b ", ann("p")), t("c ", ann("p"), ann("q")), t("d", ann("p"), ann("q"), ann("r")),
        t(" e", ann("q"), ann("r")), t(" f", ann("r")), t(" g.")]),
    ], [note("p", t("P.")), note("q", t("Q.")), note("r", t("R."))]),
  },
  {
    name: "v18_cover_inline_code", oracle: "case:v18_cover_inline_code", side: side(FM),
    doc: doc([t("Inline code")], [], [
      p([t("Call "), t("foo(bar)", code, ann("a")), t(" now, and "), t("then ", ann("b")), t("baz()", code, ann("b")),
        t(" too", ann("b")), t(".")]),
    ], [note("a", t("Covers exactly one code span.")), note("b", t("Text plus a whole code span."))]),
  },
  {
    // I5 probe: the same case, but both spans stop or start inside a code run. The plugin
    // must snap them outward so the result equals v18.
    name: "v18_partial_code_snapped", oracle: "case:v18_cover_inline_code", side: side(FM),
    note: "I5: boundaries inside `foo(bar)` and `baz()` snap outward",
    doc: doc([t("Inline code")], [], [
      p([t("Call "), t("foo(", code, ann("a")), t("bar)", code), t(" now, and "), t("then ", ann("b")), t("ba", code),
        t("z()", code, ann("b")), t(" too", ann("b")), t(".")]),
    ], [note("a", t("Covers exactly one code span.")), note("b", t("Text plus a whole code span."))]),
  },
  {
    name: "v24_worked_example_1", oracle: "case:v24_worked_example_1",
    side: side('format = "blog-entry/1"\nslug = "on-margins"\ndate = 2026-12-09'),
    doc: doc([t("On "), t("margins", ann("t7"))], [t("Why notes belong "), t("beside the text", ann("s2"))], [
      p([t("Readers skim. A "), t("margin note ", bold), t("lets them", bold, ann("k3")), t(" choose how ", ann("k3")),
        t("deep to go", ann("k3"), ann("q9")), t(", and ", ann("q9")), math("e^{i\\pi}+1=0", ann("q9")),
        t(" stays whole", ann("q9")), t(".")]),
      p([t("A second paragraph", ann("n5"))]),
      { type: "image", attrs: { src: "margin.png", alt: "A page with notes in the margin" }, marks: [ann("n5"), ann("p4")] },
      p([t("ends here", ann("n5")), t(".")]),
    ], [
      note("t7", t("From Latin "), t("margo", italic), t(', "edge".')),
      note("s2", t("Tufte popularised this layout.")),
      note("k3", t("Starts inside "), t("bold", bold), t(" and ends after it.")),
      note("q9", t("Crosses note 3 and covers "), math("e^{i\\pi}+1=0"), t(" whole.")),
      note("n5", t("Runs across a picture into the next paragraph.")),
      note("p4", t("Covers the picture only.")),
    ]),
  },
  {
    name: "v39_worked_example_3", oracle: "case:v39_worked_example_3",
    side: side('format = "blog-entry/1"\nid = "01jfz3k2q8m4v7x9b2c5d8e1f0"', "(references part, raw TOML kept verbatim)", "(excerpts part, raw TOML kept verbatim)"),
    doc: doc([t("Margins and "), t("sources", ann("t1"))], [], [
      p([t("Margin notes help readers "), cite("smith2020", "p. 45"), t(", though "), t("some disagree ", ann("n1")),
        cite("doe2021", "", ann("n1")), t(".")], "claim"),
      p([t("A margin is the space ", anc("defn")), t("beside the text", ann("n2"), anc("defn")), t(", where notes live", ann("n2")),
        t(" "), cite("smith2020", "p. 45"), t(".")]),
      p([t("An earlier post said it best:")]),
      { type: "embed", attrs: { kind: "tx", entry: "01jfz3k2q8m4v7x9b2c5d8e1f9", anchor_ref: "margins" } },
      p([t("And one essay puts it this way:")]),
      { type: "embed", attrs: { kind: "ex", capture: "q1" } },
    ], [
      note("t1", t("Each source is listed at the end.")),
      note("n1", t("Covers a citation whole.")),
      note("n2", t("Crossed by the anchor "), t("defn", code), t(".")),
    ]),
  },
  {
    // S03d: draft-3 nodes together with annotations (own source: e2e/sources/d3_coexist.md).
    name: "d3_coexist", oracle: "source:d3_coexist.md",
    side: side(FM, "(references part, raw TOML kept verbatim)"),
    note: "annotation over a citation atom; range anchor inside an annotated run; annotated embed; anchor over inline code",
    doc: doc([t("Coexist")], [], [
      p([t("Some "), t("text with ", ann("a")), t("an anchor", ann("a"), anc("inner")), t(" and ", ann("a")),
        cite("smith2020", "p. 3", ann("a")), t(" end.")], "intro"),
      { type: "embed", attrs: { kind: "tx", entry: "01jfz3k2q8m4v7x9b2c5d8e1f9", anchor_ref: "margins" }, marks: [ann("b")] },
      p([t("Run ", ann("c")), t("x()", code, ann("c"), anc("k")), t(" now", ann("c")), t(".")]),
    ], [
      note("a", t("Covers a citation and contains an anchor.")),
      note("b", t("Covers an embed.")),
      note("c", t("Covers text and code; the anchor covers the code.")),
    ]),
  },
];

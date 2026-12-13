// S11: the KaTeX options proposed for M16 (04 M16, T8.4; DEC-7). One object, used unchanged by
// the editor (Tiptap's Mathematics extension) and the published site's bootstrap (spec §3.5).
// displayMode is added per formula: false for inline math, true for display math.
// Keep this a plain JSON-able object: no `macros` object (KaTeX mutates a caller-supplied one on
// \gdef, so a shared object would leak definitions between formulas) and no trust callback.
export const KATEX_VERSION = "0.18.10";
export const KATEX_OPTIONS = Object.freeze({
  trust: false,          // M16: no \href, \url, \includegraphics, \html* output
  maxExpand: 1000,       // M16: macro expansion budget (CVE-2024-28243, -28244 fixed in 0.16.10)
  maxSize: 10,           // M16: cap user sizes (\rule, \kern, \hspace) at 10 em; see the report
  strict: "error",       // M16: non-LaTeX input and \html* extensions are parse errors; see the report
  throwOnError: false,   // spec §3.5: a bad formula renders as an error span, never throws
  output: "htmlAndMathml", // KaTeX default, stated explicitly: MathML for assistive technology
});
export const optionsFor = (mode) => ({ ...KATEX_OPTIONS, displayMode: mode === "display" });

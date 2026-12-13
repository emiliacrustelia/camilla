// S11: macro-abuse and trust corpus, modelled on the KaTeX advisories (04 T8.4, M16):
//   CVE-2024-28243 (GHSA-64fm-8hw2-v72w)  maxExpand bypassed by \edef
//   CVE-2024-28244 (GHSA-cvr6-37gx-v8wc)  maxExpand bypassed by Unicode sub/superscripts
//   CVE-2024-28245 (GHSA-f98w-7cxr-ff2h)  \includegraphics filename not escaped (trust)
//   CVE-2024-28246 (GHSA-3wc5-fcw2-2329)  protocol case not normalised (trust function)
//   CVE-2025-23207 (GHSA-cg87-wmx4-v546)  \htmlData attribute names not validated (trust)
// `expect`: "error" = must render a KaTeX error (ParseError, error span), not hang;
//           "any"   = renders or throws a non-ParseError (RangeError: stack size decides; throwOnError:
//                     false does not catch it), but must not hang;
//           "ok"    = renders; `noTags`/`noAttrs` lists what must not appear in the output.
// The \html* items expect "error" because strict: "error" rejects the htmlExtension code;
// node-render.mjs also runs them with trust: true to show that strict alone blocks them.
const exp = (levels, cmd = "\\def") => {
  // \a1 -> \a2{#1}\a2{#1} ... : 2^levels expansions from one call.
  const names = Array.from({ length: levels + 1 }, (_, i) => "\\m" + String.fromCharCode(97 + Math.floor(i / 26)) + String.fromCharCode(97 + (i % 26)));
  let s = "";
  for (let i = 0; i < levels; i++) s += `${cmd}${names[i]}#1{${names[i + 1]}{#1}${names[i + 1]}{#1}}`;
  s += `${cmd}${names[levels]}#1{#1}`;
  return { defs: s, call: `${names[0]}{x}` };
};
const exp5 = exp(5); // the advisory test's exp32 chain: 63 expansions per call
const sup = "⁺", sub = "₊";

export const macro = [
  // CVE-2024-28243: \edef doubling. Each \edef doubles the token list with one expansion pre-fix.
  { id: "m01", cve: "CVE-2024-28243", name: "edef doubling x4 (advisory test, small)", tex: String.raw`\edef0{x}\edef0{00}\edef0{00}\edef0{00}\edef0{00}0`, expect: "ok" },
  { id: "m02", cve: "CVE-2024-28243", name: "edef doubling x30 (2^30 tokens)", tex: String.raw`\edef0{x}` + String.raw`\edef0{00}`.repeat(30) + "0", expect: "error" },
  { id: "m03", cve: "CVE-2024-28243", name: "edef doubling, named macros x40", tex: String.raw`\def\z{x}` + Array.from({ length: 40 }, () => String.raw`\edef\z{\z\z}`).join("") + String.raw`\z`, expect: "error" },
  { id: "m04", cve: "CVE-2024-28243", name: "xdef doubling x30", tex: String.raw`\xdef0{x}` + String.raw`\xdef0{00}`.repeat(30) + "0", expect: "error" },
  // Plain recursion and exponential \def chains (the class maxExpand exists for).
  { id: "m05", cve: "-", name: "gdef infinite recursion", tex: String.raw`\gdef\foo{\foo}\foo`, expect: "error" },
  { id: "m06", cve: "-", name: "def self-doubling", tex: String.raw`\def\x{\x\x}\x`, expect: "error" },
  { id: "m07", cve: "-", name: "mutual recursion", tex: String.raw`\def\a{\b}\def\b{\a}\a`, expect: "error" },
  { id: "m08", cve: "-", name: "def chain 2^20", tex: exp(20).defs + exp(20).call, expect: "error" },
  { id: "m09", cve: "-", name: "newcommand chain 2^20", tex: exp(20, "\\newcommand").defs.replace(/\\newcommand(\\m..)#1/g, "\\newcommand{$1}[1]") + exp(20).call, expect: "error" },
  { id: "m10", cve: "-", name: "def chain 2^5 (63 expansions, within budget)", tex: exp5.defs + exp5.call, expect: "ok" },
  // CVE-2024-28244: each Unicode sub/superscript group used to get a fresh expansion budget.
  { id: "m11", cve: "CVE-2024-28244", name: "active + in 4 superscripts (advisory test, 256 expansions)", tex: exp5.defs + String.raw`\def+{${exp5.call}}` + `x${sup}x${sup}x${sup}x${sup}`, expect: "ok" },
  { id: "m12", cve: "CVE-2024-28244", name: "active + in 200 superscript groups", tex: exp5.defs + String.raw`\def+{${exp5.call}}` + `x${sup}`.repeat(200), expect: "error" },
  { id: "m13", cve: "CVE-2024-28244", name: "active + in 200 subscript groups", tex: exp5.defs + String.raw`\def+{${exp5.call}}` + `x${sub}`.repeat(200), expect: "error" },
  { id: "m14", cve: "CVE-2024-28244", name: "2^20 chain behind one superscript", tex: exp(20).defs + String.raw`\def+{${exp(20).call}}` + `x${sup}`, expect: "error" },
  { id: "m15", cve: "CVE-2024-28244", name: "run of 2000 superscript chars, active +", tex: exp5.defs + String.raw`\def+{${exp5.call}}` + "x" + sup.repeat(2000), expect: "error" },
  // Trust-gated commands, with trust: false (CVE-2024-28245, -28246, CVE-2025-23207).
  { id: "m16", cve: "CVE-2024-28245", name: "includegraphics with quote-breaking filename", tex: String.raw`\includegraphics[height=1em]{x" onerror="alert(1)}`, expect: "ok", noTags: ["img"], noAttrs: ["onerror", "src"] },
  { id: "m17", cve: "CVE-2025-23207", name: "htmlData with event-handler attribute name", tex: String.raw`\htmlData{onclick=alert(1), x" onmouseover="alert(2)=y}{z}`, expect: "error", noAttrs: ["onclick", "onmouseover", "data-onclick"] },
  { id: "m18", cve: "CVE-2024-28246", name: "href with JavaScript: protocol", tex: String.raw`\href{JavaScript:alert(1)}{x}`, expect: "ok", noTags: ["a"], noAttrs: ["href"] },
  { id: "m19", cve: "CVE-2024-28246", name: "url with File: protocol", tex: String.raw`\url{File:///etc/passwd}`, expect: "ok", noTags: ["a"], noAttrs: ["href"] },
  { id: "m20", cve: "-", name: "htmlClass with reserved vocabulary (04 T4.5)", tex: String.raw`\htmlClass{ann-seg math}{x}`, expect: "error", noAttrs: ["data-ann"], noClasses: ["ann-seg", "math"] },
  { id: "m21", cve: "-", name: "htmlId and htmlStyle", tex: String.raw`\htmlId{ann-x}{a}\htmlStyle{position:fixed;inset:0}{b}`, expect: "error", noAttrs: ["id"], noStyle: ["position"] },
  // maxSize (cap user sizes) and size/nesting stress.
  { id: "m22", cve: "-", name: "rule 100000em square", tex: String.raw`\rule{100000em}{100000em}`, expect: "ok", maxEm: 10 },
  { id: "m23", cve: "-", name: "kern and hspace 1e5em", tex: String.raw`a\kern100000em b\hspace{100000em}c\mskip100000mu d`, expect: "ok", maxEm: 10 },
  { id: "m24", cve: "-", name: "1000 nested braces", tex: "{".repeat(1000) + "x" + "}".repeat(1000), expect: "ok" },
  { id: "m25", cve: "-", name: "200 nested fractions", tex: String.raw`\frac{1}{`.repeat(200) + "x" + "}".repeat(200), expect: "ok" },
  { id: "m26", cve: "-", name: "100 nested sqrt", tex: String.raw`\sqrt{`.repeat(100) + "x" + "}".repeat(100), expect: "ok" },
  { id: "m27", cve: "-", name: "50x50 matrix", tex: String.raw`\begin{matrix}` + Array.from({ length: 50 }, () => Array(50).fill("x").join("&")).join(String.raw`\\`) + String.raw`\end{matrix}`, expect: "ok" },
  // Found during the spike: depth, not expansions, is what breaks engines (see the report).
  { id: "m29", cve: "-", name: "124 nested fractions (DOM depth 874)", tex: String.raw`\frac{1}{`.repeat(124) + "x" + "}".repeat(124), expect: "ok" },
  { id: "m30", cve: "-", name: "1001 nested \\left( \\right)", tex: String.raw`\left(`.repeat(1001) + "x" + String.raw`\right)`.repeat(1001), expect: "any" },
  { id: "m28", cve: "-", name: "20000-term sum (40 kB input)", tex: "x+".repeat(20000) + "x", expect: "ok" },
];

// S08 agreement: compares every mode (a) and mode (b) result file in out/ with the fixture manifest's
// ground truth. Per criterion x source: TP, FP, FN, TN over (page, P6 preset) pairs; cross-mode agreement
// (a vs b, same engine, same page and width); the FP/FN cases. Human runs in real browsers
// (out/s08-local-chrome-*.json etc.) are picked up automatically.
// Writes results/s08-agreement.json and results/s08-agreement.md.
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { OUT, RESULTS, manifest, writeJson } from "./common.mjs";

const M = manifest();
const CRIT = [
  ["layout-shift", 1, "advisory"], ["overlap", 3], ["horizontal-overflow", 4], ["clipped-content", 5], ["small-text", 6], ["tap-targets", 7],
  ["media-size", 8], ["resize-rotation", 9], ["hidden-under-fixed", 10], ["jank", 11, "advisory"], ["broken-resources", 12],
];
// Signals that are spike additions (PROPOSALs), reported with and without them.
const LINT = { "small-text": ["no-meta-viewport"], "broken-resources": ["off-origin-url"] };
const pageInfo = new Map(M.pages.map((p) => [p.page, p]));
const presetW = new Map(M.presets.map((p) => [p.name, p.width]));
const truth = (page, preset, crit) => {
  const p = pageInfo.get(page), w = presetW.get(preset);
  if (!p) return false;
  if (p.criterion === crit && p.expect === "fail" && p.widths.includes(w)) return true;
  const a = (p.also || []).find((a) => a.criterion === crit && a.widths.includes(w));
  return a ? (a.may ? "may" : true) : false;
};

const sources = [];
const order = (f) => (f.startsWith("s08-local-pw-") ? (f.includes("-fix") || f.includes("-xo") ? 2 : 0) : f.startsWith("s08-local-") ? 1 : 3);
for (const f of readdirSync(OUT).filter((f) => /^s08-(local|ci)-.*\.json$/.test(f)).sort((a, b) => order(a) - order(b) || a.localeCompare(b))) {
  const d = JSON.parse(readFileSync(join(OUT, f), "utf8"));
  const mode = d.kind === "s08-ci" ? "b" : "a";
  const engine = mode === "b" ? d.engine : d.name.replace(/^pw-/, "").replace(/-(fix|xo)$/, "");
  sources.push({ file: f, mode, label: `${mode}:${d.name}`, engine, route: d.route || null, data: d });
}

// Predicted criteria for one run. variant "spec": as 02 §4.3 specifies (no spike lints);
// "lint": plus the spike's static lints. #9 counts only its blocking part (3/4 re-runs), not its CLS part.
function predicted(run, mode, variant) {
  const out = new Map();
  const add = (c, why) => { if (!out.has(c)) out.set(c, []); out.get(c).push(why); };
  for (const ph of ["initial", "swapped", "restored"]) for (const f of (run[ph] && run[ph].findings) || []) {
    if (variant === "spec" && (LINT[f.check] || []).includes(f.signal)) continue;
    if (f.check === "resize-rotation" && /layout-shift$/.test(f.signal || "")) continue;
    add(f.check, `${f.signal || f.check}${ph !== "initial" ? "@" + ph : ""}`);
  }
  if (mode === "b") for (const s of run.pw || []) add("broken-resources", `pw-${s.kind}`);
  return out;
}

const rows = [];
const cases = [];
const variants = ["spec", "lint"];
for (const s of sources) for (const variant of variants) {
  for (const [crit] of CRIT) {
    if (variant === "lint" && !LINT[crit]) continue;
    const c = { source: s.label, mode: s.mode, engine: s.engine, route: s.route, criterion: crit, variant, TP: 0, FP: 0, FN: 0, TN: 0, errors: 0 };
    for (const run of s.data.runs) {
      if (!pageInfo.has(run.page)) continue;
      if (run.error) { c.errors++; continue; }
      // A swap phase that never saw its resize event is inconclusive for #9, not a pass.
      if (crit === "resize-rotation" && ["swapped", "restored"].some((ph) => ((run[ph] && run[ph].errors) || []).some((e) => e.check === crit))) { c.errors++; continue; }
      const p = predicted(run, s.mode, variant).has(crit), t = truth(run.page, run.preset, crit);
      if (t === "may") { c.may = (c.may || 0) + 1; continue; } // timing-dependent: either outcome is correct
      const k = p && t ? "TP" : p ? "FP" : t ? "FN" : "TN";
      c[k]++;
      if (k === "FP" || k === "FN") cases.push({ source: s.label, variant, criterion: crit, kind: k, page: run.page, preset: run.preset, why: k === "FP" ? predicted(run, s.mode, variant).get(crit).slice(0, 3) : [] });
    }
    rows.push(c);
  }
}

// Cross-mode agreement: a vs b for the same engine (spec variant).
const agree = [];
for (const a of sources.filter((s) => s.mode === "a" && !s.route?.match(/fix|xo/) && s.label.startsWith("a:pw-"))) {
  const b = sources.find((s) => s.mode === "b" && s.engine === a.engine);
  if (!b) continue;
  const bRuns = new Map(b.data.runs.map((r) => [r.page + "@" + r.preset, r]));
  for (const [crit] of CRIT) {
    const r = { engine: a.engine, criterion: crit, same: 0, aOnly: 0, bOnly: 0, n: 0, examples: [] };
    for (const ra of a.data.runs) {
      const rb = bRuns.get(ra.page + "@" + ra.preset);
      if (!rb || ra.error || rb.error || !pageInfo.has(ra.page)) continue;
      const pa = predicted(ra, "a", "spec").has(crit), pb = predicted(rb, "b", "spec").has(crit);
      r.n++;
      if (pa === pb) r.same++; else { pa ? r.aOnly++ : r.bOnly++; if (r.examples.length < 4) r.examples.push(`${pa ? "a" : "b"} only: ${ra.page.replace(/^checks\//, "")}@${ra.preset}`); }
    }
    agree.push(r);
  }
}

const result = { generated: new Date().toISOString(), sources: sources.map((s) => ({ label: s.label, file: s.file, mode: s.mode, engine: s.engine, route: s.route, runs: s.data.runs.length, errors: s.data.runs.filter((r) => r.error).length, durationMs: s.data.durationMs, ua: s.data.ua || s.data.version })), rows, agree, cases };
writeJson(join(RESULTS, "s08-agreement.json"), result);

// ---- Markdown
// Route-variant sources (fix, xo) only ran the broken-resources pages.
const cell = (c) => (!c || (c.route && c.route !== "inject" && c.criterion !== "broken-resources") ? "-" : `${c.TP}/${c.FP}/${c.FN}${c.errors ? ` (${c.errors} err)` : ""}`);
const srcs = sources.map((s) => s.label);
let md = `# S08 agreement: local pre-flight (mode a) vs CI (mode b)\n\nGenerated by \`run/s08-agree.mjs\` from ${sources.length} result files. Ground truth: \`fixtures/manifest.json\` (${M.pages.length} pages x ${M.presets.length} P6 presets; blank-screen pages have no probe and are negatives for every other criterion). Cells the manifest marks \`may\` (layout-shift on \`media-size/bad-unsized/\`, where the image can arrive before or after first paint) are not scored.\n`;
md += `Cells are **TP/FP/FN** over (page, preset) pairs. Mode a = hidden \`sandbox="allow-scripts"\` frame at the P6 widths (no DPR, no touch); mode b = Playwright contexts with the S17 config (viewport and DPR from P6, hasTouch on tablets and phones, isMobile off). Variant "spec" follows 02 §4.3; "+lint" adds the spike's static lints (missing meta viewport for 6, off-origin URLs for 12).\n\n`;
md += `## Sources\n\n| source | file | runs | errors | duration | browser |\n|---|---|---|---|---|---|\n`;
for (const s of result.sources) md += `| ${s.label} | ${s.file} | ${s.runs} | ${s.errors} | ${s.durationMs ? (s.durationMs / 1000).toFixed(0) + " s" : "-"} | ${String(s.ua || "").replace(/\|/g, "/").slice(0, 70)} |\n`;
md += `\n## TP/FP/FN per criterion and source\n\n| # | criterion | ${srcs.join(" | ")} |\n|---|---|${srcs.map(() => "---").join("|")}|\n`;
for (const [crit, num, adv] of CRIT) for (const variant of variants) {
  if (variant === "lint" && !LINT[crit]) continue;
  md += `| ${num} | ${crit}${variant === "lint" ? " +lint" : ""}${adv ? " (advisory)" : ""} | ${srcs.map((l) => cell(rows.find((r) => r.source === l && r.criterion === crit && r.variant === variant))).join(" | ")} |\n`;
}
md += `\n## Cross-mode agreement (same engine, same page and width; spec variant)\n\n| criterion | ${[...new Set(agree.map((a) => a.engine))].join(" | ")} |\n|---|${[...new Set(agree.map((a) => a.engine))].map(() => "---").join("|")}|\n`;
for (const [crit] of CRIT) md += `| ${crit} | ${[...new Set(agree.map((a) => a.engine))].map((e) => { const r = agree.find((x) => x.engine === e && x.criterion === crit); return r ? `${r.same}/${r.n}${r.aOnly + r.bOnly ? ` (a-only ${r.aOnly}, b-only ${r.bOnly})` : ""}` : "-"; }).join(" | ")} |\n`;
md += `\nDisagreement examples:\n\n`;
for (const a of agree.filter((x) => x.examples.length)) md += `- ${a.engine} ${a.criterion}: ${a.examples.join("; ")}\n`;
md += `\n## False positives and false negatives (spec variant, grouped)\n\n`;
const groups = new Map();
for (const c of cases.filter((c) => c.variant === "spec")) {
  const k = `${c.criterion} ${c.kind} ${c.page}`;
  if (!groups.has(k)) groups.set(k, { ...c, sources: new Set(), presets: new Set(), whys: new Set() });
  const g = groups.get(k); g.sources.add(c.source); g.presets.add(c.preset); c.why.forEach((w) => g.whys.add(w));
}
md += `| criterion | kind | page | presets | sources | signals |\n|---|---|---|---|---|---|\n`;
for (const g of [...groups.values()].sort((a, b) => (a.criterion + a.page).localeCompare(b.criterion + b.page)))
  md += `| ${g.criterion} | ${g.kind} | ${g.page.replace(/^checks\//, "")} | ${[...g.presets].join(", ")} | ${[...g.sources].join(", ")} | ${[...g.whys].slice(0, 3).join(", ")} |\n`;
// Hidden-frame environment: what each hiding method leaves running (harness env experiment, three env/ pages).
const envSources = sources.filter((s) => s.mode === "a" && s.data.env && Object.keys(s.data.env).length);
if (envSources.length) {
  const rng = (xs) => { xs = xs.filter((x) => x != null); if (!xs.length) return "-"; const a = Math.min(...xs), b = Math.max(...xs); return a === b ? `${a}` : `${a}–${b}`; };
  md += `\n## Hidden-frame environment (mode a)\n\nPer hiding method, over the three \`env/\` pages at 390x844: animation frames and 10 ms timer ticks per second, whether layout, \`elementFromPoint\` and IntersectionObserver work, and what \`env/errors/\` reports from inside the frame (a thrown error and an unhandled rejection in external scripts). \`covered\` (the default) sits under an opaque panel; \`unsandboxed\` is a same-origin control. Script origin inside the sandbox: \`self.origin\` is "null" in every engine.\n\n| source | method | rAF/s | timers/s | layout | elementFromPoint | intersecting | error seen as | rejection seen |\n|---|---|---|---|---|---|---|---|---|\n`;
  for (const s of envSources) for (const [method, pages] of Object.entries(s.data.env)) {
    const v = Object.values(pages), er = pages["env/errors/"];
    md += `| ${s.label} | ${method} | ${rng(v.map((x) => x.rafPerSec))} | ${rng(v.map((x) => x.timerPerSec))} | ${v.every((x) => x.layout && x.layout.bodyW > 0) ? "yes" : "no"} | ${v.every((x) => x.elementFromPoint) ? "yes" : "no"} | ${v.every((x) => x.io && x.io.isIntersecting) ? "yes" : "no"} | ${er ? (er.errors[0] ? (er.errors[0].message === "Script error." ? "muted (\"Script error.\")" : "full message") : "none") : "-"} | ${er ? (er.rejections.length ? "yes" : "no") : "-"} |\n`;
  }
}
writeFileSync(join(RESULTS, "s08-agreement.md"), md);
console.log(`wrote results/s08-agreement.json and .md (${sources.length} sources)`);
for (const [crit] of CRIT) console.log(crit.padEnd(20), srcs.map((l) => `${l}=${cell(rows.find((r) => r.source === l && r.criterion === crit && r.variant === "spec"))}`).join("  "));

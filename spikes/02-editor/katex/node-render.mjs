// S11 Node runner: renders the spec, common and macro corpora with katex.renderToString under
// KATEX_OPTIONS, one worker thread per formula with a hard 10 s timeout (to prove "no hang").
// Records time (cold, and median of 20 warm runs), the error raised, strict codes, output size
// and sha256, and checks the macro corpus expectations. Writes results/node.json.
import { Worker, isMainThread, parentPort, workerData } from "node:worker_threads";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const here = dirname(fileURLToPath(import.meta.url));

if (!isMainThread) {
  const { default: katex } = await import("katex");
  const { optionsFor } = await import("./options.mjs");
  const { tex, mode, extra } = workerData;
  const opts = { ...optionsFor(mode), ...(extra || {}) };
  let codes = [];
  const run = () => katex.renderToString(tex, { ...opts, strict: (code) => { codes.push(code); return opts.strict; } });
  // strict as a function that returns the configured level keeps behaviour and records the code.
  const t0 = performance.now();
  let html, threw = null;
  try { html = run(); } catch (e) { threw = String(e && e.message || e); }
  const cold = performance.now() - t0;
  const warm = [];
  for (let i = 0, t1 = performance.now(); i < 20 && threw === null && performance.now() - t1 < 2000; i++) { const t = performance.now(); run(); warm.push(performance.now() - t); }
  warm.sort((a, b) => a - b);
  const plain = threw === null ? katex.renderToString(tex, opts) : null; // the real call, string strict
  parentPort.postMessage({ cold, warmMedian: warm.length ? warm[warm.length >> 1] : null, threw, codes: [...new Set(codes)], html: plain });
} else {
  const { default: katex } = await import("katex");
  const { KATEX_OPTIONS, KATEX_VERSION, optionsFor } = await import("./options.mjs");
  const { common } = await import("./corpus/common.mjs");
  const { macro } = await import("./corpus/macro.mjs");
  const spec = JSON.parse(readFileSync(join(here, "corpus/spec.json"), "utf8")).items;
  if (katex.version !== KATEX_VERSION) throw new Error(`katex ${katex.version} != pinned ${KATEX_VERSION}`);

  const inWorker = (item, extra) => new Promise((resolve) => {
    const w = new Worker(fileURLToPath(import.meta.url), { workerData: { tex: item.tex, mode: item.mode || "inline", extra } });
    const timer = setTimeout(() => { w.terminate(); resolve({ timeout: true }); }, 10_000);
    w.once("message", (m) => { clearTimeout(timer); w.terminate(); resolve(m); });
    w.once("error", (e) => { clearTimeout(timer); resolve({ threw: "worker: " + e.message }); });
  });

  const sha = (s) => createHash("sha256").update(s).digest("hex").slice(0, 16);
  const isError = (html) => html !== null && html.includes('class="katex-error"');
  const errTitle = (html) => (html.match(/title="([^"]*)"/) || [])[1]?.replace(/&#x27;/g, "'").slice(0, 80) || "";

  const checkMacro = (it, html) => {
    const fails = [];
    if (it.expect === "any") return [];
    if (html === null) return ["threw"];
    if (it.expect === "error" && !isError(html)) fails.push("expected error span");
    if (it.expect === "ok" && isError(html)) fails.push("unexpected error: " + errTitle(html));
    for (const t of it.noTags || []) if (new RegExp(`<${t}[\\s>]`).test(html)) fails.push(`<${t}> present`);
    // Attribute checks look only inside start tags (the TeX source is echoed, escaped, as text).
    const tags = [...html.matchAll(/<[a-zA-Z][^>]*>/g)].map((m) => m[0]);
    for (const a of it.noAttrs || []) if (tags.some((t) => new RegExp(`\\s${a}=`).test(t))) fails.push(`${a}= present`);
    for (const c of it.noClasses || []) if (tags.some((t) => new RegExp(`class="[^"]*\\b${c}\\b`).test(t))) fails.push(`class ${c} present`);
    for (const s of it.noStyle || []) if (tags.some((t) => new RegExp(`style="[^"]*${s}`).test(t))) fails.push(`style ${s} present`);
    if (it.maxEm) {
      const attrs = tags.flatMap((t) => [...t.matchAll(/(?:style|width|height|depth|voffset)="([^"]*)"/g)].map((m) => m[1])).join(" ");
      const ems = [...attrs.matchAll(/(-?[\d.]+)em/g)].map((m) => Math.abs(parseFloat(m[1])));
      const max = Math.max(...ems);
      if (max > it.maxEm + 0.5) fails.push(`size ${max}em > ${it.maxEm}em`);
    }
    return fails;
  };

  const out = { katex: katex.version, node: process.version, options: KATEX_OPTIONS, corpora: {} };
  for (const [name, items] of [["spec", spec], ["common", common], ["macro", macro]]) {
    const rows = [];
    for (const it of items) {
      const r = await inWorker(it);
      const row = { id: it.id, mode: it.mode || "inline", texBytes: Buffer.byteLength(it.tex), cold_ms: r.cold, warm_median_ms: r.warmMedian, timeout: !!r.timeout, threw: r.threw ? r.threw.slice(0, 80) : null, strictCodes: r.codes,
        error: r.html ? isError(r.html) : null, errorMessage: r.html && isError(r.html) ? errTitle(r.html) : "", htmlBytes: r.html ? Buffer.byteLength(r.html) : null, sha256_16: r.html ? sha(r.html) : null };
      if (name === "macro") Object.assign(row, { cve: it.cve, name: it.name, expect: it.expect, fails: r.timeout ? ["timeout"] : checkMacro(it, r.html ?? null) });
      rows.push(row);
    }
    out.corpora[name] = rows;
  }

  // Defence in depth: the trust-gated macro items with trust: true, and with a polluted prototype
  // (CVE-2026-103923, fixed in 0.18.2), and \gdef leakage between formulas.
  const extraRows = [];
  for (const id of ["m17", "m18", "m20", "m21"]) {
    const it = macro.find((m) => m.id === id);
    const r = await inWorker(it, { trust: true });
    const tags = (r.html || "").match(/<[a-zA-Z][^>]*>/g) || [];
    extraRows.push({ test: `${id} with trust: true (strict: "error")`, errorSpan: r.html ? isError(r.html) : null, message: r.html ? errTitle(r.html) : r.threw,
      emitted: tags.filter((t) => /^<a\s|\sdata-|\sid=|class="[^"]*\bann-seg|style="[^"]*position/.test(t)) });
  }
  {
    Object.prototype.trust = true; // simulate an application with prototype pollution
    const html = katex.renderToString(String.raw`\href{https://example.org}{x}`, { ...optionsFor("inline") });
    const htmlBare = katex.renderToString(String.raw`\href{https://example.org}{x}`, { throwOnError: false, strict: "ignore" });
    delete Object.prototype.trust;
    extraRows.push({ test: "Object.prototype.trust = true, our options", anchor: /<a\s/.test(html) });
    extraRows.push({ test: "Object.prototype.trust = true, options without trust", anchor: /<a\s/.test(htmlBare) });
  }
  {
    const shared = optionsFor("inline");
    // An undefined \leak renders as red text "\leak"; a leaked one renders the letter Q.
    const leaked = (h) => />Q</.test(h);
    katex.renderToString(String.raw`\gdef\leak{Q}`, shared);
    const html = katex.renderToString(String.raw`\leak`, shared);
    extraRows.push({ test: "\\gdef in one formula, used in the next (same options object, no macros key)", leaked: leaked(html) });
    const withMacros = { ...shared, macros: {} };
    katex.renderToString(String.raw`\gdef\leak{Q}`, withMacros);
    const html2 = katex.renderToString(String.raw`\leak`, withMacros);
    extraRows.push({ test: "same, but options carry a shared macros object", leaked: leaked(html2), macrosKeysAfter: Object.keys(withMacros.macros) });
  }
  out.extra = extraRows;
  writeFileSync(join(here, "results/node.json"), JSON.stringify(out, null, 1) + "\n");

  const f = (x) => (x === null || x === undefined ? "-" : x.toFixed(2));
  for (const [name, rows] of Object.entries(out.corpora)) {
    const errs = rows.filter((r) => r.error).length;
    const maxCold = Math.max(...rows.map((r) => r.cold_ms ?? 0));
    console.log(`\n[${name}] ${rows.length} formulas, ${errs} error spans, ${rows.filter((r) => r.timeout).length} timeouts, ${rows.filter((r) => r.threw).length} threw, max cold ${f(maxCold)} ms`);
    for (const r of rows) {
      const tag = r.fails ? (r.fails.length ? "FAIL " + r.fails.join("; ") : "pass") : "";
      if (name === "macro" || r.error || r.timeout || (r.strictCodes || []).length) console.log(`  ${r.id} ${r.mode.padEnd(7)} in=${String(r.texBytes).padStart(5)}B cold=${f(r.cold_ms).padStart(6)}ms warm=${f(r.warm_median_ms).padStart(6)}ms out=${String(r.htmlBytes).padStart(7)}B ${r.error ? "ERROR " + r.errorMessage : "ok"} ${(r.strictCodes || []).join(",")} ${tag}`);
    }
  }
  console.log("\n[extra]");
  for (const r of extraRows) console.log("  " + JSON.stringify(r));
  const macroFails = out.corpora.macro.filter((r) => r.fails.length);
  console.log(`\nmacro corpus: ${macroFails.length ? "FAIL" : "PASS"} (${out.corpora.macro.length - macroFails.length}/${out.corpora.macro.length} as expected)`);
  process.exitCode = macroFails.length ? 1 : 0;
}

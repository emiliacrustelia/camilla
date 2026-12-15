// Reparse differential for render-core's sanitizer (04 M6, T4.4; phase 09
// task 7, decision F).
//
// Reads ../../target/sanitizer-differential/cases.json (written by
// `cargo test -p render-core --test sanitizer --locked`), parses every
// sanitized output in Chromium, Firefox and WebKit with DOMParser, builds
// the same outline render-core's `outline` builds, and compares the two
// line by line. Any difference is a parser differential: markup the
// sanitizer judged in one shape that a browser builds in another.
//
//   node run.mjs [--engine=chromium|firefox|webkit] [--show=N] [--cases=path]
//
// Exits 0 when every engine agrees on every case, 1 on any difference or
// failure, 2 when cases.json is missing.

import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium, firefox, webkit } from "playwright";

const here = dirname(fileURLToPath(import.meta.url));
const ENGINES = { chromium, firefox, webkit };
const BATCH = 250;

function opt(name, fallback) {
  const hit = process.argv.find((a) => a.startsWith(`--${name}=`));
  return hit ? hit.slice(name.length + 3) : fallback;
}

const CASES = resolve(here, opt("cases", "../../target/sanitizer-differential/cases.json"));

const SHOW = Number(opt("show", "10"));
const ONLY = opt("engine", "");

/**
 * Runs in the page. For each case, the outline of the browser's parse of
 * `output`, in render-core's format:
 *   `<depth> element <ns> <name>`, `<depth> attr <name> <json>`,
 *   `<depth> text <json>`;
 * depth 0 is the top level (the children of <body> for HTML, the root
 * <svg> for an SVG file). In an SVG file, namespace declarations (xmlns,
 * xmlns:*) are not attributes in render-core's XML tree, so they are
 * skipped there too.
 */
function browserOutlines(cases) {
  const NS = {
    "http://www.w3.org/1999/xhtml": "html",
    "http://www.w3.org/2000/svg": "svg",
    "http://www.w3.org/1998/Math/MathML": "mathml",
  };
  const XMLNS = "http://www.w3.org/2000/xmlns/";
  // Read through the prototypes' getters: `<form><input name=attributes>`
  // clobbers `form.attributes`, and the walk must not be fooled.
  const getter = (proto, name) => Object.getOwnPropertyDescriptor(proto, name).get;
  const nodeType = getter(Node.prototype, "nodeType");
  const childNodes = getter(Node.prototype, "childNodes");
  const namespaceURI = getter(Element.prototype, "namespaceURI");
  const localName = getter(Element.prototype, "localName");
  const attributes = getter(Element.prototype, "attributes");
  const data = getter(CharacterData.prototype, "data");
  const parser = new DOMParser();
  return cases.map(({ profile, output }) => {
    try {
      const lines = [];
      const xml = profile === "svg";
      const walk = (node, depth) => {
        const type = nodeType.call(node);
        if (type === Node.ELEMENT_NODE) {
          const uri = namespaceURI.call(node);
          lines.push(`${depth} element ${NS[uri] ?? String(uri)} ${localName.call(node)}`);
          for (const a of attributes.call(node)) {
            if (xml && a.namespaceURI === XMLNS) continue;
            lines.push(`${depth} attr ${a.name} ${JSON.stringify(a.value)}`);
          }
          for (const c of childNodes.call(node)) walk(c, depth + 1);
        } else if (type === Node.TEXT_NODE || type === Node.CDATA_SECTION_NODE) {
          lines.push(`${depth} text ${JSON.stringify(data.call(node))}`);
        }
        // Comments, processing instructions and doctypes: not in the
        // outline (the sanitizer never writes them).
      };
      if (xml) {
        const doc = parser.parseFromString(output, "image/svg+xml");
        const errors = doc.getElementsByTagNameNS("*", "parsererror");
        if (errors.length > 0) {
          return { error: `parsererror: ${errors[0].textContent.slice(0, 300)}` };
        }
        walk(doc.documentElement, 0);
      } else {
        // No-quirks, as published pages are and as html5ever parses the
        // fragment.
        const doc = parser.parseFromString(`<!DOCTYPE html><body>${output}`, "text/html");
        if (doc.compatMode !== "CSS1Compat") return { error: `compatMode ${doc.compatMode}` };
        for (const c of childNodes.call(doc.body)) walk(c, 0);
      }
      return { lines };
    } catch (e) {
      return { error: String(e) };
    }
  });
}

/**
 * Merges adjacent text lines at the same depth (adjacent text siblings),
 * as Node.normalize() would. XML parsers may split text at character
 * references and Blink and WebKit split text longer than 65,536
 * characters; neither changes the tree a reader sees. Applied to both
 * sides.
 */
function normalize(lines) {
  const out = [];
  let prev = null; // { depth, text } of the last line, if it was text
  for (const line of lines) {
    const m = /^(\d+) text (.*)$/s.exec(line);
    if (m && prev && prev.depth === m[1]) {
      prev.text += JSON.parse(m[2]);
      out[out.length - 1] = `${prev.depth} text ${JSON.stringify(prev.text)}`;
    } else {
      out.push(line);
      prev = m ? { depth: m[1], text: JSON.parse(m[2]) } : null;
    }
  }
  return out;
}

function firstDifference(want, got) {
  const n = Math.max(want.length, got.length);
  for (let i = 0; i < n; i++) {
    if (want[i] !== got[i]) return i;
  }
  return -1;
}

function clip(s, n = 400) {
  return s.length > n ? `${s.slice(0, n)}… (${s.length} chars)` : s;
}

function describe(c, want, got, i) {
  const from = Math.max(0, i - 2);
  const lines = [
    `  ${c.name} [${c.profile}]`,
    `    output:   ${clip(JSON.stringify(c.output))}`,
    `    at line ${i}:`,
  ];
  for (let j = from; j <= i + 2 && j < Math.max(want.length, got.length); j++) {
    const mark = j === i ? ">" : " ";
    lines.push(`    ${mark} render-core: ${want[j] ?? "(none)"}`);
    lines.push(`    ${mark} browser:     ${got[j] ?? "(none)"}`);
  }
  return lines.join("\n");
}

async function runEngine(name, cases) {
  let browser;
  try {
    browser = await ENGINES[name].launch({ headless: true });
  } catch (e) {
    return { name, launchError: String(e).split("\n")[0] };
  }
  const version = browser.version();
  const mismatches = [];
  try {
    const page = await browser.newPage();
    await page.goto("about:blank");
    for (let start = 0; start < cases.length; start += BATCH) {
      const batch = cases.slice(start, start + BATCH);
      const results = await page.evaluate(
        browserOutlines,
        batch.map(({ profile, output }) => ({ profile, output })),
      );
      results.forEach((r, k) => {
        const c = batch[k];
        if (r.error) {
          mismatches.push({ c, text: `  ${c.name} [${c.profile}]\n    output: ${clip(JSON.stringify(c.output))}\n    ${r.error}` });
          return;
        }
        const want = normalize(c.outline);
        const got = normalize(r.lines);
        const i = firstDifference(want, got);
        if (i >= 0) mismatches.push({ c, text: describe(c, want, got, i) });
      });
    }
  } finally {
    await browser.close();
  }
  return { name, version, mismatches };
}

async function main() {
  if (!existsSync(CASES)) {
    console.error(`${CASES} is missing. Write it first with:`);
    console.error("  cargo test -p render-core --test sanitizer --locked -- differential::");
    process.exit(2);
  }
  const cases = JSON.parse(readFileSync(CASES, "utf8"));
  const byProfile = {};
  for (const c of cases) byProfile[c.profile] = (byProfile[c.profile] ?? 0) + 1;
  console.log(
    `${cases.length} cases (${Object.entries(byProfile)
      .map(([p, n]) => `${p} ${n}`)
      .join(", ")}) from ${CASES}`,
  );

  const engines = ONLY ? [ONLY] : Object.keys(ENGINES);
  let failed = false;
  for (const name of engines) {
    if (!ENGINES[name]) {
      console.error(`unknown engine ${name}`);
      process.exit(1);
    }
    const r = await runEngine(name, cases);
    if (r.launchError) {
      failed = true;
      console.log(`${name}: did not launch: ${r.launchError}`);
      continue;
    }
    const pass = cases.length - r.mismatches.length;
    console.log(`${name} ${r.version}: ${pass}/${cases.length} cases agree, ${r.mismatches.length} differ`);
    if (r.mismatches.length > 0) {
      failed = true;
      for (const m of r.mismatches.slice(0, SHOW)) console.log(m.text);
      if (r.mismatches.length > SHOW) {
        console.log(`  … and ${r.mismatches.length - SHOW} more (--show=N to see them)`);
      }
    }
  }
  process.exit(failed ? 1 : 0);
}

await main();

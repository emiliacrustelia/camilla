// browser_check.mjs: OPTIONAL check of reader behaviour in headless Chromium: focus
// (AN10-AN12, AN18), narrow screens (AN19), the no-JavaScript treatment (AN20) and the
// citation pop-ups (B5, B6) of draft 3.
// It is not part of the stdlib-only Python checker; it needs Playwright and a Chromium
// build. It renders a whole page with `annref.py page` (head metadata, noscript treatment,
// ann-focus.js inlined) and checks it against the segment model from `annref.py check`.
// The small style rules injected below are test scaffolding that simulate a layout with
// and without a side margin; they are not visual design.
// Usage: node browser_check.mjs [ENTRY.md]
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const { chromium } = require("playwright");
const entry = process.argv[2] || join(here, "examples", "ex1-on-margins.md");
const py = (cmd) => execFileSync("python3", ["-I", join(here, "annref.py"), cmd, entry], { encoding: "utf8" });
const model = JSON.parse(py("check"));
const file = join(mkdtempSync(join(tmpdir(), "annref-")), "entry.html");
writeFileSync(file, py("page"));
const url = pathToFileURL(file).href;
const segs = Object.values(model.segments).flat();            // title, subtitle, body order
const expectLit = (id) => segs.flatMap((s, i) => (s[2].includes(id) ? [i] : []));

let passed = 0, failed = 0;
const check = (name, ok, detail = "") => {
  if (ok) passed++; else failed++;
  console.log(`${ok ? "pass" : "FAIL"} ${name}${ok ? "" : "  " + detail}`);
};
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const state = (page) => page.evaluate(() => {
  const root = document.querySelector("[data-ann-entry]");
  const all = [...root.querySelectorAll(".ann-seg")];
  return {
    focus: root.getAttribute("data-ann-focus"),
    lit: all.flatMap((el, i) => (el.hasAttribute("data-ann-lit") ? [i] : [])),
    nseg: all.length,
    refs: [...root.querySelectorAll(".ann-ref[data-ann-lit]")].map((e) => e.dataset.annRef),
    active: [...root.querySelectorAll(".ann-note[data-ann-active]")].map((e) => e.dataset.annNote),
    notesLit: root.querySelectorAll(".ann-notes [data-ann-lit], .ann-notes[data-ann-lit]").length,
    pressed: [...root.querySelectorAll('.ann-note-toggle[aria-pressed="true"]')]
      .map((b) => b.closest(".ann-note").dataset.annNote),
    kbd: document.activeElement?.closest(".ann-note")?.dataset.annNote
      ?? document.activeElement?.dataset?.annRef ?? null,
    anyLit: root.querySelectorAll("[data-ann-lit], [data-ann-active]").length,
  };
});
const inView = (page, sel) => page.$eval(sel, (el) => {
  const r = el.getBoundingClientRect();
  return r.top >= 0 && r.bottom <= innerHeight;
});

const browser = await chromium.launch();
const page = await browser.newPage();
await page.goto(url);
await page.evaluate(() => {                                   // something outside the entry
  const p = document.createElement("p");
  p.id = "outside";
  p.textContent = "Outside the entry";
  document.body.append(p);
});
const ids = Object.keys(model.numbers);
check("segment count matches the checker", (await state(page)).nseg === segs.length);

for (const id of ids) {                                       // AN11, AN12, AN18
  await page.click(`.ann-ref[data-ann-ref="${id}"]`);
  const s = await state(page);
  check(`number ${id}: exactly its segments lit, title and subtitle included in the dimming`,
    same(s.lit, expectLit(id)), JSON.stringify(s.lit));
  check(`number ${id}: own number lit, note active and pressed, keyboard focus on the note`,
    s.focus === id && same(s.refs, [id]) && same(s.active, [id]) && same(s.pressed, [id]) && s.kbd === id,
    JSON.stringify(s));
  check(`number ${id}: notes list carries no dim/lit state (AN18)`, s.notesLit === 0);
  await page.click(`.ann-ref[data-ann-ref="${id}"]`);
  const off = await state(page);
  check(`number ${id}: second click clears`, off.focus === null && off.anyLit === 0 && off.pressed.length === 0);
}
for (const id of ids) {                                       // AN10, AN12
  await page.click(`#ann-note-${id} .ann-note-body`);
  const s = await state(page);
  check(`note ${id}: exactly its segments lit`, same(s.lit, expectLit(id)) && s.focus === id, JSON.stringify(s.lit));
  await page.keyboard.press("Escape");
  check(`note ${id}: Escape clears (AN18)`, (await state(page)).anyLit === 0);
}
await page.click('.ann-ref[data-ann-ref="k3"]');
await page.click("#ann-note-q9 .ann-note-body");
check("switch k3 -> q9 leaves no k3-only segment lit", same((await state(page)).lit, expectLit("q9")));
await page.click("h1 .ann-seg");
check("click on entry content clears (AN18)", (await state(page)).focus === null);
await page.click('.ann-ref[data-ann-ref="k3"]');
await page.click("#outside");
check("click outside the entry clears (AN18)", (await state(page)).focus === null);
await page.click('.ann-ref[data-ann-ref="k3"]');
await page.evaluate(() => {                                   // a drag that ends a text selection
  const p = document.querySelector(".entry-body p");
  getSelection().selectAllChildren(p);
  p.click();
});
check("a click that ends a text selection keeps the focus", (await state(page)).focus === "k3");
await page.evaluate(() => getSelection().removeAllRanges());
await page.keyboard.press("Escape");
await page.focus('.ann-ref[data-ann-ref="n5"]');
await page.keyboard.press("Enter");
let s = await state(page);
check("keyboard: Enter on a number focuses it and moves focus to the note", s.focus === "n5" && s.kbd === "n5");
await page.keyboard.press("Space");
check("keyboard: Space on the toggle clears", (await state(page)).focus === null);
await page.evaluate(() => {                                   // KaTeX replaces .math children
  for (const el of document.querySelectorAll(".math")) {
    el.textContent = "";
    const k = document.createElement("span");
    k.className = "katex";
    k.textContent = "rendered";
    el.appendChild(k);
  }
});
await page.click('.ann-ref[data-ann-ref="q9"]');
check("after a KaTeX-style render, focus still lights the formula", same((await state(page)).lit, expectLit("q9")));
const deep = await browser.newPage();
await deep.goto(url + "#ann-note-p4");
check("hash #ann-note-p4 focuses p4 on load", same((await state(deep)).lit, expectLit("p4")));

// AN19: no side margin (the notes list follows the body) -> tapping a number scrolls to the note.
const narrow = await browser.newPage({ viewport: { width: 360, height: 640 }, hasTouch: true });
await narrow.emulateMedia({ reducedMotion: "reduce" });
await narrow.goto(url);
await narrow.addStyleTag({ content: ".entry-body { padding-bottom: 3000px }" });
check("narrow: note 1 starts out of view", !(await inView(narrow, "#ann-note-t7")));
await narrow.tap('.ann-ref[data-ann-ref="t7"]');
check("narrow: tapping number 1 scrolls to its note (AN19)",
  (await inView(narrow, "#ann-note-t7")) && (await state(narrow)).focus === "t7");
await narrow.tap("#ann-note-t7 .ann-backref");
s = await state(narrow);
check("narrow: back-link returns to the number and keeps the focus",
  (await inView(narrow, "#ann-ref-t7")) && s.focus === "t7" && s.kbd === "t7");
// With a side margin the note is already visible: tapping a number must not move the page.
const wide = await browser.newPage({ viewport: { width: 1280, height: 800 } });
await wide.emulateMedia({ reducedMotion: "reduce" });
await wide.goto(url);
await wide.addStyleTag({ content:
  ".entry-body { padding-bottom: 3000px } .ann-notes { position: fixed; top: 0; right: 0; width: 280px }" });
await wide.click('.ann-ref[data-ann-ref="k3"]');
check("wide: with notes beside the text, a number does not scroll the page",
  (await wide.evaluate(() => scrollY)) === 0 && (await inView(wide, "#ann-note-k3")));

// AN20: notice and hidden article only when scripts are off; content always in the HTML.
const nojs = await (await browser.newContext({ javaScriptEnabled: false })).newPage();
await nojs.goto(url);
check("JS off: the notice is visible", await nojs.isVisible(".requires-js-notice"));
check("JS off: the article is hidden", !(await nojs.isVisible("article")) && !(await nojs.isVisible("h1")));
check("JS off: the entry's content is still in the HTML",
  (await nojs.locator("article .entry-body").count()) === 1 && (await nojs.locator(".ann-note").count()) === ids.length);
const js = await browser.newPage();
await js.goto(url);
check("JS on: no notice element exists", (await js.locator(".requires-js-notice").count()) === 0);
check("JS on: the article is visible", await js.isVisible("article h1"));
const og = await nojs.$eval('meta[property="og:title"]', (m) => m.content);
const desc = await nojs.$eval('meta[name="description"]', (m) => m.content);
check("head metadata matches the checker (og:title, description)",
  og === model.meta.title && desc === model.meta.description);

// B5, B6: citation pop-ups on worked example 3, in both site styles.
const ex3 = join(here, "examples", "ex3-margins-and-sources.md");
for (const style of ["chicago", "apa"]) {
  const f = join(dirname(file), `ex3-${style}.html`);
  writeFileSync(f, execFileSync("python3", ["-I", join(here, "annref.py"), "page", ex3, "--style", style],
    { encoding: "utf8" }));
  for (const touchMode of [false, true]) {
    const pg = await browser.newPage({ viewport: { width: 900, height: 500 }, hasTouch: touchMode });
    await pg.goto(pathToFileURL(f).href);
    await pg.addStyleTag({ content: ".entry-body { padding-bottom: 2000px }" });  // a jump would scroll
    const pop = () => pg.evaluate(() => {
      const p = document.querySelector(".cite-pop");
      return { shown: !p.hidden, text: p.textContent, y: scrollY, hash: location.hash };
    });
    const textFor = (i) => pg.evaluate((n) => {
      const a = document.querySelectorAll(".entry-body a.cite")[n];
      return document.getElementById(a.getAttribute("aria-describedby")).textContent;
    }, i);
    const cite = (i) => pg.locator(".entry-body a.cite").nth(i);
    const tag = `${style}${touchMode ? " touch" : ""}`;
    if (!touchMode) {
      await cite(0).hover();
      let st = await pop();
      check(`${tag}: hover opens the pop-up with the citation, page does not scroll`,
        st.shown && st.text === (await textFor(0)) && st.y === 0, JSON.stringify(st));
      await pg.hover("h1");
      check(`${tag}: moving away closes it`, !(await pop()).shown);
      await cite(1).click();
      st = await pop();
      check(`${tag}: click opens it without jumping to the list`, st.shown && st.hash === "" && st.y === 0, JSON.stringify(st));
      await pg.mouse.click(5, 5);
      check(`${tag}: click elsewhere closes it`, !(await pop()).shown);
      await cite(1).focus();
      st = await pop();
      check(`${tag}: keyboard focus opens it`, st.shown && st.text === (await textFor(1)));
      await pg.keyboard.press("Escape");
      check(`${tag}: Escape closes it`, !(await pop()).shown);
    } else {
      await cite(0).tap();
      let st = await pop();
      check(`${tag}: tap opens the pop-up, page does not scroll`,
        st.shown && st.text === (await textFor(0)) && st.y === 0 && st.hash === "", JSON.stringify(st));
      await pg.tap("h1");
      check(`${tag}: tap elsewhere closes it`, !(await pop()).shown);
    }
    await pg.close();
  }
}

// DEC-15: a merged APA group keeps one link per source; each opens its own pop-up.
{
  const src = readFileSync(join(here, "cases", "v40_apa_adjacent_merge.case"), "utf8")
    .split("----- source\n")[1].split("----- expect")[0];
  const entryFile = join(dirname(file), "v40.md"), pageFile = join(dirname(file), "v40-apa.html");
  writeFileSync(entryFile, src);
  writeFileSync(pageFile, execFileSync("python3", ["-I", join(here, "annref.py"), "page", entryFile, "--style", "apa"],
    { encoding: "utf8" }));
  const pg = await browser.newPage();
  await pg.goto(pathToFileURL(pageFile).href);
  for (const key of ["doe2021", "smith2020"]) {
    await pg.hover(`.cite-group a[data-cite-ref="${key}"]`);
    const st = await pg.evaluate((k) => ({
      shown: !document.querySelector(".cite-pop").hidden,
      text: document.querySelector(".cite-pop").textContent,
      want: document.getElementById(`ref-${k}-text`).textContent }), key);
    check(`APA group: hovering ${key} shows its own reference`, st.shown && st.text === st.want, JSON.stringify(st));
  }
  await pg.focus('.cite-group a[data-cite-ref="smith2020"]');
  check("APA group: keyboard reaches each member link", await pg.evaluate(() =>
    document.activeElement.dataset.citeRef === "smith2020" && !document.querySelector(".cite-pop").hidden));
  await pg.close();
}

await browser.close();
console.log(`\n${passed}/${passed + failed} browser checks pass`);
process.exit(failed ? 1 : 0);

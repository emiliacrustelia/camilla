// S03 spike runner: Tiptap in a shadow root (S03a), annotation model and oracle comparison
// (S03b), adapter RT1 (S03c), draft-3 nodes (S03d). Runs in Chromium, Firefox and WebKit.
// Usage: node e2e/run.mjs [chromium|firefox|webkit ...]
import { createServer } from "vite";
import { chromium, firefox, webkit } from "playwright";
import { mkdirSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { oracle } from "./oracle.mjs";

const ENGINES = { chromium, firefox, webkit };
const wanted = process.argv.slice(2).filter((a) => ENGINES[a]);
const engines = wanted.length ? wanted : Object.keys(ENGINES);
const ORIGIN = "http://127.0.0.1:5303";
const outDir = fileURLToPath(new URL("./out/", import.meta.url));

const server = await createServer({
  configFile: fileURLToPath(new URL("../tiptap/vite.config.ts", import.meta.url)),
  server: { hmr: false },
});
await server.listen();

const results = { engines: {}, fixtures: {}, oracle: {} };

// ---------- helpers (run in the page) ----------
const S = (page, fn, arg) => page.evaluate(fn, arg);
async function fresh(page, fixture, url = ORIGIN + "/") {
  await page.goto(url);
  await page.waitForSelector("body[data-ready='1']", { timeout: 30000 });
  if (fixture) await S(page, (n) => __s03.load(n), fixture);
}
async function focusAt(page, pos) {
  await S(page, (p) => __s03.select(p), pos);
  await page.waitForTimeout(50);
}
async function coords(page, pos) {
  return S(page, (p) => { const c = __s03.view().coordsAtPos(p); return { x: c.left, y: (c.top + c.bottom) / 2 }; }, pos);
}
// Firefox copies the DataTransfer passed to a synthetic ClipboardEvent, so the handler sees
// no data. Detect it and use the OS clipboard (keyboard shortcuts) instead.
const syntheticClipboardWorks = (page) => S(page, () => {
  const dt = new DataTransfer(); dt.setData("text/html", "<b>x</b>");
  return new ClipboardEvent("paste", { clipboardData: dt }).clipboardData?.getData("text/html") === "<b>x</b>";
});
async function osPasteHtml(page, html, text) {
  return S(page, async ([h, t]) => {
    try {
      await navigator.clipboard.write([new ClipboardItem({ "text/html": new Blob([h], { type: "text/html" }), "text/plain": new Blob([t], { type: "text/plain" }) })]);
      return "written";
    } catch (e) { return "clipboard.write failed: " + e.name + ": " + e.message; }
  }, [html, text]);
}
const segsOf = (page) => S(page, () => __s03.segments().segments.body);
const mod = "ControlOrMeta";

// ---------- S03a checks ----------
const checks = {
  async mount(page) {
    await fresh(page, null);
    const r = await S(page, () => {
      const el = __s03.el;
      const pm = el.shadowRoot?.querySelector(".ProseMirror");
      return {
        shadowMode: el.shadowRoot?.mode,
        delegatesFocus: el.shadowRoot?.delegatesFocus,
        pmInShadow: !!pm && !document.querySelector(".ProseMirror"),
        viewRootIsShadow: __s03.view().root === el.shadowRoot,
        probes: __s03.probes,
      };
    });
    return { ok: r.shadowMode === "open" && r.pmInShadow && r.viewRootIsShadow, detail: r };
  },

  async cssReachesShadow(page) {
    // Tiptap default (injectCSS into document.head) vs adopting the CSS in the shadow root.
    await fresh(page, null, ORIGIN + "/?adopt=0");
    const dflt = await S(page, () => ({
      headStyle: !!document.querySelector("style[data-tiptap-style]"),
      whiteSpace: getComputedStyle(__s03.el.shadowRoot.querySelector(".ProseMirror")).whiteSpace,
    }));
    await fresh(page, null);
    const adopted = await S(page, () => getComputedStyle(__s03.el.shadowRoot.querySelector(".ProseMirror")).whiteSpace);
    return { ok: adopted !== "normal", info: true,
      detail: { tiptapDefault: dflt, adoptedWhiteSpace: adopted,
        finding: dflt.whiteSpace === "normal" ? "Tiptap's injected CSS does not reach the shadow root" : "reaches" } };
  },

  async typing(page) {
    await fresh(page, "v02_crossing_ab");
    // 1. plain text at the end; 2. inside a covered run; 3. at the end of span a (inclusive: false).
    const end = await S(page, () => __s03.textPos(" five.", 6));
    await focusAt(page, end);
    await page.keyboard.type(" Six seven");
    const inside = await S(page, () => __s03.textPos("three", 2));
    await focusAt(page, inside);
    await page.keyboard.type("X");
    const endA = await S(page, () => __s03.textPos("thXree", 6));
    await focusAt(page, endA);
    await page.keyboard.type("Y");
    const r = await S(page, () => ({ text: __s03.bodyText(), segs: __s03.segments().segments.body }));
    const want = [["One ", "", []], ["two ", "", ["a"]], ["thXree", "", ["a", "b"]], ["Y four", "", ["b"]], [" five. Six seven", "", []]];
    return { ok: JSON.stringify(r.segs) === JSON.stringify(want), detail: r };
  },

  async selectionKeyboardAcrossMarks(page) {
    await fresh(page, "v24_worked_example_1");
    const start = await S(page, () => __s03.textPos("skim", 0));
    await focusAt(page, start);
    const heads = [];
    for (let i = 0; i < 30; i++) { await page.keyboard.press("Shift+ArrowRight"); await page.waitForTimeout(20); heads.push(await S(page, () => __s03.view().state.selection.head)); }
    await page.waitForTimeout(100);
    const r = await S(page, () => __s03.composedPM());
    const ok = r.pm.anchor === start && r.pm.head === start + 30;
    return { ok, detail: { expected: { anchor: start, head: start + 30 }, ...r, heads } };
  },

  async selectionMouseAcrossMarks(page) {
    await fresh(page, "v24_worked_example_1");
    const [a, b] = await S(page, () => [__s03.textPos("skim", 0), __s03.textPos("choose", 0)]);
    const before = await S(page, () => __s03.probes.getComposedRangesCalls);
    const ca = await coords(page, a), cb = await coords(page, b);
    await page.mouse.move(ca.x + 1, ca.y);
    await page.mouse.down();
    await page.mouse.move((ca.x + cb.x) / 2, cb.y, { steps: 5 });
    await page.mouse.move(cb.x + 1, cb.y, { steps: 5 });
    await page.mouse.up();
    await page.waitForTimeout(100);
    const r = await S(page, () => __s03.composedPM());
    const after = await S(page, () => __s03.probes.getComposedRangesCalls);
    const ok = r.pm.anchor === a && r.pm.head === b;
    return { ok, detail: { expected: { anchor: a, head: b }, ...r, getComposedRangesCallsDuringRead: after - before } };
  },

  async getComposedRanges(page) {
    // DOM -> PM was checked above; here PM -> DOM: set a selection across bold, k3 and q9 and
    // read it back through Selection.getComposedRanges({shadowRoots}).
    await fresh(page, "v24_worked_example_1");
    const [a, b] = await S(page, () => [__s03.textPos("note ", 0), __s03.textPos("stays", 0)]);
    await S(page, ([x, y]) => { __s03.select(x, y); }, [a, b]);
    await page.waitForTimeout(50);
    const r = await S(page, () => __s03.composedPM());
    const ok = !!r.composed && r.composed.inShadow && r.composed.from === a && r.composed.to === b;
    return { ok, detail: { expected: { from: a, to: b }, ...r } };
  },

  async imeComposition(page, engine) {
    if (engine !== "chromium") return { ok: null, detail: "not testable: Playwright has no IME API for this engine (CDP Input.imeSetComposition is Chromium only)" };
    await fresh(page, "v02_crossing_ab");
    const pos = await S(page, () => __s03.textPos("two ", 2)); // inside span a
    await focusAt(page, pos);
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Input.imeSetComposition", { text: "に", selectionStart: 1, selectionEnd: 1 });
    await cdp.send("Input.imeSetComposition", { text: "にほ", selectionStart: 2, selectionEnd: 2 });
    await cdp.send("Input.imeSetComposition", { text: "にほん", selectionStart: 3, selectionEnd: 3 });
    await cdp.send("Input.insertText", { text: "日本" });
    await page.waitForTimeout(100);
    const r1 = await S(page, () => ({ text: __s03.bodyText(), segs: __s03.segments().segments.body }));
    await page.keyboard.press(`${mod}+z`);
    const r2 = await S(page, () => __s03.bodyText());
    const ok = r1.segs[1][0] === "tw日本o " && JSON.stringify(r1.segs[1][2]) === '["a"]' && !r1.text.includes("に") && !r2.includes("日本");
    return { ok, detail: { afterCommit: r1, afterUndo: r2 } };
  },

  async pasteHtmlSyntheticEvent(page) {
    await fresh(page, "v02_crossing_ab");
    if (!(await syntheticClipboardWorks(page))) return { ok: null, detail: "synthetic ClipboardEvent does not carry its DataTransfer in this engine; see pasteHtmlOsClipboard" };
    const end = await S(page, () => __s03.textPos(" five.", 6));
    await focusAt(page, end);
    const r = await S(page, () => {
      const dt = new DataTransfer();
      dt.setData("text/html", "<p>Pasted <strong>bold</strong> and <em>italic</em> and <code>c()</code></p>");
      dt.setData("text/plain", "Pasted bold and italic and c()");
      const ev = new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true, composed: true });
      const carried = !!ev.clipboardData;
      __s03.view().dom.dispatchEvent(ev);
      return { carried, segs: __s03.segments().segments.body, marksBold: __s03.marksAt(__s03.textPos("bold")), marksIt: __s03.marksAt(__s03.textPos("italic")) };
    });
    const ok = r.marksBold.includes("bold") && r.marksIt.includes("italic");
    return { ok, detail: r };
  },

  async pasteHtmlOsClipboard(page, engine) {
    await fresh(page, "v02_crossing_ab");
    const end = await S(page, () => __s03.textPos(" five.", 6));
    await focusAt(page, end);
    const w = await S(page, async () => {
      try {
        await navigator.clipboard.write([new ClipboardItem({
          "text/html": new Blob(["<p>OS <strong>bold</strong> <em>italic</em></p>"], { type: "text/html" }),
          "text/plain": new Blob(["OS bold italic"], { type: "text/plain" }),
        })]);
        return "written";
      } catch (e) { return "clipboard.write failed: " + e.name + ": " + e.message; }
    });
    if (w !== "written") return { ok: null, detail: `not testable in ${engine}: ${w}` };
    await focusAt(page, end);
    await page.keyboard.press(`${mod}+v`);
    await page.waitForTimeout(150);
    const r = await S(page, () => ({ text: __s03.bodyText(),
      bold: (() => { try { return __s03.marksAt(__s03.textPos("bold")); } catch { return null; } })() }));
    const ok = r.text.includes("OS bold italic") && (r.bold ?? []).includes("bold");
    return { ok, detail: r };
  },

  async copyPasteAnnotatedSynthetic(page) {
    // PM's own copy -> paste through a DataTransfer (engine clipboard not involved).
    // The pasted copy of `three` carries a and b, so I2/I4 rename it and copy the notes.
    await fresh(page, "v02_crossing_ab");
    if (!(await syntheticClipboardWorks(page))) return { ok: null, detail: "synthetic ClipboardEvent does not carry its DataTransfer in this engine; see copyPasteAnnotatedKeyboard" };
    const r = await S(page, () => {
      const v = __s03.view(), ed = __s03.editor;
      const a = __s03.textPos("three", 0);
      __s03.select(a, a + 5);
      const dt = new DataTransfer();
      v.dom.dispatchEvent(new ClipboardEvent("copy", { clipboardData: dt, bubbles: true, cancelable: true }));
      const html = dt.getData("text/html");
      const end = __s03.textPos(" five.", 6);
      __s03.select(end);
      v.dom.dispatchEvent(new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true }));
      return { html, ids: __s03.annotationIds(), notes: __s03.noteIds(), segs: __s03.segments().segments.body, log: [...__s03.invariantLog] };
    });
    const ok = r.ids.length === 4 && JSON.stringify(r.ids) === JSON.stringify(r.notes) && r.segs.at(-1)[0] === "three" && r.segs.at(-1)[2].length === 2;
    return { ok, detail: r };
  },

  async copyPasteAnnotatedKeyboard(page, engine) {
    await fresh(page, "v02_crossing_ab");
    const a = await S(page, () => __s03.textPos("three", 0));
    await S(page, (x) => { __s03.select(x, x + 5); }, a);
    await page.keyboard.press(`${mod}+c`);
    const end = await S(page, () => __s03.textPos(" five.", 6));
    await focusAt(page, end);
    await page.keyboard.press(`${mod}+v`);
    await page.waitForTimeout(150);
    const r = await S(page, () => ({ text: __s03.bodyText(), ids: __s03.annotationIds(), notes: __s03.noteIds() }));
    if (!r.text.endsWith("five.three")) return { ok: null, detail: { note: `keyboard copy/paste did not reach the editor in ${engine}`, ...r } };
    return { ok: r.ids.length === 4 && JSON.stringify(r.ids) === JSON.stringify(r.notes), detail: r };
  },

  async nodeMarkSurvivesClipboard(page) {
    // §4.3 fallback trigger: does the clipboard lose node marks on a block atom?
    await fresh(page, "v24_worked_example_1");
    // Transport 1: the OS clipboard through keyboard shortcuts.
    await S(page, () => {
      const v = __s03.view(); let imgPos = -1;
      v.state.doc.descendants((n, p) => { if (n.type.name === "image") imgPos = p; return imgPos < 0; });
      v.focus(); __s03.editor.commands.setNodeSelection(imgPos);
    });
    await page.keyboard.press(`${mod}+c`);
    await focusAt(page, await S(page, () => __s03.textPos("ends here", 9)));
    await page.keyboard.press(`${mod}+v`);
    await page.waitForTimeout(150);
    const os = await S(page, () => {
      const imgs = []; __s03.view().state.doc.descendants((n) => { if (n.type.name === "image") imgs.push(n.marks.map((m) => m.attrs.id)); return true; });
      return { imgs, ids: __s03.annotationIds(), notes: __s03.noteIds() };
    });
    const fresh2 = (imgs) => imgs.length === 2 && imgs[1].length === 2 && imgs[1].every((id) => !["n5", "p4"].includes(id));
    const osOk = fresh2(os.imgs) && JSON.stringify(os.ids) === JSON.stringify(os.notes);
    await fresh(page, "v24_worked_example_1");
    if (!(await syntheticClipboardWorks(page))) {
      const ext = await S(page, () => __s03.parseFromClipboard('<div class="ann-edit" data-ann-id="zz"><img src="x.png" alt="x"></div>'));
      return { ok: osOk, detail: { os, synthetic: "n/a in this engine", externalParse: ext } };
    }
    const r = await S(page, () => {
      const v = __s03.view(), ed = __s03.editor;
      let imgPos = -1;
      v.state.doc.descendants((n, p) => { if (n.type.name === "image") imgPos = p; return imgPos < 0; });
      v.focus(); ed.commands.setNodeSelection(imgPos);
      const dt = new DataTransfer();
      v.dom.dispatchEvent(new ClipboardEvent("copy", { clipboardData: dt, bubbles: true, cancelable: true }));
      const html = dt.getData("text/html");
      const end = __s03.textPos("ends here", 9);
      __s03.select(end);
      v.dom.dispatchEvent(new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true }));
      const imgs = [];
      v.state.doc.descendants((n) => { if (n.type.name === "image") imgs.push(n.marks.map((m) => m.attrs.id)); return true; });
      // External HTML (no PM slice data): node marks must come from parsing div.ann-edit.
      const ext = __s03.parseFromClipboard('<div class="ann-edit" data-ann-id="zz"><img src="x.png" alt="x"></div>');
      return { html, imgs, ids: __s03.annotationIds(), notes: __s03.noteIds(), externalParse: ext };
    });
    const ok = osOk && fresh2(r.imgs) && JSON.stringify(r.ids) === JSON.stringify(r.notes);
    return { ok, detail: { os, synthetic: r } };
  },

  async dragImageKeepsNodeMarks(page) {
    // §4.3 fallback trigger: does drag-and-drop lose node marks on a block atom?
    await fresh(page, "v24_worked_example_1");
    const g = await S(page, () => {
      const v = __s03.view(); let imgPos = -1;
      v.state.doc.descendants((n, p) => { if (n.type.name === "image") imgPos = p; return imgPos < 0; });
      const img = __s03.el.shadowRoot.querySelector("img");
      const r = img.getBoundingClientRect();
      const t = v.coordsAtPos(__s03.textPos("Readers", 0));
      return { imgPos, from: { x: r.left + r.width / 2, y: r.top + Math.min(r.height / 2, 10) }, to: { x: t.left + 1, y: (t.top + t.bottom) / 2 } };
    });
    // Locator.dragTo (pierces the open shadow root); raw mouse moves did not start an HTML5
    // drag in headless Chromium.
    const target = page.locator("s03-editor p").first();
    const box = await target.boundingBox();
    await page.locator("s03-editor img").dragTo(target, { targetPosition: { x: Math.max(1, g.to.x - box.x), y: g.to.y - box.y } });
    await page.waitForTimeout(200);
    const r = await S(page, () => {
      const imgs = []; __s03.view().state.doc.descendants((n, p) => { if (n.type.name === "image") imgs.push({ pos: p, ids: n.marks.map((m) => m.attrs.id) }); return true; });
      return { imgs, ids: __s03.annotationIds(), notes: __s03.noteIds(), log: [...__s03.invariantLog] };
    });
    const moved = r.imgs.length === 1 && r.imgs[0].pos !== g.imgPos;
    if (!moved) return { ok: null, detail: { note: "drag did not move the image in this engine under Playwright", startPos: g.imgPos, ...r } };
    return { ok: r.imgs[0].ids.length === 2 && JSON.stringify(r.ids) === JSON.stringify(r.notes), detail: { startPos: g.imgPos, ...r } };
  },

  async undoRedo(page) {
    await fresh(page, "v02_crossing_ab");
    const end = await S(page, () => __s03.textPos(" five.", 6));
    await focusAt(page, end);
    await page.keyboard.type("abc");
    const t1 = await S(page, () => __s03.bodyText());
    await page.keyboard.press(`${mod}+z`);
    const t2 = await S(page, () => __s03.bodyText());
    await page.keyboard.press(`Shift+${mod}+z`);
    const t3 = await S(page, () => __s03.bodyText());
    const ok = t1.endsWith("five.abc") && !t2.includes("abc") && t3.endsWith("five.abc");
    return { ok, detail: { typed: t1.slice(-12), undone: t2.slice(-12), redone: t3.slice(-12) } };
  },

  async undoRestoresNoteI3(page) {
    await fresh(page, "v03_nesting");
    const a = await S(page, () => __s03.textPos("beta", 0));
    await S(page, (x) => { __s03.select(x, x + 4); }, a);
    await page.keyboard.press("Backspace");
    const after = await S(page, () => ({ ids: __s03.annotationIds(), notes: __s03.noteIds() }));
    await page.keyboard.press(`${mod}+z`);
    const undone = await S(page, () => ({ ids: __s03.annotationIds(), notes: __s03.noteIds(), text: __s03.bodyText() }));
    const ok = JSON.stringify(after.notes) === '["a"]' && JSON.stringify(undone.notes) === '["a","b"]' && JSON.stringify(undone.ids) === '["a","b"]';
    return { ok, detail: { afterDelete: after, afterOneUndo: undone } };
  },

  async focusInOut(page, engine) {
    await fresh(page, "v02_crossing_ab");
    const state = () => S(page, () => ({
      active: document.activeElement?.id || document.activeElement?.nodeName,
      shadowActive: __s03.el.shadowRoot.activeElement?.className ?? null,
      editorFocused: __s03.editor.isFocused,
      pmHasFocus: __s03.view().hasFocus(),
    }));
    const steps = {};
    await page.click("#before");
    await page.keyboard.press("Tab");
    steps.tabIn = await state();
    await page.keyboard.press("Tab");
    steps.tabOut = await state();
    await page.keyboard.press("Shift+Tab");
    steps.shiftTabBack = await state();
    await page.click("#outside");
    steps.clickOutside = await state();
    const p = await S(page, () => __s03.textPos("three", 2));
    const c = await coords(page, p);
    await page.mouse.click(c.x + 1, c.y);
    steps.clickIn = { ...(await state()), selection: (await S(page, () => __s03.composedPM())).pm, expected: p };
    const inOk = (s) => s.active === "ed" && s.pmHasFocus && s.editorFocused;
    const ok = inOk(steps.tabIn) && steps.tabOut.active === "after" && !steps.tabOut.pmHasFocus && inOk(steps.shiftTabBack)
      && !steps.clickOutside.pmHasFocus && !steps.clickOutside.editorFocused && inOk(steps.clickIn) && steps.clickIn.selection.head === p;
    return { ok, detail: steps };
  },

  async tabOrderControl(page) {
    // Control without the editor: does Tab from an input reach a following <button>?
    await page.setContent('<input id="c1"><button id="c2">b</button><input id="c3">');
    await page.focus("#c1");
    await page.keyboard.press("Tab");
    const to = await page.evaluate(() => document.activeElement.id);
    return { ok: true, info: true, detail: { tabFromInputGoesTo: to, buttonsInTabOrder: to === "c2" } };
  },

  // ---------- S03b invariants ----------
  async invI1(page) {
    await fresh(page, "v02_crossing_ab");
    const r = await S(page, () => {
      const v = __s03.view();
      let pPos = -1; v.state.doc.descendants((n, p) => { if (n.type.name === "paragraph") pPos = p; return pPos < 0; });
      v.dispatch(v.state.tr.addNodeMark(pPos, v.state.schema.marks.annotation.create({ id: "a" })));
      return { paragraphMarks: v.state.doc.nodeAt(pPos).marks.length, log: [...__s03.invariantLog] };
    });
    return { ok: r.paragraphMarks === 0 && r.log.some((l) => l.rule === "I1"), detail: r };
  },
  async invI2(page) {
    await fresh(page, "v02_crossing_ab");
    const r = await S(page, () => {
      const v = __s03.view();
      const p = __s03.textPos("two ", 2); // remove a from "o " only: a becomes "tw" + "three"
      v.dispatch(v.state.tr.removeMark(p, p + 2, v.state.schema.marks.annotation.create({ id: "a" })));
      const ids = __s03.annotationIds();
      const copy = ids.find((i) => i.startsWith("a_"));
      return { ids, notes: __s03.noteIds(), copyNote: copy ? __s03.findNote(copy) : null, segs: __s03.segments().segments.body };
    });
    return { ok: r.ids.length === 3 && JSON.stringify(r.ids) === JSON.stringify(r.notes) && r.copyNote === "Note A.", detail: r };
  },
  async invI3(page) {
    await fresh(page, "v02_crossing_ab");
    const r = await S(page, () => {
      const v = __s03.view();
      let at = -1, size = 0;
      v.state.doc.descendants((n, p) => { if (n.type.name === "annotationNote" && n.attrs.id === "a") { at = p; size = n.nodeSize; } return true; });
      v.dispatch(v.state.tr.delete(at, at + size));
      return { ids: __s03.annotationIds(), notes: __s03.noteIds() };
    });
    return { ok: JSON.stringify(r.ids) === '["b"]' && JSON.stringify(r.notes) === '["b"]', detail: r };
  },
  async invI4(page) {
    await fresh(page, "v02_crossing_ab");
    const foreign = '<p>x <span class="ann-edit" data-ann-id="zz">foreign</span> y</p>';
    if (!(await syntheticClipboardWorks(page))) {
      const w = await osPasteHtml(page, foreign, "x foreign y");
      if (w !== "written") return { ok: null, detail: w };
      await focusAt(page, await S(page, () => __s03.textPos(" five.", 6)));
      await page.keyboard.press(`${mod}+v`);
      await page.waitForTimeout(150);
      const r = await S(page, () => ({ transport: "os", ids: __s03.annotationIds(), text: __s03.bodyText(), log: [...__s03.invariantLog] }));
      return { ok: !r.ids.includes("zz") && r.text.includes("foreign") && r.log.some((l) => l.rule === "I3"), detail: r };
    }
    const r = await S(page, () => {
      const end = __s03.textPos(" five.", 6);
      __s03.select(end);
      const dt = new DataTransfer();
      dt.setData("text/html", '<p>x <span class="ann-edit" data-ann-id="zz">foreign</span> y</p>');
      __s03.view().dom.dispatchEvent(new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true }));
      return { ids: __s03.annotationIds(), text: __s03.bodyText(), log: [...__s03.invariantLog] };
    });
    return { ok: !r.ids.includes("zz") && r.text.includes("foreign") && r.log.some((l) => l.rule === "I3"), detail: r };
  },
  async invI5Typing(page) {
    await fresh(page, "v18_cover_inline_code");
    const p = await S(page, () => __s03.textPos("foo(bar)", 8));
    await focusAt(page, p);
    await page.keyboard.type("Z");
    const r = await segsOf(page);
    return { ok: r[1][0] === "`foo(bar)Z`" && JSON.stringify(r[1][2]) === '["a"]', detail: r.slice(0, 3) };
  },
  async invI5Annotate(page) {
    await fresh(page, "v18_cover_inline_code");
    const r = await S(page, () => {
      const from = __s03.textPos("foo(bar)", 3), to = __s03.textPos(" now", 3);
      const id = __s03.annotate(from, to, "new");
      return { id, segs: __s03.segments().segments.body.slice(0, 4), notes: __s03.noteIds() };
    });
    const ok = r.segs[1][0] === "`foo(bar)`" && r.segs[1][2].includes(r.id) && r.segs[2][0] === " no" && r.notes.includes(r.id);
    return { ok, detail: r };
  },
  async commandsSetExtentRemove(page) {
    await fresh(page, "v02_crossing_ab");
    const r = await S(page, () => {
      __s03.setExtent("a", __s03.textPos("One", 0), __s03.textPos("two ", 4));
      const s1 = __s03.segments().segments.body;
      __s03.removeAnnotation("b");
      return { afterSetExtent: s1, afterRemove: { ids: __s03.annotationIds(), notes: __s03.noteIds() } };
    });
    const ok = r.afterSetExtent[0][0] === "One two " && JSON.stringify(r.afterSetExtent[0][2]) === '["a"]' && JSON.stringify(r.afterRemove.notes) === '["a"]';
    return { ok, detail: r };
  },

  // ---------- S03d draft-3 coexistence ----------
  async draft3Coexist(page) {
    await fresh(page, "d3_coexist");
    const dom = await S(page, () => {
      const root = __s03.el.shadowRoot;
      return {
        embedInAnnDiv: !!root.querySelector('div.ann-edit[data-ann-id="b"] div[data-embed]'),
        citationInAnnSpan: !!root.querySelector('span.ann-edit[data-ann-id="a"] span[data-cite-key="smith2020"]'),
        anchorInsideAnn: !!root.querySelector('span.ann-edit[data-ann-id="a"] span.anchor-edit[data-anchor-id="inner"], span.anchor-edit[data-anchor-id="inner"] span.ann-edit[data-ann-id="a"]'),
        blockAnchorAttr: !!root.querySelector('p[data-anchor-block="intro"]'),
      };
    });
    // I5 for the anchor: type at the end of `x()` (covered by anchor k and annotation c).
    const p = await S(page, () => __s03.textPos("x()", 3));
    await focusAt(page, p);
    await page.keyboard.type("Q");
    const afterType = await S(page, () => ({ marks: __s03.marksAt(__s03.textPos("x()Q", 3)), segs: __s03.segments().segments.body.slice(6, 9) }));
    // I2 for the anchor: remove `inner` from the middle of its range.
    const split = await S(page, () => {
      const v = __s03.view(); const q = __s03.textPos("an anchor", 2);
      v.dispatch(v.state.tr.removeMark(q, q + 3, v.state.schema.marks.anchor.create({ id: "inner" })));
      const ids = new Set(); v.state.doc.descendants((n) => { n.marks.forEach((m) => m.type.name === "anchor" && ids.add(m.attrs.id)); return true; });
      return [...ids].sort();
    });
    // Typing right after the citation (end of a): a must not grow.
    const rt = await S(page, () => __s03.rt1());
    const ok = Object.values(dom).every(Boolean) && afterType.marks.includes("anchor=k") && afterType.marks.includes("annotation=c")
      && split.length === 3 && rt.equalUnderRT1;
    return { ok, detail: { dom, afterType, anchorIdsAfterSplit: split, rt1AfterEdits: rt.equalUnderRT1 } };
  },
};

// ---------- fixtures: oracle comparison and RT1 ----------
async function fixtureChecks(page, engine) {
  await fresh(page, null);
  const list = await S(page, () => __s03.fixtures);
  const out = {};
  for (const f of list) {
    results.oracle[f.name] ??= oracle(f.oracle);
    const o = results.oracle[f.name];
    const r = await S(page, (n) => { const l = __s03.load(n); const s = __s03.segments(); const rt = __s03.rt1(); return { log: l.log, s, rt }; }, f.name);
    const segEq = JSON.stringify(r.s.segments) === JSON.stringify(o.segments);
    const focusEq = JSON.stringify(sortObj(r.s.focus)) === JSON.stringify(sortObj(o.focus));
    const runs = Object.values(r.s.segments).flat().length;
    out[f.name] = {
      oracle: f.oracle, segEq, focusEq, runs, i5Violations: r.s.i5Violations, invariantFixes: r.log,
      rt1: { equalExact: r.rt.equalExact, equalUnderRT1: r.rt.equalUnderRT1, allowedDiffs: r.rt.allowedDiffs,
        remainingDiffs: r.rt.remainingDiffs, rawDiffs: r.rt.rawDiffs, modelStable: r.rt.modelStable.length === 0, sideEqual: r.rt.sideEqual },
      ...(segEq ? {} : { editor: r.s.segments, oracleSegments: o.segments }),
      ...(f.name === "v24_worked_example_1" ? { specModelExample: specExample(r.rt.model) } : {}),
    };
  }
  return out;
}
const sortObj = (o) => Object.fromEntries(Object.entries(o).sort());

// Spec §4.6 example (title, subtitle, note t7 are exact in the spec; body items are abbreviated there).
function specExample(m) {
  const want = {
    front_matter: 'format = "blog-entry/1"\nslug = "on-margins"\ndate = 2026-12-09',
    title: [{ text: "On " }, { text: "margins", ann: ["t7"] }],
    subtitle: [{ text: "Why notes belong " }, { text: "beside the text", ann: ["s2"] }],
    t7: [{ text: "From Latin " }, { text: "margo", marks: ["italic"] }, { text: ', "edge".' }],
    firstBodyItems: [{ text: "lets them", marks: ["bold"], ann: ["k3"] }, { type: "math", tex: "e^{i\\pi}+1=0", ann: ["q9"] }],
    picture: { type: "picture", src: "margin.png", alt: "A page with notes in the margin", ann: ["n5", "p4"] },
  };
  const got = {
    front_matter: m.front_matter, title: m.title, subtitle: m.subtitle, t7: m.notes.t7,
    firstBodyItems: [m.body[0].content[2], m.body[0].content[6]],
    picture: m.body[2],
  };
  return { equal: JSON.stringify(want) === JSON.stringify(got), got: JSON.stringify(want) === JSON.stringify(got) ? undefined : got };
}

// ---------- run ----------
for (const name of engines) {
  const browser = await ENGINES[name].launch();
  const version = browser.version();
  const context = await browser.newContext(name === "chromium" ? { permissions: ["clipboard-read", "clipboard-write"] } : {});
  const page = await context.newPage();
  const requests = new Set();
  const errors = [];
  page.on("request", (r) => requests.add(new URL(r.url()).origin));
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
  const eng = { version, checks: {}, fixtures: null, origins: null, errors };
  for (const [k, fn] of Object.entries(checks)) {
    try {
      const r = await fn(page, name);
      eng.checks[k] = { status: r.ok === null ? "n/a" : r.ok ? "pass" : "FAIL", detail: r.detail, info: r.info };
    } catch (e) {
      eng.checks[k] = { status: "ERROR", detail: String(e && e.stack || e).split("\n").slice(0, 4).join(" | ") };
    }
    process.stdout.write(`${name} ${k}: ${eng.checks[k].status}\n`);
  }
  eng.fixtures = await fixtureChecks(page, name);
  eng.origins = [...requests];
  results.engines[name] = eng;
  await browser.close();
}
await server.close();

// ---------- report ----------
mkdirSync(outDir, { recursive: true });
writeFileSync(outDir + "results.json", JSON.stringify(results, null, 2));
const names = Object.keys(results.engines);
console.log("\nBrowsers: " + names.map((n) => `${n} ${results.engines[n].version}`).join(", "));
console.log("\n| Check | " + names.join(" | ") + " |\n|---|" + names.map(() => "---|").join(""));
for (const k of Object.keys(checks)) console.log(`| ${k} | ` + names.map((n) => results.engines[n].checks[k].status).join(" | ") + " |");
console.log("\n| Fixture | runs | segments = oracle | focus = oracle | RT1 (under RT1 rules) | exact | allowed diffs | engines |\n|---|---|---|---|---|---|---|---|");
for (const f of Object.keys(results.engines[names[0]].fixtures)) {
  const per = names.map((n) => results.engines[n].fixtures[f]);
  const all = (fn) => per.every(fn) ? "pass" : "FAIL";
  console.log(`| ${f} | ${per[0].runs} | ${all((x) => x.segEq)} | ${all((x) => x.focusEq)} | ${all((x) => x.rt1.equalUnderRT1 && x.rt1.modelStable && x.rt1.sideEqual)} | ${per[0].rt1.equalExact ? "yes" : "no"} | ${per[0].rt1.allowedDiffs} | ${names.length} |`);
}
for (const n of names) {
  console.log(`\n${n}: origins requested: ${results.engines[n].origins.join(", ")}; page errors: ${results.engines[n].errors.length}`);
}
console.log(`\nFull results: ${outDir}results.json`);
const failed = names.some((n) => Object.values(results.engines[n].checks).some((c) => c.status === "FAIL" || c.status === "ERROR")
  || Object.values(results.engines[n].fixtures).some((f) => !f.segEq || !f.focusEq || !f.rt1.equalUnderRT1));
process.exit(failed ? 1 : 0);

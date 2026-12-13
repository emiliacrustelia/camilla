// DEC-12 #7 tap-targets (02 §4.3): targets smaller than 24x24 CSS px fail unless WCAG 2.2 SC 2.5.8's
// spacing exception holds (a 24 px circle centred on the target meets no other target or circle).
// Inline links inside running text are exempt (SC 2.5.8 "inline"). All viewports (SC 2.5.8 is not
// touch-only).
register("tap-targets", 7, (ctx) => {
  const MIN = ctx.options.tapPx, R = MIN / 2;
  const Q = 'a[href],button,input:not([type="hidden"]),select,textarea,summary,[role="button"],[role="link"],[tabindex]:not([tabindex="-1"])';
  const all = [];
  for (const el of document.body.querySelectorAll(Q)) {
    if (el.disabled || !ctx.visible(el)) continue;
    if (all.some((t) => t.el.contains(el))) continue; // a target inside a target counts once
    const r = el.getBoundingClientRect();
    if (r.width === 0 || r.height === 0) continue;
    const box = { x: r.left + scrollX, y: r.top + scrollY, w: r.width, h: r.height };
    all.push({ el, box, cx: box.x + box.w / 2, cy: box.y + box.h / 2, small: box.w < MIN - 0.01 || box.h < MIN - 0.01 });
  }
  // SC 2.5.8 "inline": a link in a sentence. Climb inline ancestors (e.g. <sup>) to the block, then
  // require 10+ characters of non-target text there, so a row of bare links is not exempt.
  const inlineLink = (el) => {
    if (el.localName !== "a" || getComputedStyle(el).display !== "inline") return false;
    let block = el.parentElement;
    while (block && getComputedStyle(block).display === "inline") block = block.parentElement;
    if (!block) return false;
    let text = "";
    const w = document.createTreeWalker(block, NodeFilter.SHOW_TEXT);
    for (let n = w.nextNode(); n; n = w.nextNode()) if (!n.parentElement.closest(Q)) text += n.data;
    return text.trim().length >= 10;
  };
  const distToBox = (cx, cy, b) => Math.hypot(Math.max(b.x - cx, 0, cx - (b.x + b.w)), Math.max(b.y - cy, 0, cy - (b.y + b.h)));
  const out = [];
  for (const t of all) {
    if (!t.small || inlineLink(t.el)) continue;
    if (ctx.exempt.some((q) => { try { return t.el.closest(q); } catch { return false; } })) continue;
    const crowd = all.find((o) => o !== t && (o.small ? Math.hypot(o.cx - t.cx, o.cy - t.cy) < MIN : distToBox(t.cx, t.cy, o.box) < R));
    if (!crowd) continue;
    out.push({ selector: ctx.sel(t.el), rect: ctx.rect({ x: t.box.x - scrollX, y: t.box.y - scrollY, w: t.box.w, h: t.box.h }),
      message: `target ${Math.round(t.box.w)}x${Math.round(t.box.h)} px < ${MIN}x${MIN} and within ${MIN} px of ${ctx.sel(crowd.el)}` });
    if (out.length >= 20) break;
  }
  return out;
});

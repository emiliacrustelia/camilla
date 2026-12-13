// DEC-12 #3 overlap (02 §4.3): intersecting text Range rects and replaced-element boxes, excluding
// ancestor/descendant pairs, fixed/sticky overlays (criterion 10 covers those) and exemptions, at
// several scroll positions. An intersection counts if it is at least 2x2 px and covers at least 15 % of
// the smaller box (tight line-height makes adjacent line boxes touch by a pixel or two).
register("overlap", 3, async (ctx) => {
  const REPLACED = "img,video,canvas,iframe,embed,object,svg:not(svg svg),input,select,textarea,button";
  const exempt = (el) => ctx.exempt.some((s) => { try { return el.closest(s); } catch { return false; } });
  // Clip each box to its overflow-clipping ancestors, so text cut off by a container (criterion 5's
  // domain) doesn't "overlap" what comes after the container.
  const clipCache = new Map();
  const clipOf = (el) => {
    if (!el || el === document.body || el === document.documentElement) return null;
    if (clipCache.has(el)) return clipCache.get(el);
    let c = clipOf(el.parentElement);
    const s = getComputedStyle(el);
    if (s.overflowX !== "visible" || s.overflowY !== "visible") {
      const r = el.getBoundingClientRect();
      const own = { x: r.left + el.clientLeft, y: r.top + el.clientTop, w: el.clientWidth, h: el.clientHeight };
      c = c ? ctx.inter(c, own) || { x: 0, y: 0, w: 0, h: 0 } : own;
    }
    clipCache.set(el, c);
    return c;
  };
  const clipped = (owner, r) => { const c = clipOf(owner); return c ? ctx.inter(r, c) : r; };
  const collect = () => {
    clipCache.clear();
    const vw = ctx.viewport.clientWidth, vh = ctx.viewport.clientHeight;
    const inView = (r) => r.x < vw && r.y < vh && r.x + r.w > 0 && r.y + r.h > 0;
    const boxes = [];
    const w = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    const range = document.createRange();
    for (let n = w.nextNode(); n; n = w.nextNode()) {
      if (!n.data.trim()) continue;
      const owner = n.parentElement;
      if (!owner || owner.closest("script,style,noscript,template") || ctx.pinned(owner) || exempt(owner) || !ctx.visible(owner)) continue;
      range.selectNodeContents(n);
      for (const cr of range.getClientRects()) {
        const r = clipped(owner, { x: cr.left, y: cr.top, w: cr.width, h: cr.height });
        if (r && r.w >= 1 && r.h >= 1 && inView(r)) boxes.push({ owner, r, kind: "text" });
      }
    }
    for (const el of document.body.querySelectorAll(REPLACED)) {
      if (ctx.pinned(el) || exempt(el) || !ctx.visible(el)) continue;
      const cr = el.getBoundingClientRect();
      const r = clipped(el.parentElement, { x: cr.left, y: cr.top, w: cr.width, h: cr.height });
      if (r && r.w >= 1 && r.h >= 1 && inView(r)) boxes.push({ owner: el, r, kind: el.localName });
    }
    return boxes.sort((a, b) => a.r.y - b.r.y);
  };
  const found = new Map();
  const max = ctx.maxScroll();
  const positions = [...new Set([0, Math.round(max / 2), max])];
  for (const y of positions) {
    await ctx.scrollTo(y);
    const boxes = collect();
    for (let i = 0; i < boxes.length; i++) {
      const a = boxes[i];
      for (let j = i + 1; j < boxes.length && boxes[j].r.y < a.r.y + a.r.h; j++) {
        const b = boxes[j];
        if (a.owner === b.owner || a.owner.contains(b.owner) || b.owner.contains(a.owner)) continue;
        const ix = ctx.inter(a.r, b.r);
        if (!ix || ix.w < 2 || ix.h < 2) continue;
        if (ix.w * ix.h < 0.15 * Math.min(a.r.w * a.r.h, b.r.w * b.r.h)) continue;
        const sa = ctx.sel(a.owner), sb = ctx.sel(b.owner);
        const key = sa < sb ? sa + " | " + sb : sb + " | " + sa;
        if (!found.has(key)) found.set(key, { selector: sa, message: `${a.kind} of ${sa} overlaps ${b.kind} of ${sb} by ${Math.round(ix.w)}x${Math.round(ix.h)} px (scrollY ${y})`, rect: ctx.rect(ix), other: sb });
      }
    }
  }
  await ctx.scrollTo(0);
  return [...found.values()];
});

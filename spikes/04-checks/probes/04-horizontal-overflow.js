// DEC-12 #4 horizontal-overflow (02 §4.3): the page is wider than the viewport. 02 says
// scrollWidth > innerWidth; this uses the root's clientWidth (innerWidth minus a classic vertical
// scrollbar), so a 100vw element under a classic scrollbar counts too. Culprit = outermost element that
// protrudes past the right edge and is not inside an overflow-x auto/scroll/hidden/clip container.
register("horizontal-overflow", 4, (ctx) => {
  const de = document.documentElement, se = document.scrollingElement || de;
  const cw = de.clientWidth;
  const sw = Math.max(se.scrollWidth, document.body ? document.body.scrollWidth : 0);
  if (sw <= cw + 1) return [];
  const culprits = [];
  const walk = (el) => {
    for (const c of el.children) {
      if (culprits.length >= 5) return;
      const s = getComputedStyle(c);
      if (s.display === "none" || s.position === "fixed") continue;
      const r = c.getBoundingClientRect();
      if (r.right + scrollX > cw + 1 && r.width > 0) { culprits.push(c); continue; }
      if (/(auto|scroll|hidden|clip)/.test(s.overflowX)) continue;
      walk(c);
    }
  };
  if (document.body) walk(document.body);
  const exempt = (el) => ctx.exempt.some((s) => { try { return el.closest(s); } catch { return false; } });
  const list = culprits.filter((c) => !exempt(c));
  if (culprits.length && !list.length) return [];
  const targets = list.length ? list : [document.body];
  return targets.map((c) => ({
    selector: ctx.sel(c), rect: ctx.rect(c.getBoundingClientRect()),
    message: `page is ${sw}px wide in a ${cw}px viewport (innerWidth ${innerWidth}); ${ctx.sel(c)} reaches ${Math.round(c.getBoundingClientRect().right + scrollX)}px`,
  }));
});

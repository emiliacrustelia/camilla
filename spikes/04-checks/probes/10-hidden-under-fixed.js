// DEC-12 #10 hidden-under-fixed (02 §4.3): navigate to each in-page #id target (AN19 note links
// included) and ask elementFromPoint at the target's top whether a fixed or sticky element covers it.
// Navigation uses location.replace("#id") so no history entries pile up (in a frame they would land in
// the author's tab history).
register("hidden-under-fixed", 10, async (ctx) => {
  const ids = new Set();
  for (const a of document.querySelectorAll('a[href^="#"]')) {
    const id = decodeURIComponent(a.getAttribute("href").slice(1));
    if (id && document.getElementById(id)) ids.add(id);
  }
  if (!ids.size) return [];
  const pins = [...document.body.getElementsByTagName("*")].filter((el) => { const p = getComputedStyle(el).position; return (p === "fixed" || p === "sticky") && ctx.visible(el); });
  if (!pins.length) return [];
  const out = [];
  const start = location.href.split("#")[0];
  for (const id of ids) {
    const target = document.getElementById(id);
    try { location.replace("#" + encodeURIComponent(id)); } catch { target.scrollIntoView(); }
    await ctx.frames(2);
    await ctx.sleep(30);
    const r = target.getBoundingClientRect();
    if (r.height === 0 && r.width === 0) continue;
    const x = Math.min(Math.max(r.left + Math.min(r.width, ctx.viewport.clientWidth) / 2, 1), ctx.viewport.clientWidth - 1);
    const y = Math.max(r.top + 2, 1);
    const hit = document.elementFromPoint(x, y);
    const cover = hit && !target.contains(hit) && !hit.contains(target) ? pins.find((p) => p.contains(hit)) : null;
    if (cover) out.push({ selector: "#" + id, rect: ctx.rect(r), signal: "elementFromPoint",
      message: `#${id} lands at y=${Math.round(r.top)} under ${ctx.sel(cover)} (bottom ${Math.round(cover.getBoundingClientRect().bottom)})` });
  }
  try { location.replace(start + "#"); } catch {}
  await ctx.scrollTo(0);
  return out;
});

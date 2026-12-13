// DEC-12 #6 small-text (02 §4.3): computed font size < 12 CSS px on phones (configurable). The size is
// multiplied by visualViewport.scale, so a page laid out at 980 px and zoomed out by mobile emulation
// counts at its effective size. Second signal (spike addition, PROPOSAL): a static lint for a missing
// <meta name=viewport content="width=device-width">, which a local frame can't otherwise see (the
// meta viewport only applies to top-level mobile pages).
register("small-text", 6, (ctx) => {
  if (!ctx.isPhone) return [];
  const out = [];
  if (ctx.options.metaViewportLint) {
    const mv = document.querySelector('meta[name="viewport" i]');
    if (!mv || !/width\s*=\s*device-width/i.test(mv.content || ""))
      out.push({ selector: "head", signal: "no-meta-viewport", message: 'no <meta name="viewport" content="width=device-width">: phones lay the page out ~980 px wide and shrink it' });
  }
  const scale = ctx.viewport.scale || 1;
  const seen = new Set();
  const w = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  let count = 0;
  for (let n = w.nextNode(); n; n = w.nextNode()) {
    if (!n.data.trim()) continue;
    const el = n.parentElement;
    if (!el || seen.has(el) || el.closest("script,style,noscript,template")) continue;
    seen.add(el);
    if (!ctx.visible(el)) continue;
    const px = parseFloat(getComputedStyle(el).fontSize) * scale;
    if (px >= ctx.options.smallTextPx) continue;
    if (ctx.exempt.some((q) => { try { return el.closest(q); } catch { return false; } })) continue;
    count++;
    if (out.length < 10) out.push({ selector: ctx.sel(el), signal: scale < 1 ? "scaled" : "computed", rect: ctx.rect(el.getBoundingClientRect()),
      message: `text at ${px.toFixed(1)} px${scale !== 1 ? ` (${getComputedStyle(el).fontSize} x scale ${scale.toFixed(3)})` : ""} < ${ctx.options.smallTextPx} px: "${n.data.trim().slice(0, 40)}"` });
  }
  if (count > 10) out.push({ selector: "body", signal: "summary", message: `${count} text elements below ${ctx.options.smallTextPx} px in total` });
  return out;
});

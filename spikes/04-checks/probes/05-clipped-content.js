// DEC-12 #5 clipped-content (02 §4.3): overflow hidden/clip boxes with text or images whose scroll size
// exceeds the client size. Intentional truncation is exempt: text-overflow: ellipsis (x),
// -webkit-line-clamp (y), and visually-hidden boxes (1x1 px).
register("clipped-content", 5, (ctx) => {
  const out = [];
  for (const el of document.body.getElementsByTagName("*")) {
    const s = getComputedStyle(el);
    const hx = /(hidden|clip)/.test(s.overflowX), hy = /(hidden|clip)/.test(s.overflowY);
    if (!hx && !hy) continue;
    if (el.clientWidth <= 1 || el.clientHeight <= 1 || !ctx.visible(el)) continue;
    if (!el.textContent.trim() && !el.querySelector("img,video,svg,canvas")) continue;
    const clamp = s.webkitLineClamp && s.webkitLineClamp !== "none";
    const overX = hx && el.scrollWidth > el.clientWidth + 1 && s.textOverflow !== "ellipsis";
    const overY = hy && el.scrollHeight > el.clientHeight + 1 && !clamp;
    if (!overX && !overY) continue;
    if (ctx.exempt.some((q) => { try { return el.closest(q); } catch { return false; } })) continue;
    out.push({ selector: ctx.sel(el), rect: ctx.rect(el.getBoundingClientRect()),
      message: `${overY ? `content ${el.scrollHeight}px tall in a ${el.clientHeight}px box` : ""}${overX && overY ? "; " : ""}${overX ? `content ${el.scrollWidth}px wide in a ${el.clientWidth}px box` : ""} (overflow ${s.overflowX}/${s.overflowY})` });
    if (out.length >= 20) break;
  }
  return out;
});

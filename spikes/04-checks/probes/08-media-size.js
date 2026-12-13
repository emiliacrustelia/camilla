// DEC-12 #8 media-size (02 §4.3): media with no reserved size (no width/height attributes and no CSS
// aspect-ratio) or drawn more than 1 % off its natural aspect ratio without object-fit.
register("media-size", 8, (ctx) => {
  const out = [];
  for (const el of document.body.querySelectorAll("img,video")) {
    if (!ctx.visible(el)) continue;
    if (ctx.exempt.some((q) => { try { return el.closest(q); } catch { return false; } })) continue;
    const s = getComputedStyle(el);
    const attrs = el.hasAttribute("width") && el.hasAttribute("height");
    const cssRatio = s.aspectRatio && s.aspectRatio !== "auto" && !/^auto\b/.test(s.aspectRatio) ? s.aspectRatio : null;
    const mappedRatio = /^auto\s+\d/.test(s.aspectRatio || ""); // width/height attributes map to "auto w / h"
    if (!attrs && !cssRatio && !mappedRatio) {
      out.push({ selector: ctx.sel(el), signal: "unsized", rect: ctx.rect(el.getBoundingClientRect()),
        message: `${el.localName} has no width/height attributes or aspect-ratio (no reserved size)` });
      continue;
    }
    const nw = el.localName === "img" ? el.naturalWidth : el.videoWidth, nh = el.localName === "img" ? el.naturalHeight : el.videoHeight;
    if (!nw || !nh) continue;
    if (s.objectFit && s.objectFit !== "fill") continue;
    const pl = parseFloat(s.paddingLeft) + parseFloat(s.paddingRight), pt = parseFloat(s.paddingTop) + parseFloat(s.paddingBottom);
    const bl = parseFloat(s.borderLeftWidth) + parseFloat(s.borderRightWidth), bt = parseFloat(s.borderTopWidth) + parseFloat(s.borderBottomWidth);
    const r = el.getBoundingClientRect();
    const w = r.width - pl - bl, h = r.height - pt - bt;
    if (w < 2 || h < 2) continue;
    const off = (w / h) / (nw / nh) - 1;
    if (Math.abs(off) > 0.01)
      out.push({ selector: ctx.sel(el), signal: "distorted", rect: ctx.rect(r),
        message: `drawn ${Math.round(w)}x${Math.round(h)} for a ${nw}x${nh} source: ratio ${(off * 100).toFixed(1)} % off, object-fit ${s.objectFit || "fill"}` });
  }
  return out;
});

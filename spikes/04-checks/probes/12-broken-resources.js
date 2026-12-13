// DEC-12 #12 broken-resources (02 §4.3, non-waivable): in-page signals only (local pre-flight):
// resource error events, img.naturalWidth == 0, PerformanceResourceTiming.responseStatus >= 400 where
// the engine exposes it, error / unhandledrejection, CSP securitypolicyviolation, console.error from page
// scripts, and (spike addition) a static lint for off-origin subresource URLs, which CI blocks.
// CI adds requestfailed, HTTP >= 400, console errors and pageerror from Playwright (run/s08-ci.mjs).
register("broken-resources", 12, (ctx) => {
  const out = [];
  const seen = new Set();
  const add = (key, f) => { if (!seen.has(key) && out.length < 20) { seen.add(key); out.push(f); } };
  const short = (u) => String(u).replace(/^https?:\/\/[^/]+/, "").slice(0, 120);
  for (const e of S.resErrors) add("res|" + e.url, { selector: ctx.sel(e.el) || e.tag, signal: "error-event", message: `${e.tag} failed to load ${short(e.url)}` });
  for (const img of document.images) {
    if (img.complete && img.naturalWidth === 0 && (img.currentSrc || img.src))
      add("res|" + (img.currentSrc || img.src), { selector: ctx.sel(img), signal: "naturalWidth", message: `image ${short(img.currentSrc || img.src)} is broken (naturalWidth 0)` });
  }
  for (const r of performance.getEntriesByType("resource")) {
    if (typeof r.responseStatus === "number" && r.responseStatus >= 400)
      add("res|" + r.name, { selector: r.initiatorType, signal: "resource-timing", message: `${r.initiatorType} ${short(r.name)} answered ${r.responseStatus}` });
  }
  if (document.fonts) for (const f of document.fonts) if (f.status === "error") add("font|" + f.family, { selector: "@font-face", signal: "font", message: `web font "${f.family}" failed to load` });
  for (const e of S.errors) add("err|" + e.message, { selector: "script", signal: "error", message: `uncaught error: ${e.message}${e.file ? ` (${short(e.file)}:${e.line})` : ""}` });
  for (const e of S.rejections) add("rej|" + e.message, { selector: "script", signal: "unhandledrejection", message: `unhandled rejection: ${e.message}` });
  for (const e of S.csp) add("csp|" + e.directive + e.blocked, { selector: "html", signal: "csp", message: `CSP ${e.directive} blocked ${short(e.blocked) || "(inline)"}` });
  for (const e of S.consoleErrors) add("con|" + e.message, { selector: "script", signal: "console.error", message: `console.error: ${e.message}` });
  if (ctx.options.offOriginLint) {
    const here = new URL(location.href).origin; // the URL's origin, not the opaque sandbox origin
    for (const el of document.querySelectorAll("img[src],script[src],link[href],video[src],audio[src],source[src],iframe[src],embed[src],object[data]")) {
      if (el.localName === "link" && !/\b(stylesheet|icon|preload|modulepreload|manifest)\b/i.test(el.rel)) continue;
      const raw = el.getAttribute("src") || el.getAttribute("href") || el.getAttribute("data");
      let u; try { u = new URL(raw, location.href); } catch { continue; }
      if ((u.protocol === "http:" || u.protocol === "https:") && u.origin !== here)
        add("off|" + u.href, { selector: ctx.sel(el), signal: "off-origin-url", message: `off-origin subresource ${u.origin}${short(u.pathname)}` });
    }
  }
  return out;
});

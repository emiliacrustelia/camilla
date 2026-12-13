// Runner (spike S08): builds ctx, runs the probes in phases and answers the local pre-flight frame's
// MessageChannel (01 §7.6) or Playwright's page.evaluate (02 §4.1).
// Phases (02 §4.3 sequence): "initial" = load, fonts ready, observe, scripted scroll, then measure;
// the runner outside swaps width and height ("swapped"), then swaps back ("restored"); in those two
// phases only DEC-12 #9 runs (re-runs 1, 3, 4).
const DEFAULTS = {
  observeMs: 600, scroll: true, smallTextPx: 12, tapPx: 24, lsThreshold: 0.1, lsApproxThreshold: 0.1,
  jankMs: 50, jankApproxGapMs: 50, jankApproxTimerMs: 60, metaViewportLint: true, offOriginLint: true,
};
const BASE = ["layout-shift", "overlap", "horizontal-overflow", "clipped-content", "small-text", "tap-targets", "media-size", "hidden-under-fixed", "jank", "broken-resources"];
const CLASS_OF = (w) => (w < 600 ? "phone" : w < 1024 ? "tablet" : "laptop");
C.defaults = DEFAULTS;
let initialKeys = new Set(), swapStartedAt = Infinity;

function makeCtx({ phase = "initial", preset = null, mode = "ci", options = {}, exempt = [] }) {
  const cls = (preset && preset.class) || CLASS_OF(innerWidth);
  return {
    ...H, mode, phase, preset, class: cls, isPhone: cls === "phone", isTablet: cls === "tablet",
    viewport: H.viewport(), options: { ...DEFAULTS, ...options }, exempt, initialKeys, swapStartedAt,
  };
}

async function settle(o) {
  if (document.readyState !== "complete") await new Promise((r) => addEventListener("load", r, { once: true }));
  try { await Promise.race([document.fonts.ready, H.sleep(3000)]); } catch {}
  await H.frames(2);
}

async function scrollThrough() {
  const step = Math.max(200, Math.round(innerHeight * 0.8));
  const max = H.maxScroll();
  for (let y = step, i = 0; i < 15; y += step, i++) {
    window.scrollTo(0, Math.min(y, max));
    await H.frames(1);
    await H.sleep(30);
    if (y >= max) break;
  }
  await H.sleep(100);
  window.scrollTo(0, 0);
  await H.frames(2);
}

// #9 needs the page's own resize listeners to have run before it checks. The size can change before the
// resize event fires (the event waits for the next rendering update, which a hidden or occluded window
// may not get), so wait for the event itself; without it the phase is reported as an error, not a pass.
async function waitViewport(w, h, ms) {
  const t = now();
  const seen = () => S.resizes.some((r) => r.t >= t - 1000 && r.w === w && r.h === h);
  while (now() - t < ms && (innerWidth !== w || innerHeight !== h || !seen())) await H.sleep(20);
  return innerWidth === w && innerHeight === h ? (seen() ? null : "no resize event within " + ms + " ms") : `viewport ${innerWidth}x${innerHeight}, expected ${w}x${h}`;
}

async function run(o = {}) {
  const t0 = now();
  const phase = o.phase || "initial";
  const opts = { ...DEFAULTS, ...(o.options || {}) };
  const pre = [];
  if (phase === "initial") {
    await settle(opts);
    await H.sleep(opts.observeMs);
    if (opts.scroll) await scrollThrough();
  } else {
    if (swapStartedAt === Infinity) swapStartedAt = o.swapStartedAt ?? now();
    if (o.expect) { const err = await waitViewport(o.expect.width, o.expect.height, 3000); if (err) pre.push({ check: "resize-rotation", error: err }); }
    await H.frames(2);
    await H.sleep(150);
  }
  const ctx = makeCtx({ ...o, phase, options: opts });
  const ids = phase === "initial" ? o.checks || BASE : ["resize-rotation"];
  const findings = [], errors = [...pre];
  for (const id of ids) {
    const p = C.probes[id];
    if (!p) { errors.push({ check: id, error: "no such probe" }); continue; }
    try {
      for (const f of (await p.fn(ctx)) || []) {
        findings.push({ check: f.check || id, num: p.num, selector: f.selector || "", message: f.message || "",
          ...(f.rect ? { rect: f.rect } : {}), ...(f.signal ? { signal: f.signal } : {}), ...((f.advisory ?? p.advisory) ? { advisory: true } : {}), phase });
      }
    } catch (e) { errors.push({ check: id, error: String((e && e.stack) || e).slice(0, 300) }); }
  }
  if (phase === "initial") {
    initialKeys = new Set(findings.map((f) => f.check + "|" + f.selector));
    swapStartedAt = Infinity;
  }
  return { phase, ms: Math.round(now() - t0), at: Math.round(now()), viewport: H.viewport(), findings, errors };
}
C.run = run;
// Called by the runner right before it swaps (so #9's "since" excludes load-time shifts).
C.markSwap = () => { swapStartedAt = now(); return swapStartedAt; };

// Environment report for the hidden-frame experiment (S08): what a sandboxed frame can see.
async function env({ sampleMs = 600 } = {}) {
  const f0 = S.frames, k0 = S.timerTicks, t0 = now();
  let io = null;
  try {
    io = await new Promise((r) => {
      const ob = new IntersectionObserver((es) => { ob.disconnect(); r({ isIntersecting: es[0].isIntersecting, ratio: +es[0].intersectionRatio.toFixed(3) }); });
      ob.observe(document.documentElement);
      setTimeout(() => r(null), 1000);
    });
  } catch {}
  await H.sleep(Math.max(0, sampleMs - (now() - t0)));
  const dt = now() - t0;
  const body = document.body ? document.body.getBoundingClientRect() : null;
  const res = performance.getEntriesByType("resource").map((e) => ({
    name: e.name.replace(/^https?:\/\/[^/]+/, "").replace(/^.*\/site-fixture\//, "").slice(0, 60), type: e.initiatorType,
    responseStatus: e.responseStatus ?? "n/a", transferSize: e.transferSize, encodedBodySize: e.encodedBodySize,
    duration: Math.round(e.duration), nextHop: e.nextHopProtocol ?? "n/a",
  }));
  const mm = (q) => matchMedia(q).matches;
  return {
    rafPerSec: Math.round(((S.frames - f0) / dt) * 1000), timerPerSec: Math.round(((S.timerTicks - k0) / dt) * 1000),
    medianFrameMs: S.intervals.length ? +[...S.intervals].sort((a, b) => a - b)[S.intervals.length >> 1].toFixed(1) : null,
    origin: self.origin, urlOrigin: location.origin, isTop: window.top === window,
    visibilityState: document.visibilityState, hasFocus: document.hasFocus(), io,
    layout: body ? { bodyW: Math.round(body.width), bodyH: Math.round(body.height) } : null,
    elementFromPoint: (document.elementFromPoint(5, 5) || {}).localName || null,
    viewport: H.viewport(), screen: { w: screen.width, h: screen.height },
    media: { coarse: mm("(pointer: coarse)"), hoverNone: mm("(hover: none)"), anyCoarse: mm("(any-pointer: coarse)") },
    supportedEntryTypes: (PerformanceObserver.supportedEntryTypes || []).slice(),
    resources: res, resErrors: S.resErrors.map((e) => ({ tag: e.tag, url: e.url.replace(/^https?:\/\/[^/]+/, "") })),
    csp: S.csp.map((e) => ({ directive: e.directive, blocked: e.blocked.replace(/^https?:\/\/[^/]+/, "") })),
    errors: S.errors.map((e) => ({ message: e.message, file: e.file ? "(set)" : "", line: e.line })),
    rejections: S.rejections.map((e) => e.message),
    images: [...document.images].map((i) => ({ src: i.getAttribute("src"), complete: i.complete, naturalWidth: i.naturalWidth })),
    fonts: document.fonts ? { status: document.fonts.status, loaded: [...document.fonts].filter((f) => f.status === "loaded").map((f) => f.family), failed: [...document.fonts].filter((f) => f.status === "error").map((f) => f.family) } : null,
    scriptRan: !!window.__fixtureScriptRan, nativeLs: S.native.ls.length,
    ua: navigator.userAgent,
  };
}

C.handle = async (q) => {
  if (q.cmd === "run") return run(q);
  if (q.cmd === "markSwap") return C.markSwap();
  if (q.cmd === "metrics") return C.metrics(q);
  if (q.cmd === "env") return env(q);
  throw new Error("unknown cmd " + q.cmd);
};

// Local pre-flight frame (01 §7.6): the parent hands over a MessagePort; everything else goes over it.
addEventListener("message", (e) => {
  const d = e.data;
  if (window.parent === window || e.source !== window.parent || !d || d.type !== "camilla-probe-init" || !e.ports || !e.ports[0]) return;
  const port = e.ports[0];
  port.onmessage = async (m) => {
    const q = m.data || {};
    let reply;
    try { reply = { id: q.id, ok: true, result: await C.handle(q) }; }
    catch (err) { reply = { id: q.id, ok: false, error: String((err && err.stack) || err).slice(0, 500) }; }
    port.postMessage(reply);
  };
  port.postMessage({ type: "ready", version: C.version, readyState: document.readyState });
});

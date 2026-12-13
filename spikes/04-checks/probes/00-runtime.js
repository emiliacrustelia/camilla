// Probe runtime (spike S08/S10): registry, ctx helpers and the always-on trackers.
// Contract: each probe is a pure in-page function (ctx) => Finding[] (02 §4.4), with
// Finding = { check, selector, message, rect?, signal? }. The bundle is injected as the first script
// (local: server route, 01 §7.6; CI: addInitScript, 02 §4.1), so the trackers below see the whole load:
//   - DEC-12 #1 layout-shift: native Layout Instability where supported (Chromium), plus the rAF
//     approximation (impact fraction x distance fraction from rAF-sampled rects, 02 §4.3 CONFLICT).
//   - DEC-12 #11 jank: native longtask / long-animation-frame where supported, plus gaps between rAF
//     callbacks and a 10 ms timer heartbeat (approximations).
//   - DEC-12 #12 broken-resources: resource error events, error, unhandledrejection,
//     securitypolicyviolation, console.error from page scripts.
if (window.__camillaChecks) return; // addInitScript can run more than once per document
const now = () => performance.now();
const C = (window.__camillaChecks = {
  version: "spike-04.1", installedAt: now(), readyStateAtInstall: document.readyState, probes: {}, order: [],
});
function register(id, num, fn, meta = {}) { C.probes[id] = { id, num, fn, advisory: !!meta.advisory }; C.order.push(id); }

const S = (C.state = {
  resErrors: [], errors: [], rejections: [], csp: [], consoleErrors: [], lastInput: -1e9, resizes: [],
  shifts: [], frames: 0, frameGaps: [], intervals: [], timerTicks: 0, timerGaps: [],
  native: { supported: {}, ls: [], loaf: [], longtask: [], fcp: null }, lsError: null,
});

// ---- DEC-12 #12 in-page signals (02 §4.3: "yes (in-page signals)" locally)
addEventListener("error", (e) => {
  const t = e.target;
  if (t && t !== window && t.nodeType === 1)
    S.resErrors.push({ t: now(), tag: t.localName, url: String(t.currentSrc || t.src || t.href || "").slice(0, 300), el: t });
  else S.errors.push({ t: now(), message: String(e.message || "").slice(0, 200), file: String(e.filename || "").slice(0, 200), line: e.lineno || 0 });
}, true);
addEventListener("unhandledrejection", (e) => S.rejections.push({ t: now(), message: String((e.reason && e.reason.message) || e.reason).slice(0, 200) }));
addEventListener("securitypolicyviolation", (e) => S.csp.push({
  t: now(), directive: e.effectiveDirective || e.violatedDirective, blocked: String(e.blockedURI || "").slice(0, 300),
}), true);
try {
  const orig = console.error;
  console.error = function (...a) {
    S.consoleErrors.push({ t: now(), message: a.map((x) => String((x && x.message) || x)).join(" ").slice(0, 200) });
    return orig.apply(this, a);
  };
} catch {}
// Layout Instability's hadRecentInput: discrete input within 500 ms (scrolling is not input).
for (const type of ["pointerdown", "mousedown", "keydown", "touchstart"])
  addEventListener(type, (e) => { if (e.isTrusted) S.lastInput = now(); }, { capture: true, passive: true });

// ---- native observers (Chromium only, 02 §4.3 "Chromium: ...")
const observe = (type, fn) => {
  try {
    if (!(PerformanceObserver.supportedEntryTypes || []).includes(type)) return void (S.native.supported[type] = false);
    new PerformanceObserver((l) => l.getEntries().forEach(fn)).observe({ type, buffered: true });
    S.native.supported[type] = true;
  } catch { S.native.supported[type] = false; }
};
// A frame resized by its parent reports the resize itself as layout shift in Chromium (S08 finding), so
// native entries within 500 ms after a resize event are kept apart (afterResize) and not counted.
const nearResize = (t) => S.resizes.some((r) => t - r.t > -50 && t - r.t < 500);
observe("layout-shift", (e) => { if (!e.hadRecentInput) S.native.ls.push({ t: e.startTime, v: e.value, afterResize: nearResize(e.startTime) }); });
observe("long-animation-frame", (e) => S.native.loaf.push({ t: e.startTime, d: e.duration, b: e.blockingDuration || 0 }));
// Long tasks of other frames in the same renderer show up too (name "cross-origin-unreachable" etc.);
// only "self" counts, or one busy frame would fail every frame running beside it.
observe("longtask", (e) => S.native.longtask.push({ t: e.startTime, d: e.duration, self: e.name === "self" }));
observe("paint", (e) => { if (e.name === "first-contentful-paint") S.native.fcp = e.startTime; });

// ---- helpers shared by the probes (exposed on ctx as well)
const H = {
  now,
  sleep: (ms) => new Promise((r) => setTimeout(r, ms)),
  // One animation frame, or 100 ms if rAF is throttled (hidden frames), so probes never hang.
  frame: () => new Promise((r) => { let done = false; const f = () => { if (!done) { done = true; r(); } }; requestAnimationFrame(f); setTimeout(f, 100); }),
  async frames(n) { for (let i = 0; i < n; i++) await H.frame(); },
  style: (el) => getComputedStyle(el),
  sel(el) {
    if (!el || el.nodeType !== 1) return "";
    const parts = [];
    for (let e = el; e && e.nodeType === 1 && parts.length < 5; e = e.parentElement) {
      if (e.id && /^[A-Za-z][\w-]*$/.test(e.id)) { parts.unshift("#" + e.id); break; }
      let s = e.localName;
      const cls = [...e.classList].filter((c) => /^[A-Za-z][\w-]*$/.test(c)).slice(0, 2);
      if (cls.length) s += "." + cls.join(".");
      const p = e.parentElement;
      if (p && e.localName !== "body" && e.localName !== "html") {
        const same = [...p.children].filter((c) => c.localName === e.localName);
        if (same.length > 1) s += `:nth-of-type(${same.indexOf(e) + 1})`;
      }
      parts.unshift(s);
      if (e.localName === "body") break;
    }
    return parts.join(" > ");
  },
  rect(r) { return { x: Math.round(r.left ?? r.x), y: Math.round(r.top ?? r.y), w: Math.round(r.width ?? r.w), h: Math.round(r.height ?? r.h) }; },
  // Visible: has a box, visibility visible, not opacity 0 (self or ancestor) where checkVisibility exists.
  visible(el) {
    if (el.checkVisibility) return el.checkVisibility({ opacityProperty: true, visibilityProperty: true });
    const s = getComputedStyle(el);
    return s.visibility !== "hidden" && s.display !== "none" && +s.opacity > 0 && el.getClientRects().length > 0;
  },
  pinnedCache: new WeakMap(),
  // Fixed or sticky, itself or an ancestor (overlays, criterion 10's domain).
  pinned(el) {
    let v = H.pinnedCache.get(el);
    if (v !== undefined) return v;
    const pos = getComputedStyle(el).position;
    const p = el.parentElement;
    v = pos === "fixed" || pos === "sticky" || (!!p && p !== document.documentElement && H.pinned(p));
    H.pinnedCache.set(el, v);
    return v;
  },
  inter(a, b) {
    const x = Math.max(a.x, b.x), y = Math.max(a.y, b.y);
    const w = Math.min(a.x + a.w, b.x + b.w) - x, h = Math.min(a.y + a.h, b.y + b.h) - y;
    return w > 0 && h > 0 ? { x, y, w, h } : null;
  },
  viewport() {
    const de = document.documentElement;
    return { width: innerWidth, height: innerHeight, clientWidth: de.clientWidth, clientHeight: de.clientHeight,
      scale: (window.visualViewport && visualViewport.scale) || 1, dpr: devicePixelRatio };
  },
  async scrollTo(y) { window.scrollTo(0, y); await H.frames(2); },
  maxScroll() { const se = document.scrollingElement || document.documentElement; return Math.max(0, se.scrollHeight - innerHeight); },
  sessionMax(list) { // Chromium CLS session windows: gap < 1 s, window <= 5 s; value = max window sum
    let best = 0, cur = 0, start = -1, last = -1;
    for (const s of [...list].sort((a, b) => a.t - b.t)) {
      if (start < 0 || s.t - last >= 1000 || s.t - start > 5000) { cur = 0; start = s.t; }
      cur += s.v; last = s.t; best = Math.max(best, cur);
    }
    return best;
  },
};
C.helpers = H;

// ---- rAF loop: layout-shift approximation (DEC-12 #1) and frame gaps (DEC-12 #11)
let lsGen = 0, lsReset = true, lastTs = 0;
let prevBox = new WeakMap();
const MOVE = 3; // Layout Instability ignores moves under 3 CSS px
addEventListener("resize", () => { S.resizes.push({ t: now(), w: innerWidth, h: innerHeight }); lsReset = true; });

function unionFraction(rects, vw, vh) {
  const cell = Math.max(4, Math.ceil(Math.max(vw, vh) / 320));
  const cols = Math.ceil(vw / cell), rows = Math.ceil(vh / cell);
  const g = new Uint8Array(cols * rows);
  let cells = 0;
  for (const r of rects) {
    const x0 = Math.max(0, Math.floor(r.x / cell)), x1 = Math.min(cols, Math.ceil((r.x + r.w) / cell));
    const y0 = Math.max(0, Math.floor(r.y / cell)), y1 = Math.min(rows, Math.ceil((r.y + r.h) / cell));
    for (let y = y0; y < y1; y++) for (let k = y * cols + x0, e = y * cols + x1; k < e; k++) if (!g[k]) { g[k] = 1; cells++; }
  }
  return Math.min(1, (cells * cell * cell) / (vw * vh));
}

function sampleShifts() {
  const body = document.body;
  if (!body) return;
  if (S.frames % 10 === 0) H.pinnedCache = new WeakMap(); // position can change (e.g. header made fixed on scroll)
  const de = document.documentElement;
  const vw = de.clientWidth, vh = de.clientHeight, sx = scrollX, sy = scrollY;
  const t = now();
  if (lsReset) { lsGen++; lsReset = false; } // a resize starts a new baseline
  const ignore = t - S.lastInput < 500;
  const els = body.getElementsByTagName("*");
  const n = Math.min(els.length, 4000);
  const inView = (x, y, w, h) => x < vw && y < vh && x + w > 0 && y + h > 0;
  let rects = null, maxDist = 0, moved = 0;
  // Fixed/sticky status straight from the styles, for elements that seem to have moved: the cached value
  // can lag when a page turns an element fixed on scroll, and a lagging value counts the scroll as a shift.
  const freshPinned = (el) => { for (let e = el; e && e !== document.documentElement; e = e.parentElement) { const p = getComputedStyle(e).position; if (p === "fixed" || p === "sticky") return true; } return false; };
  for (let i = 0; i < n; i++) {
    const el = els[i];
    const r = el.getBoundingClientRect();
    if (r.width === 0 && r.height === 0) { prevBox.delete(el); continue; }
    let pin = H.pinned(el);
    let dx = pin ? r.left : r.left + sx, dy = pin ? r.top : r.top + sy;
    const p = prevBox.get(el);
    let mx = p ? Math.abs(dx - p.dx) : 0, my = p ? Math.abs(dy - p.dy) : 0;
    if (p && p.gen === lsGen && (mx >= MOVE || my >= MOVE)) {
      const fresh = freshPinned(el);
      if (fresh !== pin) { pin = fresh; H.pinnedCache = new WeakMap(); dx = pin ? r.left : r.left + sx; dy = pin ? r.top : r.top + sy; mx = Math.abs(dx - p.dx); my = Math.abs(dy - p.dy); }
    }
    prevBox.set(el, { gen: lsGen, pin, dx, dy, x: r.left, y: r.top, w: r.width, h: r.height });
    if (!p || p.gen !== lsGen || ignore) continue;
    if (p.pin !== pin) continue; // just switched between fixed/sticky and in-flow: no comparable position
    if (mx < MOVE && my < MOVE) continue;
    if (!inView(p.x, p.y, p.w, p.h) && !inView(r.left, r.top, r.width, r.height)) continue;
    (rects ||= []).push(p, { x: r.left, y: r.top, w: r.width, h: r.height });
    maxDist = Math.max(maxDist, mx, my);
    moved++;
  }
  if (rects) {
    const impact = unionFraction(rects, vw, vh);
    const score = impact * (Math.min(maxDist, Math.max(vw, vh)) / Math.max(vw, vh));
    S.shifts.push({ t, v: score, impact: +impact.toFixed(4), dist: Math.round(maxDist), moved });
  }
}

// Gaps use performance.now() in the callback, not the rAF timestamp: Chromium's timestamp is the frame's
// scheduled time and under-reports a blocked main thread (33 ms for a 60 ms task, S10).
function onFrame() {
  const t = now();
  S.frames++;
  if (lastTs) {
    const gap = t - lastTs;
    if (S.intervals.length < 5000) S.intervals.push(gap);
    if (gap > 35) S.frameGaps.push({ t, gap }); // kept from 35 ms so S10 can calibrate below 50
  }
  lastTs = t;
  try { sampleShifts(); } catch (e) { S.lsError = String(e).slice(0, 200); }
  requestAnimationFrame(onFrame);
}
requestAnimationFrame(onFrame);

// Timer heartbeat: a second jank signal that does not depend on rAF (rAF can be throttled in frames).
let lastTick = now();
(function tick() {
  const t = now(), gap = t - lastTick;
  lastTick = t; S.timerTicks++;
  if (gap > 35) S.timerGaps.push({ t, gap });
  setTimeout(tick, 10);
})();

const median = (a) => { if (!a.length) return null; const s = [...a].sort((x, y) => x - y); return s[s.length >> 1]; };
const r2 = (x) => (x == null ? null : Math.round(x * 1000) / 1000);
// Metrics for criteria 1 and 11 (and S10). `since`: only events after this performance.now() time.
C.metrics = ({ since = 0, detail = false } = {}) => {
  const shifts = S.shifts.filter((s) => s.t >= since);
  const gaps = S.frameGaps.filter((g) => g.t >= since);
  const tgaps = S.timerGaps.filter((g) => g.t >= since);
  const nlsAll = S.native.ls.filter((s) => s.t >= since), nls = nlsAll.filter((s) => !s.afterResize);
  const ltAll = S.native.longtask.filter((x) => x.t >= since), lt = ltAll.filter((x) => x.self);
  const loaf = S.native.loaf.filter((x) => x.t >= since);
  const m = {
    ls: {
      approx: r2(H.sessionMax(shifts)), approxShifts: shifts.length,
      native: S.native.supported["layout-shift"] ? r2(H.sessionMax(nls)) : null, nativeEntries: nls.length,
      nativeAfterResize: S.native.supported["layout-shift"] ? r2(H.sessionMax(nlsAll.filter((s) => s.afterResize))) : null,
      error: S.lsError,
    },
    jank: {
      frames: S.frames, medianInterval: r2(median(S.intervals)),
      maxGap: r2(Math.max(0, ...gaps.map((g) => g.gap))), gapsOver50: gaps.filter((g) => g.gap > 50).length,
      tbtApprox: r2(gaps.reduce((a, g) => a + Math.max(0, g.gap - 50), 0)),
      timerMaxGap: r2(Math.max(0, ...tgaps.map((g) => g.gap))), timerTicks: S.timerTicks,
      longtaskSupported: !!S.native.supported.longtask, loafSupported: !!S.native.supported["long-animation-frame"],
      longtaskMax: S.native.supported.longtask ? r2(Math.max(0, ...lt.map((x) => x.d))) : null,
      longtaskOtherMax: S.native.supported.longtask ? r2(Math.max(0, ...ltAll.filter((x) => !x.self).map((x) => x.d))) : null,
      loafMax: S.native.supported["long-animation-frame"] ? r2(Math.max(0, ...loaf.map((x) => x.d))) : null,
      loafBlockingMax: S.native.supported["long-animation-frame"] ? r2(Math.max(0, ...loaf.map((x) => x.b))) : null,
      tbtNative: S.native.supported.longtask ? r2(lt.reduce((a, x) => a + Math.max(0, x.d - 50), 0)) : null,
    },
    fcp: r2(S.native.fcp), visibility: document.visibilityState,
    resizes: S.resizes.slice(0, 8).map((r) => `${Math.round(r.t)}:${r.w}x${r.h}`),
  };
  if (detail) {
    m.ls.shiftList = shifts.map((s) => ({ t: Math.round(s.t), v: r2(s.v), impact: s.impact, dist: s.dist, moved: s.moved }));
    m.ls.nativeList = nls.map((s) => ({ t: Math.round(s.t), v: r2(s.v) }));
    m.jank.gapList = gaps.map((g) => ({ t: Math.round(g.t), gap: r2(g.gap) }));
    m.jank.timerGapList = tgaps.map((g) => ({ t: Math.round(g.t), gap: r2(g.gap) }));
    m.jank.longtaskList = lt.map((x) => ({ t: Math.round(x.t), d: r2(x.d) }));
    m.jank.loafList = loaf.map((x) => ({ t: Math.round(x.t), d: r2(x.d), b: r2(x.b) }));
  }
  return m;
};

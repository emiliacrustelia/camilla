// S11 layout-shift probe, injected with Playwright's addInitScript before any page script.
// (1) Native CLS: PerformanceObserver "layout-shift" entries (Layout Instability API), where the
//     engine supports it. (2) Approximate CLS for every engine: each animation frame, record the
//     start position of every block in <article>, every .math element and every text node; when
//     one moves by 3 CSS px or more between frames (Chromium's movement threshold), add
//     impact fraction x distance fraction, as the Layout Instability spec defines a shift score.
(() => {
  const S = (window.__s11 = { native: [], nativeSupported: false, approx: 0, approxFrames: [], fcp: null, frames: 0 });
  try {
    S.nativeSupported = PerformanceObserver.supportedEntryTypes.includes("layout-shift");
    if (S.nativeSupported)
      new PerformanceObserver((l) => { for (const e of l.getEntries()) if (!e.hadRecentInput) S.native.push({ value: e.value, t: e.startTime }); }).observe({ type: "layout-shift", buffered: true });
  } catch {}
  try { new PerformanceObserver((l) => { for (const e of l.getEntries()) if (e.name === "first-contentful-paint") S.fcp = e.startTime; }).observe({ type: "paint", buffered: true }); } catch {}

  const nodes = () => {
    const art = document.querySelector("article");
    if (!art) return [];
    const list = [...art.children, ...art.querySelectorAll(".math")];
    const w = document.createTreeWalker(art, NodeFilter.SHOW_TEXT);
    for (let n = w.nextNode(); n; n = w.nextNode()) if (n.data.trim() && !n.parentElement.closest(".katex, .math")) list.push(n);
    return list;
  };
  const rectOf = (n) => {
    if (n.nodeType === 3) { const r = document.createRange(); r.selectNodeContents(n); return r.getBoundingClientRect(); }
    return n.getBoundingClientRect();
  };
  let prev = new Map();
  const CELL = 4;
  function frame() {
    S.frames++;
    const vw = innerWidth, vh = innerHeight;
    const cur = new Map();
    for (const n of nodes()) { const r = rectOf(n); if (r.width || r.height) cur.set(n, { x: r.left, y: r.top, w: r.width, h: r.height }); }
    let maxDist = 0;
    const cols = Math.ceil(vw / CELL), rows = Math.ceil(vh / CELL);
    let grid = null, moved = 0;
    for (const [n, c] of cur) {
      const p = prev.get(n);
      if (!p) continue;
      const dx = c.x - p.x, dy = c.y - p.y;
      if (Math.abs(dx) < 3 && Math.abs(dy) < 3) continue;
      const inView = (r) => r.x < vw && r.y < vh && r.x + r.w > 0 && r.y + r.h > 0;
      if (!inView(p) && !inView(c)) continue;
      moved++;
      maxDist = Math.max(maxDist, Math.abs(dx), Math.abs(dy));
      grid ||= new Uint8Array(cols * rows);
      for (const r of [p, c]) {
        const x0 = Math.max(0, Math.floor(r.x / CELL)), x1 = Math.min(cols, Math.ceil((r.x + r.w) / CELL));
        const y0 = Math.max(0, Math.floor(r.y / CELL)), y1 = Math.min(rows, Math.ceil((r.y + r.h) / CELL));
        for (let y = y0; y < y1; y++) for (let x = x0; x < x1; x++) grid[y * cols + x] = 1;
      }
    }
    if (grid) {
      let cells = 0; for (const g of grid) cells += g;
      const impact = Math.min(1, (cells * CELL * CELL) / (vw * vh));
      const score = impact * (maxDist / Math.max(vw, vh));
      S.approx += score;
      S.approxFrames.push({ t: performance.now(), moved, impact: +impact.toFixed(4), dist: Math.round(maxDist), score: +score.toFixed(4) });
    }
    prev = cur;
    requestAnimationFrame(frame);
  }
  requestAnimationFrame(frame);
})();

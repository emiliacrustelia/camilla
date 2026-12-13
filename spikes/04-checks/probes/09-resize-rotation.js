// DEC-12 #9 resize-rotation (02 §4.3): after swapping width and height (CI: viewport swap; local:
// "width swap" of the frame, 01 §7.6) and after swapping back, re-run 1, 3 and 4. Reports what is new
// compared with the initial run (same check and selector), so failures already reported as 3 or 4 are
// not double-counted. The swap itself is done by the runner between phases.
register("resize-rotation", 9, async (ctx) => {
  const out = [];
  for (const id of ["overlap", "horizontal-overflow"]) {
    for (const f of (await C.probes[id].fn(ctx)) || []) {
      if (ctx.initialKeys.has(id + "|" + f.selector)) continue;
      out.push({ selector: f.selector, rect: f.rect, signal: `${ctx.phase}:${id}`,
        message: `after ${ctx.phase === "swapped" ? "swap" : "swap and back"} to ${innerWidth}x${innerHeight}: ${id}: ${f.message}` });
    }
  }
  // Re-run 1: layout shift after the first swap (native in Chromium, approx elsewhere).
  const m = C.metrics({ since: ctx.swapStartedAt });
  const v = m.ls.native ?? m.ls.approx;
  const limit = m.ls.native != null ? ctx.options.lsThreshold : ctx.options.lsApproxThreshold;
  if (ctx.phase === "restored" && v > limit)
    out.push({ selector: "html", signal: `${ctx.phase}:layout-shift`, advisory: true, message: `CLS ${v.toFixed(3)} after the swaps > ${limit}` });
  return out;
});

// DEC-12 #1 layout-shift (02 §4.3): CLS <= 0.1 over load, scroll and resize. Advisory locally (01 §7.6).
// Chromium: Layout Instability session windows (native). Firefox/WebKit: the rAF approximation from
// 00-runtime.js, labelled "approx." (S10: within -0.002..+0.032 of Chromium's value on the calibration pages).
// Local pre-flight in Chromium: hidden frames running side by side get occasional spurious native entries
// (S08: 1 in 56 frames at concurrency 3, none at 1; the approximation stays 0), so locally a native
// value counts only when the approximation agrees.
register("layout-shift", 1, (ctx) => {
  const m = C.metrics();
  const native = m.ls.native, approx = m.ls.approx;
  if (native != null && ctx.mode === "local") {
    if (native <= ctx.options.lsThreshold || approx <= ctx.options.lsApproxThreshold) return [];
    return [{ selector: "html", signal: "native+approx", message: `CLS ${native.toFixed(3)} (approx. ${approx.toFixed(3)}) > ${ctx.options.lsThreshold} (${m.ls.nativeEntries} shifts)` }];
  }
  const value = native ?? approx;
  const limit = native != null ? ctx.options.lsThreshold : ctx.options.lsApproxThreshold;
  if (value <= limit) return [];
  return [{ selector: "html", signal: native != null ? "native" : "approx",
    message: `CLS ${value.toFixed(3)}${native != null ? "" : " (approx.)"} > ${limit} (${native != null ? m.ls.nativeEntries : m.ls.approxShifts} shifts)` }];
}, { advisory: true });

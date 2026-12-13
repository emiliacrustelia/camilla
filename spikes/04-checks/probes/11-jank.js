// DEC-12 #11 jank (02 §4.3): main-thread tasks over 50 ms during load or scroll. Advisory locally
// (01 §7.6). Chromium: Long Tasks attributed to this frame (native). Firefox/WebKit: the 10 ms timer
// heartbeat from 00-runtime.js, labelled "approx." (spike addition, PROPOSAL). S10 calibration: the
// timer gap tracks Chromium's long task within +0..10 ms in all three engines and agrees with it on
// every rep at thresholds 49-60 ms; rAF gaps disagree more (Chromium rAF timestamps lag, WebKit throttles
// rAF in sandboxed frames, Firefox showed a 167 ms rAF gap on a quiet page). The rAF gap is reported
// in the message only. 60 ms keeps a margin over the largest timer gap seen on a quiet page (52 ms).
register("jank", 11, (ctx) => {
  const j = C.metrics().jank;
  if (j.longtaskSupported) {
    if (j.longtaskMax > ctx.options.jankMs)
      return [{ selector: "html", signal: "native", message: `long task ${j.longtaskMax.toFixed(0)} ms > ${ctx.options.jankMs} ms (LoAF max ${j.loafMax ?? "n/a"} ms)` }];
    return [];
  }
  if (j.timerMaxGap > ctx.options.jankApproxTimerMs)
    return [{ selector: "html", signal: "approx-timer", message: `timer gap ${j.timerMaxGap.toFixed(0)} ms > ${ctx.options.jankApproxTimerMs} ms (approx.; rAF gap ${j.maxGap.toFixed(0)} ms, median frame ${j.medianInterval} ms)` }];
  return [];
}, { advisory: true });

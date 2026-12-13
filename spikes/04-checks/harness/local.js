// S08 mode (a): the local pre-flight runner of 01 §7.6, as a plain page. For each fixture page and
// each P6 width (CSS width x height, no DPR or touch emulation) it creates a hidden
// <iframe sandbox="allow-scripts"> that loads the page from the injecting route (probe bundle first),
// hands the frame a MessagePort, runs the phases (initial, swapped, restored = DEC-12 #9's width swap)
// and POSTs everything to /results/s08-local-<name>.
// Query: name=<slug> (default from the user agent), route=inject|xo|fix (fix = experiment: crossorigin on
// scripts and the serving origin next to 'self' in the meta CSP), hide=covered|offscreen|visibility|opacity|clip|visible,
// concurrency=<n>, serial=<criterion,...> (run those pages alone; default layout-shift,jank),
// only=<substring>, presets=<name,...>, env=0 (skip the hidden-frame experiment).
(async () => {
  const q = new URLSearchParams(location.search);
  const statusEl = document.getElementById("status");
  const lines = [];
  const log = (s) => { lines.push(s); if (lines.length > 40) lines.splice(3, 1); statusEl.textContent = lines.join("\n"); };
  const setLast = (s) => { lines[lines.length - 1] = s; statusEl.textContent = lines.join("\n"); };
  window.__harness = { done: false, progress: "0/0" };
  const ROUTES = { inject: "/__spike/inject/site-fixture/", xo: "/__spike/inject-xo/site-fixture/", fix: "/__spike/inject-fix/site-fixture/" };
  const routeName = new URLSearchParams(location.search).get("route") || "inject";
  const INJECT = ROUTES[routeName] || ROUTES.inject;
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const withTimeout = (p, ms, what) => Promise.race([p, new Promise((_, rej) => setTimeout(() => rej(new Error(`timeout ${ms} ms: ${what}`)), ms))]);

  const ua = navigator.userAgent;
  const guess = () => {
    let m;
    if ((m = / Firefox\/(\d+)/.exec(ua))) return `firefox-${m[1]}`;
    if ((m = / Edg\/(\d+)/.exec(ua))) return `edge-${m[1]}`;
    if ((m = / Chrome\/(\d+)/.exec(ua))) return `chrome-${m[1]}`;
    if ((m = / Version\/([\d.]+).* Safari\//.exec(ua))) return `safari-${m[1].replace(/\./g, "_")}`;
    return "unknown";
  };
  const name = (q.get("name") || guess()).replace(/[^a-z0-9._-]/gi, "-").toLowerCase();
  const hide = q.get("hide") || "covered";
  const conc = Math.max(1, +(q.get("concurrency") || 3));
  // Frames share the harness's renderer, so one page's long task shows up as jank in the frames beside
  // it (S08). Pages of these criteria run afterwards, one at a time.
  const serial = (q.get("serial") ?? "layout-shift,jank").split(",").filter(Boolean);
  const only = q.get("only") || "";
  const manifest = await (await fetch("/__spike/manifest.json")).json();
  const presets = manifest.presets.filter((p) => !q.get("presets") || q.get("presets").split(",").includes(p.name));
  const pages = manifest.pages.filter((p) => p.page.includes(only));
  const visibility = [];
  document.addEventListener("visibilitychange", () => visibility.push({ t: Math.round(performance.now()), state: document.visibilityState }));

  function frameFor(page, w, h, cls, route = INJECT) {
    const f = document.createElement("iframe");
    // "unsandboxed" is a control for the experiment only (same origin, covered like the default).
    if (cls !== "unsandboxed") f.setAttribute("sandbox", "allow-scripts");
    f.className = cls === "unsandboxed" ? "covered" : cls;
    f.style.width = w + "px"; f.style.height = h + "px";
    f.src = route + page;
    return f;
  }
  // Hands the frame a MessagePort (01 §7.6, 04 M4: no "*" posts after the handshake) and returns call().
  async function connect(f) {
    const ch = new MessageChannel();
    const port = ch.port1;
    let seq = 0; const pending = new Map();
    let readyResolve; const ready = new Promise((r) => (readyResolve = r));
    port.onmessage = (e) => {
      const d = e.data || {};
      if (d.type === "ready") return readyResolve(d);
      const p = pending.get(d.id); if (!p) return;
      pending.delete(d.id);
      d.ok ? p.resolve(d.result) : p.reject(new Error(d.error));
    };
    // The frame's origin is opaque, so the one handshake message must use "*"; it carries only the port.
    f.contentWindow.postMessage({ type: "camilla-probe-init" }, "*", [ch.port2]);
    await withTimeout(ready, 5000, "probe ready");
    const call = (msg, ms = 20000) => withTimeout(new Promise((resolve, reject) => { const id = ++seq; pending.set(id, { resolve, reject }); port.postMessage({ ...msg, id }); }), ms, msg.cmd + " " + (msg.phase || ""));
    return { call, close: () => port.close() };
  }
  async function load(f) {
    const loaded = new Promise((r) => f.addEventListener("load", r, { once: true }));
    document.getElementById("stage").appendChild(f);
    await withTimeout(loaded, 15000, "frame load");
  }

  // ---- hidden-frame experiment: what each hiding method leaves alive, per engine
  const env = {};
  const METHODS = ["visible", "covered", "offscreen", "visibility", "opacity", "clip", "unsandboxed"];
  if (q.get("env") !== "0") {
    log(`hidden-frame experiment (${METHODS.join(", ")})`);
    for (const method of METHODS) {
      env[method] = {};
      for (const e of manifest.env) {
        const f = frameFor(e.page, 390, 844, method);
        try {
          await load(f);
          const c = await connect(f);
          env[method][e.page] = await c.call({ cmd: "env", sampleMs: 800 });
          c.close();
        } catch (err) { env[method][e.page] = { error: String(err.message || err) }; }
        f.remove();
      }
      const r = env[method]["env/plain/"] || {};
      if (method === "covered") {
        // Same frames with crossorigin="anonymous" added to scripts: are errors and rejections unmuted?
        for (const e of manifest.env) {
          const f = frameFor(e.page, 390, 844, "covered", "/__spike/inject-xo/site-fixture/");
          try { await load(f); const c = await connect(f); env["covered-xo"] = env["covered-xo"] || {}; env["covered-xo"][e.page] = await c.call({ cmd: "env", sampleMs: 800 }); c.close(); }
          catch (err) { (env["covered-xo"] = env["covered-xo"] || {})[e.page] = { error: String(err.message || err) }; }
          f.remove();
        }
      }
      log(`  ${method.padEnd(10)} rAF/s=${r.rafPerSec} timers/s=${r.timerPerSec} io=${JSON.stringify(r.io)} layout=${JSON.stringify(r.layout)} origin=${r.origin} frame=${r.medianFrameMs}ms`);
    }
  }

  // ---- main run
  const jobs = [];
  for (const p of pages) for (const pr of presets) jobs.push({ p, pr });
  const runs = new Array(jobs.length);
  let done = 0, next = 0;
  const t0 = performance.now();
  log(`running ${jobs.length} page x width jobs, hide=${hide}, concurrency=${conc}`);
  log("");
  async function runJob(i) {
    const { p, pr } = jobs[i];
    const f = frameFor(p.page, pr.width, pr.height, hide);
    const rec = { page: p.page, preset: pr.name, width: pr.width, height: pr.height };
    const t = performance.now();
    try {
      await load(f);
      const c = await connect(f);
      const base = { cmd: "run", mode: "local", preset: pr };
      rec.initial = await c.call({ ...base, phase: "initial" });
      await c.call({ cmd: "markSwap" });
      f.style.width = pr.height + "px"; f.style.height = pr.width + "px";
      rec.swapped = await c.call({ ...base, phase: "swapped", expect: { width: pr.height, height: pr.width } });
      f.style.width = pr.width + "px"; f.style.height = pr.height + "px";
      rec.restored = await c.call({ ...base, phase: "restored", expect: { width: pr.width, height: pr.height } });
      rec.metrics = await c.call({ cmd: "metrics" });
      c.close();
    } catch (err) { rec.error = String(err.message || err); }
    rec.ms = Math.round(performance.now() - t);
    f.remove();
    runs[i] = rec;
    done++;
    window.__harness.progress = `${done}/${jobs.length}`;
    setLast(`${done}/${jobs.length}  ${p.page} @ ${pr.name}${rec.error ? "  ERROR " + rec.error : ""}`);
  }
  const isSerial = (i) => serial.includes(jobs[i].p.criterion);
  const order = [...jobs.keys()].filter((i) => !isSerial(i));
  const later = [...jobs.keys()].filter(isSerial);
  await Promise.all(Array.from({ length: conc }, async () => { while (next < order.length) await runJob(order[next++]); }));
  for (const i of later) await runJob(i);

  const result = {
    kind: "s08-local", name, ua, hide, route: routeName, concurrency: conc, serial, startedAt: new Date(Date.now() - (performance.now() - t0)).toISOString(),
    durationMs: Math.round(performance.now() - t0), harness: { innerWidth, innerHeight, dpr: devicePixelRatio, visibility },
    env, runs,
  };
  const res = await fetch(`/results/s08-local-${name}`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(result) });
  const ok = res.ok ? (await res.json()).file : `POST failed: ${res.status}`;
  log(`done in ${(result.durationMs / 1000).toFixed(0)} s: ${ok}`);
  window.__harness = { done: true, file: ok, progress: `${done}/${jobs.length}`, errors: runs.filter((r) => r.error).length };
})().catch((e) => { document.getElementById("status").textContent += "\nFAILED: " + (e.stack || e); window.__harness = { done: true, failed: String(e) }; });

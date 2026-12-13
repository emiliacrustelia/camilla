// Phase 04 spike server (S08, S10, S17). Loopback only (127.0.0.1).
//
// Pages-style static routes (02 §4.2 "Static server"):
//   GET /site-fixture/<path>   fixtures/site/<path>; "dir/" -> index.html, "dir" -> 301 "dir/",
//                              misses -> 404.html with status 404. Like GitHub Pages it sends
//                              Access-Control-Allow-Origin: * and Cache-Control: max-age=600, and
//                              no other security headers.
//   A second listener on PORT+1 serves the same tree as "another origin" (off-origin fixtures).
//
// Spike-only routes:
//   GET  /__spike/inject/site-fixture/<path>  same tree, but HTML gets the probe bundle injected as
//                                              the first <script> in <head> (01 §7.6). no-store.
//   GET  /__spike/inject-xo/site-fixture/<path> the same, plus crossorigin="anonymous" on <script src> (experiment)
//   GET  /__spike/inject-fix/site-fixture/<path> xo, plus the serving origin added next to 'self' in the meta CSP
//   GET  /__spike/harness/                     mode (a) harness page (hidden sandboxed frames).
//   GET  /__spike/manifest.json                fixtures/manifest.json
//   GET  /__spike/probe-bundle.js              the probe bundle
//   POST /results/<name>                       writes the posted JSON to out/<name>.json
//   ?delay=<ms> on any fixture file delays the response (calibration pages only).
//
// HTML and CSS have "__OFF_ORIGIN__" replaced by the second listener's origin.
// Usage: node serve.mjs   (PORT env, default 4173)
import { createServer } from "node:http";
import { readFile, stat, writeFile, mkdir } from "node:fs/promises";
import { dirname, join, resolve, sep, extname } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { buildBundle } from "./build/bundle.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SITE = join(here, "fixtures/site");
const OUT = join(here, "out");
const PREFIX = "/site-fixture";
const INJECT = "/__spike/inject" + PREFIX;
const INJECT_XO = "/__spike/inject-xo" + PREFIX; // experiment: also adds crossorigin="anonymous" to <script src>
const INJECT_FIX = "/__spike/inject-fix" + PREFIX; // experiment: xo, plus the serving origin next to 'self' in the meta CSP
const MIME = {
  ".html": "text/html; charset=utf-8", ".css": "text/css; charset=utf-8", ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8", ".json": "application/json; charset=utf-8", ".png": "image/png",
  ".svg": "image/svg+xml", ".woff2": "font/woff2", ".txt": "text/plain; charset=utf-8", ".ico": "image/x-icon",
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// Resolves a URL path below root; null if it escapes root.
function safeJoin(root, rel) {
  let dec;
  try { dec = decodeURIComponent(rel); } catch { return null; }
  if (dec.includes("\0")) return null;
  const p = resolve(root, "." + (dec.startsWith("/") ? dec : "/" + dec));
  return p === root || p.startsWith(root + sep) ? p : null;
}

async function fileAt(p) {
  try { const s = await stat(p); return s; } catch { return null; }
}

export async function startServer({ port = +(process.env.PORT || 4173), quiet = false } = {}) {
  const bundle = await buildBundle();
  let offOrigin = "";
  const subst = (buf, type) => (type.startsWith("text/html") || type.startsWith("text/css")
    ? Buffer.from(buf.toString("utf8").replaceAll("__OFF_ORIGIN__", offOrigin)) : buf);
  // Experiment (S08): mark every external script CORS so the opaque-origin frame sees unmuted errors.
  const addCrossorigin = (html) => html.replace(/<script(?![^>]*\bcrossorigin\b)([^>]*\ssrc=)/gi, '<script crossorigin="anonymous"$1');
  // Experiment (S08): WebKit doesn't match 'self' for fetch (connect-src) from an opaque origin, so name
  // the serving origin explicitly in the page's meta CSP. Only in the pre-flight route; the published
  // page is unchanged.
  const widenCsp = (html, origin) => html.replace(/(<meta[^>]+http-equiv=["']?Content-Security-Policy["']?[^>]+content=")([^"]*)(")/i,
    (_, a, csp, b) => a + csp.replaceAll("'self'", `'self' ${origin}`) + b);
  const inject = (html) => {
    const tag = `<script>${bundle}\n</script>`;
    const m = /<head(\s[^>]*)?>/i.exec(html);
    return m ? html.slice(0, m.index + m[0].length) + tag + html.slice(m.index + m[0].length) : tag + html;
  };

  // Serves the fixture tree under `prefix` the way Pages does.
  async function serveSite(req, res, url, prefix, { injectHtml, xo = false, fix = false }) {
    const rel = url.pathname.slice(prefix.length);
    if (rel === "") { res.writeHead(301, { Location: prefix + "/" + url.search }); return res.end(); }
    const p = safeJoin(SITE, rel);
    const headers = { "Access-Control-Allow-Origin": "*", "Cache-Control": injectHtml ? "no-store" : "max-age=600" };
    let s = p && (await fileAt(p));
    let file = p, status = 200;
    if (s && s.isDirectory()) {
      if (!rel.endsWith("/")) { res.writeHead(301, { ...headers, Location: url.pathname + "/" + url.search }); return res.end(); }
      file = join(p, "index.html");
      s = await fileAt(file);
    }
    if (!s || !s.isFile()) { file = join(SITE, "404.html"); status = 404; }
    const delay = Math.min(10_000, +(url.searchParams.get("delay") || 0));
    if (delay > 0) { await sleep(delay); headers["Cache-Control"] = "no-store"; }
    const type = MIME[extname(file)] || "application/octet-stream";
    let body = subst(await readFile(file), type);
    if (injectHtml && type.startsWith("text/html")) {
      let html = body.toString("utf8");
      if (xo || fix) html = addCrossorigin(html);
      if (fix) html = widenCsp(html, `http://${req.headers.host}`);
      body = Buffer.from(inject(html));
    }
    res.writeHead(status, { ...headers, "Content-Type": type, "Content-Length": body.length });
    res.end(req.method === "HEAD" ? undefined : body);
  }

  async function handle(req, res) {
    const url = new URL(req.url, "http://127.0.0.1");
    const p = url.pathname;
    if (req.method === "POST" && p.startsWith("/results/")) {
      const name = p.slice("/results/".length);
      if (!/^[a-z0-9][a-z0-9._-]{0,80}$/i.test(name)) { res.writeHead(400); return res.end("bad name"); }
      const chunks = []; let n = 0;
      for await (const c of req) { n += c.length; if (n > 64 * 1024 * 1024) { res.writeHead(413); return res.end(); } chunks.push(c); }
      let json;
      try { json = JSON.parse(Buffer.concat(chunks).toString("utf8")); } catch { res.writeHead(400); return res.end("bad json"); }
      await mkdir(OUT, { recursive: true });
      const file = join(OUT, `${name}.json`);
      await writeFile(file, JSON.stringify(json, null, 1) + "\n");
      if (!quiet) console.log(`results: wrote ${file}`);
      res.writeHead(200, { "Content-Type": "application/json" });
      return res.end(JSON.stringify({ ok: true, file: `out/${name}.json` }));
    }
    if (req.method !== "GET" && req.method !== "HEAD") { res.writeHead(405); return res.end(); }
    if (p === INJECT || p.startsWith(INJECT + "/")) return serveSite(req, res, url, INJECT, { injectHtml: true });
    if (p === INJECT_XO || p.startsWith(INJECT_XO + "/")) return serveSite(req, res, url, INJECT_XO, { injectHtml: true, xo: true });
    if (p === INJECT_FIX || p.startsWith(INJECT_FIX + "/")) return serveSite(req, res, url, INJECT_FIX, { injectHtml: true, fix: true });
    if (p === PREFIX || p.startsWith(PREFIX + "/")) return serveSite(req, res, url, PREFIX, { injectHtml: false });
    if (p === "/__spike/harness" ) { res.writeHead(301, { Location: "/__spike/harness/" + url.search }); return res.end(); }
    const fixed = {
      "/__spike/harness/": [join(here, "harness/local.html"), MIME[".html"]],
      "/__spike/harness/local.js": [join(here, "harness/local.js"), MIME[".js"]],
      "/__spike/manifest.json": [join(here, "fixtures/manifest.json"), MIME[".json"]],
    };
    if (fixed[p]) {
      const body = await readFile(fixed[p][0]);
      res.writeHead(200, { "Content-Type": fixed[p][1], "Cache-Control": "no-store" });
      return res.end(body);
    }
    if (p === "/__spike/probe-bundle.js") {
      res.writeHead(200, { "Content-Type": MIME[".js"], "Cache-Control": "no-store" });
      return res.end(bundle);
    }
    if (p === "/") {
      res.writeHead(200, { "Content-Type": MIME[".html"] });
      return res.end(`<!doctype html><meta charset=utf-8><title>04-checks</title><p><a href="/__spike/harness/">Mode (a) harness</a> · <a href="${PREFIX}/">Fixture site</a>`);
    }
    res.writeHead(404, { "Content-Type": "text/plain" }); res.end("not found");
  }

  const wrap = (fn) => (req, res) => fn(req, res).catch((e) => { console.error(e); if (!res.headersSent) res.writeHead(500); res.end(); });
  const listen = (srv, prt) => new Promise((ok, fail) => { srv.once("error", fail); srv.listen(prt, "127.0.0.1", () => ok(srv.address().port)); });

  const main = createServer(wrap(handle));
  const other = createServer(wrap(async (req, res) => {
    const url = new URL(req.url, "http://127.0.0.1");
    if (url.pathname.startsWith(PREFIX)) return serveSite(req, res, url, PREFIX, { injectHtml: false });
    res.writeHead(404); res.end();
  }));
  let mainPort;
  try { mainPort = await listen(main, port); await listen(other, mainPort + 1); }
  catch (e) {
    if (e.code !== "EADDRINUSE" || process.env.PORT) throw e;
    // Default port busy (e.g. `pnpm serve` running): fall back to ephemeral ports.
    await Promise.all([main, other].map((s) => new Promise((r) => (s.listening ? s.close(() => r()) : r()))));
    mainPort = await listen(main, 0);
    await listen(other, 0);
  }
  const otherPort = other.address().port;
  offOrigin = `http://127.0.0.1:${otherPort}`;
  const origin = `http://127.0.0.1:${mainPort}`;
  const info = { origin, offOrigin, site: `${origin}${PREFIX}/`, harness: `${origin}/__spike/harness/`, bundle };
  if (!quiet) {
    console.log(`fixture site:      ${info.site}`);
    console.log(`off-origin copy:   ${offOrigin}${PREFIX}/`);
    console.log(`mode (a) harness:  ${info.harness}`);
  }
  return { ...info, close: () => Promise.all([new Promise((r) => main.close(r)), new Promise((r) => other.close(r))]) };
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const s = await startServer();
  console.log("Open the harness URL in a browser to run mode (a); results land in out/. Ctrl-C to stop.");
  process.on("SIGINT", () => s.close().then(() => process.exit(0)));
}

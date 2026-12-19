// Starts a `camilla` built with the `dev-pages` feature on a throwaway data
// folder (CLAUDE.md: never the real one), opens a session in the page and
// sets up a site: the `basic` site fixture with `t.page` installed through
// the API, plus what a test adds (phase 15 task 10, decision G).
//
// Environment: `CAMILLA_BIN`, the binary; `CAMILLA_REPO`, the repository
// root (for `tests/sites/` and `target/test-modules/packages/`).

import { type ChildProcess, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { cp, mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { type Page, expect } from "@playwright/test";

const BIN = process.env["CAMILLA_BIN"] ?? "";
const REPO = process.env["CAMILLA_REPO"] ?? "";

export interface Camilla {
  /** `http://127.0.0.1:<port>`. */
  readonly origin: string;
  /** The one-time boot URL. */
  readonly bootUrl: string;
  readonly data: string;
  /** Writes a file into the workspace, as an outside edit. */
  write(path: string, bytes: string | Uint8Array): Promise<void>;
  stop(): Promise<void>;
}

function waitForLine(child: ChildProcess, re: RegExp, ms: number): Promise<RegExpExecArray> {
  return new Promise((resolve, reject) => {
    let buf = "";
    const timer = setTimeout(() => {
      reject(new Error(`camilla didn't print ${String(re)} in ${String(ms)} ms:\n${buf}`));
    }, ms);
    const on = (chunk: { toString(encoding: "utf8"): string }): void => {
      buf += chunk.toString("utf8");
      const m = re.exec(buf);
      if (m !== null) {
        clearTimeout(timer);
        child.stdout?.off("data", on);
        resolve(m);
      }
    };
    child.stdout?.on("data", on);
    child.once("exit", (code) => {
      clearTimeout(timer);
      reject(new Error(`camilla exited (${String(code)}):\n${buf}`));
    });
  });
}

export async function startCamilla(): Promise<Camilla> {
  if (BIN === "" || REPO === "") {
    throw new Error("set CAMILLA_BIN and CAMILLA_REPO");
  }
  const data = await mkdtemp(join(tmpdir(), "camilla-e2e-"));
  const child = spawn(BIN, ["open", "--no-browser"], {
    env: { ...process.env, CAMILLA_DATA_DIR: data },
    stdio: ["ignore", "pipe", "inherit"],
  });
  const m = await waitForLine(child, /open this file in your browser: (.+)\n/u, 30_000);
  const file = m[1] ?? "";
  const html = await readFile(file, "utf8");
  const url = /url=(http:\/\/127\.0\.0\.1:\d+\/boot#t=[0-9a-f]{64})"/u.exec(html)?.[1];
  if (url === undefined) {
    throw new Error("the boot file has no boot URL");
  }
  return {
    origin: new URL(url).origin,
    bootUrl: url,
    data,
    async write(path, bytes) {
      const p = join(data, "workspace", path);
      await mkdir(join(p, ".."), { recursive: true });
      await writeFile(p, bytes);
    },
    async stop() {
      child.kill("SIGTERM");
      await new Promise((r) => child.once("exit", r));
      await rm(data, { recursive: true, force: true });
    },
  };
}

/** Swaps the boot token for a session in `page` (the token lands in its
 *  sessionStorage, as in the editor). */
export async function boot(page: Page, c: Camilla): Promise<void> {
  await page.goto(c.bootUrl);
  await page.waitForURL(`${c.origin}/`);
}

/** Calls the API from the page, with the session. */
export async function api(page: Page, method: string, path: string, body?: { b64: string }): Promise<number> {
  return page.evaluate(
    async ([m, p, b]) => {
      const headers: Record<string, string> = {
        "X-Camilla-Token": sessionStorage.getItem("camilla.session") ?? "",
      };
      let payload: BodyInit | undefined;
      if (b !== undefined) {
        headers["Content-Type"] = "application/octet-stream";
        payload = Uint8Array.from(atob(b.b64), (ch) => ch.charCodeAt(0));
      }
      const r = await fetch(`/api/v1${p}`, { method: m, headers, body: payload ?? null, credentials: "same-origin" });
      return r.status;
    },
    [method, path, body] as const,
  );
}

/** Installs test module packages (`cargo xtask test-modules`) and returns
 *  their lock lines. */
export async function install(page: Page, ids: readonly string[]): Promise<string> {
  let lock = "version = 1\n";
  for (const id of ids) {
    const bytes = await readFile(join(REPO, "target/test-modules/packages", id, "0.1.0/package.sitemod"));
    const status = await api(page, "POST", "/modules/install", { b64: bytes.toString("base64") });
    if (status !== 200) {
      throw new Error(`installing ${id} answered ${String(status)}`);
    }
    const sha256 = createHash("sha256").update(bytes).digest("hex");
    lock += `\n[[module]]\nid = "${id}"\nversion = "0.1.0"\nsha256 = "${sha256}"\nsource = "package"\n`;
  }
  return lock;
}

/** The number of entry files (`.md` outside `_site/`) under `dir`. */
async function entryFiles(dir: string): Promise<number> {
  const files = await readdir(dir, { recursive: true });
  return files.filter((f) => f.endsWith(".md") && !f.split(/[\\/]/u).includes("_site")).length;
}

/** How many entries the editor lists with an id, asked from the page. */
function listed(page: Page): Promise<number> {
  return page.evaluate(async () => {
    const r = await fetch("/api/v1/entries", {
      headers: { "X-Camilla-Token": sessionStorage.getItem("camilla.session") ?? "" },
      credentials: "same-origin",
      cache: "no-store",
    });
    if (!r.ok) {
      return -1;
    }
    const list = (await r.json()) as { id: string | null }[];
    return list.filter((e) => e.id !== null).length;
  });
}

/** The `basic` site with `modules` installed and locked, then any extra
 *  files; resolves once the editor lists every entry with its id. */
export async function site(
  page: Page,
  c: Camilla,
  modules: readonly string[],
  extra: Record<string, string | Uint8Array> = {},
): Promise<void> {
  const lock = await install(page, modules);
  await cp(join(REPO, "tests/sites/basic/_source"), join(c.data, "workspace/_source"), { recursive: true });
  await c.write("_source/_site/modules.lock", lock);
  for (const [path, bytes] of Object.entries(extra)) {
    await c.write(path, bytes);
  }
  // The watcher picks the files up; wait until every entry is listed with
  // its id. This polls from here: Playwright's `waitForFunction` doesn't
  // await a promise its predicate returns, and a promise is truthy, so an
  // async predicate passes at once (the first `preview-e2e` run, PR 51).
  const extraEntries = Object.keys(extra).filter(
    (p) => p.startsWith("_source/") && !p.startsWith("_source/_site/") && p.endsWith(".md"),
  ).length;
  const want = (await entryFiles(join(REPO, "tests/sites/basic/_source"))) + extraEntries;
  await expect
    .poll(() => listed(page), {
      message: `the editor lists the site's ${String(want)} entries`,
      timeout: 20_000,
      intervals: [250],
    })
    .toBe(want);
}

/** Opens the dev page and waits until it is ready. */
export async function devPage(page: Page, c: Camilla): Promise<void> {
  await page.goto(`${c.origin}/ui/dev/preview/`);
  await page.waitForFunction(() => {
    const d = (globalThis as { previewDev?: { status: string } }).previewDev;
    return d?.status === "ready" || d?.status === "error";
  });
  const status = await page.evaluate(() => (globalThis as unknown as { previewDev: { status: string } }).previewDev.status);
  if (status !== "ready") {
    throw new Error(`the dev page failed: ${await page.locator("#status").textContent() ?? ""}`);
  }
  // The page reads the entry list once, at load.
  if ((await page.locator("#entry option").count()) === 0) {
    throw new Error("the dev page lists no entries: it loaded before the editor had read the site");
  }
}

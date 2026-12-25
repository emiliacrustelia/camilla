// The preview end to end, in Chromium, Firefox and WebKit (phase 15 tasks
// 6, 8, 10; 01 §7.1–§7.4; E5; 04 M4, T3.1, T3.2, T3.6).

import { createHash } from "node:crypto";

import { type Page, expect, test } from "@playwright/test";

import { HELLO } from "../../src/frame-protocol";
import { type Camilla, boot, devPage, site, startCamilla } from "./camilla";

interface Dev {
  status: string;
  prefix: string;
  results: { ok: boolean; id: string; diagnostics: { code: string; origin: string; message: string }[] }[];
  shown: number;
  latencies: number[];
  focus: string[];
  navigate: string[];
  links: string[];
  problems: { kind?: string }[];
}

const dev = (page: Page): Promise<Dev> =>
  page.evaluate(() => (globalThis as unknown as { previewDev: Dev }).previewDev);

/** An SVG whose script would retitle the page if it ran. */
const SVG = `<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
<script>document.title = "svg-script-ran"; fetch("/api/v1/status");</script>
<rect width="10" height="10"/></svg>`;

const ON_MARGINS = "_source/blog/on-margins.md";

/** An entry for `module`, with the `title` and `body` parts every entry
 *  needs: without them the envelope has errors, the entry has no header,
 *  and render-core can't find it by its ID (`E-SNAPSHOT`), in the browser
 *  as in wasmtime. */
const entry = (id: string, module: string): string =>
  `+++\nid = "${id}"\nmodule = "${module}"\n+++\n::: title\n${id}\n:::\n::: body\n${id}\n:::\n`;

// These tests start a Linux camilla on loopback, in the container, so they
// run only when `cargo xtask ui e2e --camilla <path>` gives one (CI's
// preview-e2e job does); without it, the server-free tests still run.
test.skip(
  (process.env["CAMILLA_BIN"] ?? "") === "",
  "needs a Linux camilla built with dev-pages: cargo xtask ui e2e --camilla <path>",
);

let c: Camilla;

test.beforeEach(async ({ page }) => {
  c = await startCamilla();
  await boot(page, c);
  await site(page, c, ["t.page", "t.loop", "t.alloc"], {
    "_source/img/evil.svg": SVG,
    "_source/loop.md": entry("loop", "t.loop@0"),
    "_source/alloc.md": entry("alloc", "t.alloc@0"),
  });
  await devPage(page, c);
});

test.afterEach(async () => {
  await c.stop();
});

/** Selects an entry and waits for its own result: the first entry in the
 *  list renders when the page opens, and that result may land only now. */
async function choose(page: Page, path: string): Promise<void> {
  const before = (await dev(page)).results.length;
  const [id] = await page.locator("#entry").selectOption({ label: path });
  await page.waitForFunction(
    (w) =>
      (globalThis as unknown as { previewDev: Dev }).previewDev.results.slice(w.before).some((r) => r.id === w.id),
    { before, id },
  );
}

/** The frame on screen. */
const shown = (page: Page) => page.frameLocator("#frames iframe:not([hidden])");

test("a render round trip shows the entry in the sandboxed frame", async ({ page }) => {
  await choose(page, "blog/on-margins");
  await expect(shown(page).locator("h1")).toHaveText("On margins");
  const d = await dev(page);
  expect(d.results.at(-1)?.ok).toBe(true);
  // The frame is sandboxed with scripts only: its origin is opaque.
  const iframe = page.locator("#frames iframe:not([hidden])");
  await expect(iframe).toHaveAttribute("sandbox", "allow-scripts");
  const origin = await page
    .frames()
    .find((f) => f.url().includes("/frame.html"))
    ?.evaluate(() => self.origin);
  expect(origin).toBe("null");
});

test("e5: edits render in the browser without the server", async ({ page }) => {
  await choose(page, "blog/on-margins");
  await expect(shown(page).locator("h1")).toHaveText("On margins");
  const calls: string[] = [];
  const polls: string[] = [];
  page.on("request", (r) => {
    const u = new URL(r.url());
    // The feed's long poll runs all the time; it isn't caused by edits, but
    // edits mustn't make it poll more than its 25 s wait allows.
    if (u.pathname === "/api/v1/changes") {
      polls.push(u.searchParams.get("since") ?? "");
    } else if (u.pathname.startsWith("/api/")) {
      calls.push(`${r.method()} ${u.pathname}`);
    }
  });
  const source = page.locator("#source");
  for (const word of ["Edited", "again", "and again"]) {
    const before = (await dev(page)).latencies.length;
    // Type at the end of the body's last line, inside the part. The entry
    // ends with `:::` and a newline, so End would put the caret after
    // every part, and the envelope would have an error (no render).
    await source.evaluate((el) => {
      const t = el as HTMLTextAreaElement;
      const at = t.value.lastIndexOf("\n:::");
      if (at <= 0) {
        throw new Error("the entry has no closing ::: to type before");
      }
      t.focus();
      t.setSelectionRange(at, at);
    });
    await source.pressSequentially(` ${word}`);
    await page.waitForFunction(
      (n) => (globalThis as unknown as { previewDev: Dev }).previewDev.latencies.length > n,
      before,
    );
  }
  await expect(shown(page).locator("article")).toContainText("and again");
  expect(calls).toEqual([]);
  expect(polls.length).toBeLessThanOrEqual(1);
  const { latencies } = await dev(page);
  const measured = latencies.map((x) => x.toFixed(0)).join(", ");
  test.info().annotations.push({ type: "edit-to-render latency (ms)", description: measured });
  // The list reporter prints test output, not annotations: this line is
  // how CI's log carries the number the PR records (phase 15 acceptance).
  console.log(`E5 edit-to-render latency (ms) [${test.info().project.name}]: ${measured}`);
});

test("01 §7.4: the frame's images load from the prefix, through the page's <base>", async ({ page }) => {
  // Firefox and WebKit fetch an image as the frame adopts the page, so the
  // page's `<base>` must already be in place; before, they asked for
  // `/media/…` outside the prefix, and the frame CSP blocked it (04 M4).
  await choose(page, "blog/on-margins");
  await expect(shown(page).locator("h1")).toHaveText("On margins");
  const want = `${c.origin}${(await dev(page)).prefix}`;
  const imgs = await shown(page).locator("img").all();
  // The figure and the photo (media by hash) and the module's icon (a
  // module asset).
  expect(imgs.length).toBeGreaterThanOrEqual(3);
  for (const img of imgs) {
    await img.scrollIntoViewIfNeeded();
    const name = (await img.getAttribute("src")) ?? "";
    await expect
      .poll(
        () =>
          img.evaluate((i, w) => {
            const el = i as HTMLImageElement;
            // On a failure, the URL the browser used is in the message.
            const src = el.currentSrc.startsWith(w) ? "under the prefix" : el.currentSrc;
            return { src, loaded: el.complete && el.naturalWidth > 0 };
          }, want),
        { message: `the image ${name} loads from the prefix` },
      )
      .toEqual({ src: "under the prefix", loaded: true });
  }
  // Both kinds stay covered if the fixture changes: media by hash, and a
  // module's asset.
  const srcs = await shown(page)
    .locator("img")
    .evaluateAll((els) => els.map((e) => (e as HTMLImageElement).currentSrc));
  expect(srcs.filter((s) => s.startsWith(`${want}media/`)).length).toBeGreaterThanOrEqual(1);
  expect(srcs.filter((s) => s.startsWith(`${want}m/`)).length).toBeGreaterThanOrEqual(1);
});

test("m4: frame.html opened top-level is sandboxed and can't call the API", async ({ page }) => {
  const { prefix } = await dev(page);
  await page.goto(`${c.origin}${prefix}frame.html`);
  expect(await page.evaluate(() => self.origin)).toBe("null");
  const result = await page.evaluate(async () => {
    try {
      const r = await fetch("/api/v1/status", { credentials: "include" });
      return `status ${String(r.status)}`;
    } catch {
      return "refused";
    }
  });
  expect(result).toBe("refused");
});

test("m4: a /p/ SVG opened top-level runs no script", async ({ page }) => {
  const { prefix } = await dev(page);
  const sha = createHash("sha256").update(SVG).digest("hex");
  const res = await page.goto(`${c.origin}${prefix}media/${sha}`);
  expect(res?.status()).toBe(200);
  expect(res?.headers()["content-security-policy"]).toBe("sandbox");
  await page.waitForTimeout(500);
  expect(await page.title()).not.toBe("svg-script-ran");
});

test("m4: a frame that navigates is dropped, and nothing it sends arrives", async ({ page }) => {
  await choose(page, "blog/on-margins");
  await expect(shown(page).locator("h1")).toHaveText("On margins");
  const src = (await page.locator("#frames iframe:not([hidden])").getAttribute("src")) ?? "";
  const nonce = src.slice(src.indexOf("#") + 1);
  const frame = page.frames().find((f) => f.url().includes("/frame.html"));
  if (frame === undefined) {
    throw new Error("no preview frame");
  }
  // A second hello from the frame on screen, with its own nonce and a fresh
  // port, gets nothing: only a pending frame's first hello counts (T3.5).
  const answered = await frame.evaluate(
    async ([origin, n, hello]) => {
      const ch = new MessageChannel();
      let got = 0;
      ch.port1.onmessage = () => {
        got += 1;
      };
      window.parent.postMessage({ type: hello, nonce: n }, origin, [ch.port2]);
      ch.port1.postMessage({ type: "navigate", path: "forged/" });
      await new Promise((r) => setTimeout(r, 500));
      return got;
    },
    [c.origin, nonce, HELLO] as const,
  );
  expect(answered).toBe(0);
  const before = await dev(page);
  // A page script navigates the frame (its own link handling never does) to
  // the bootstrap page, whose frame.js says hello again with the old nonce.
  // The host drops the frame on its second `load` and ignores the hello.
  // The query makes it a new document: the frame's URL is already
  // `frame.html`, so a URL that differs only in its fragment would be a
  // same-document navigation, with no `load` and no frame.js run. The
  // capability route ignores the query.
  await frame
    .evaluate((url) => {
      location.href = url;
    }, `${c.origin}${before.prefix}frame.html?navigated#${nonce}`)
    .catch(() => undefined);
  await page.waitForFunction(
    (n) => (globalThis as unknown as { previewDev: Dev }).previewDev.problems.length > n,
    before.problems.length,
  );
  const after = await dev(page);
  expect(after.problems.at(-1)).toEqual({ kind: "navigated", recreated: true });
  // The page comes back in a fresh frame; the navigated one is gone.
  await expect(shown(page).locator("h1")).toHaveText("On margins");
  await expect(page.locator("#frames iframe")).toHaveCount(1);
  // Give a late hello from the navigated frame time to arrive: nothing it
  // sends is heard, and only the fresh frame was shown.
  await page.waitForTimeout(500);
  const later = await dev(page);
  expect(later.shown).toBe(before.shown + 1);
  expect(later.focus).toEqual(before.focus);
  expect(later.navigate).toEqual(before.navigate);
  expect(later.links).toEqual(before.links);
});

test("m4: links become host requests, and off-site ones are checked", async ({ page }) => {
  await choose(page, "blog/on-margins");
  const source = page.locator("#source");
  const text = await source.inputValue();
  await source.fill(
    text.replace(
      "Notes on margins",
      "[Home](../../) [Off](https://example.org/x) [Bad](javascript:alert(1)) Notes on margins",
    ),
  );
  await expect(shown(page).getByRole("link", { name: "Home" })).toBeVisible();
  const before = await dev(page);
  await shown(page).getByRole("link", { name: "Home" }).click();
  await shown(page).getByRole("link", { name: "Off" }).click();
  // The sanitizer drops a `javascript:` URL, so "Bad" has no href: it is
  // text, and a click on it asks for nothing.
  const bad = shown(page).locator("a", { hasText: "Bad" });
  await expect(bad).not.toHaveAttribute("href");
  await expect(shown(page).getByRole("link", { name: "Bad" })).toHaveCount(0);
  await bad.click();
  // Past the sanitizer, the frame itself stops any link that isn't
  // http(s): give the anchor a `javascript:` href inside the frame, click
  // it, and check that the frame's click handler cancelled it. A listener
  // added now runs after the frame's own.
  const title = await bad.evaluate(() => document.title);
  await bad.evaluate((a) => {
    a.setAttribute("href", "javascript:void(document.title='ran')");
    const w = window as unknown as { cancelled?: boolean };
    window.addEventListener(
      "click",
      (e) => {
        w.cancelled = e.defaultPrevented;
      },
      { once: true },
    );
  });
  await bad.click();
  expect(await bad.evaluate(() => (window as unknown as { cancelled?: boolean }).cancelled)).toBe(true);
  await page.waitForTimeout(300);
  expect(await bad.evaluate(() => document.title)).toBe(title);
  const after = await dev(page);
  expect(after.navigate.slice(before.navigate.length)).toEqual([""]);
  expect(after.links.slice(before.links.length)).toEqual(["https://example.org/x"]);
  expect(after.focus).toEqual(before.focus);
  // No navigation happened: the same frame is still on screen.
  expect(after.shown).toBe(before.shown);
  expect(after.problems).toEqual(before.problems);
});

test("click-to-edit: a click on a field asks the editor to focus it", async ({ page }) => {
  await choose(page, "blog/on-margins");
  const source = page.locator("#source");
  const text = await source.inputValue();
  await source.fill(text.replace("Notes on margins", '<span data-field="body">Field text</span> Notes on margins'));
  const field = shown(page).locator('[data-field="body"]');
  await expect(field).toBeVisible();
  await field.click();
  await page.waitForFunction(() => (globalThis as unknown as { previewDev: Dev }).previewDev.focus.length > 0);
  expect((await dev(page)).focus).toEqual(["body"]);
});

test("t3_6_runaway_render_respawns", async ({ page }) => {
  await choose(page, "loop");
  const r = (await dev(page)).results.at(-1);
  expect(r?.ok).toBe(false);
  expect(r?.diagnostics.map((d) => [d.code, d.origin])).toEqual([["E-BUDGET-DEADLINE", "host"]]);
  expect(r?.diagnostics[0]?.message).toContain("t.loop");
  // The worker came back: another entry still renders.
  await choose(page, "blog/on-margins");
  await expect(shown(page).locator("h1")).toHaveText("On margins");
});

test("t3_6_memory_over_budget", async ({ page }) => {
  await choose(page, "alloc");
  const r = (await dev(page)).results.at(-1);
  expect(r?.ok).toBe(false);
  expect(r?.diagnostics.map((d) => d.code)).toContain("E-BUDGET-MEMORY");
  await choose(page, "blog/on-margins");
  await expect(shown(page).locator("h1")).toHaveText("On margins");
});

test("01 §7.2: an outside edit reaches the preview through the feed", async ({ page }) => {
  await choose(page, "blog/on-margins");
  await expect(shown(page).locator("h1")).toHaveText("On margins");
  const text = await page.locator("#source").inputValue();
  await c.write(ON_MARGINS, text.replace("Notes on margins", "Changed outside"));
  await expect(shown(page).locator("article")).toContainText("Changed outside", { timeout: 10_000 });
});

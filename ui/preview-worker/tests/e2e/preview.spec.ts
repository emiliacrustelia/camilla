// The preview end to end, in Chromium, Firefox and WebKit (phase 15 tasks
// 6, 8, 10; 01 §7.1–§7.4; E5; 04 M4, T3.1, T3.2, T3.6).

import { createHash } from "node:crypto";

import { type Page, expect, test } from "@playwright/test";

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
    "_source/loop.md": '+++\nid = "loop"\nmodule = "t.loop@0"\n+++\n',
    "_source/alloc.md": '+++\nid = "alloc"\nmodule = "t.alloc@0"\n+++\n',
  });
  await devPage(page, c);
});

test.afterEach(async () => {
  await c.stop();
});

async function choose(page: Page, path: string): Promise<void> {
  const before = (await dev(page)).results.length;
  await page.locator("#entry").selectOption({ label: path });
  await page.waitForFunction((n) => (globalThis as unknown as { previewDev: Dev }).previewDev.results.length > n, before);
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
  page.on("request", (r) => {
    const u = new URL(r.url());
    // The feed's long poll runs all the time; it isn't caused by edits.
    if (u.pathname.startsWith("/api/") && u.pathname !== "/api/v1/changes") {
      calls.push(`${r.method()} ${u.pathname}`);
    }
  });
  const source = page.locator("#source");
  for (const word of ["Edited", "again", "and again"]) {
    const before = (await dev(page)).latencies.length;
    await source.press("End");
    await source.pressSequentially(` ${word}`);
    await page.waitForFunction(
      (n) => (globalThis as unknown as { previewDev: Dev }).previewDev.latencies.length > n,
      before,
    );
  }
  await expect(shown(page).locator("article")).toContainText("and again");
  expect(calls).toEqual([]);
  const { latencies } = await dev(page);
  test.info().annotations.push({
    type: "edit-to-render latency (ms)",
    description: latencies.map((x) => x.toFixed(0)).join(", "),
  });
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
  const before = await dev(page);
  // A page script navigating the frame (the frame's own link handling
  // never does): the host drops it on its second `load`.
  const frame = page.frames().find((f) => f.url().includes("/frame.html"));
  await frame?.evaluate(() => {
    location.href = "frame.html#00";
  });
  await page.waitForFunction(
    (n) => (globalThis as unknown as { previewDev: Dev }).previewDev.problems.length > n,
    before.problems.length,
  );
  const after = await dev(page);
  expect(after.problems.at(-1)).toEqual({ kind: "navigated", recreated: true });
  // The page comes back in a fresh frame; the navigated one is gone.
  await expect(shown(page).locator("h1")).toHaveText("On margins");
  await expect(page.locator("#frames iframe")).toHaveCount(1);
  // Whatever the gone frame might send never reaches the host.
  expect(after.focus).toEqual(before.focus);
  expect(after.navigate).toEqual(before.navigate);
  expect(after.links).toEqual(before.links);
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
  await shown(page).getByRole("link", { name: "Bad" }).click();
  await page.waitForTimeout(300);
  const after = await dev(page);
  expect(after.navigate.slice(before.navigate.length)).toEqual([""]);
  expect(after.links.slice(before.links.length)).toEqual(["https://example.org/x"]);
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

import { loadEnv } from "vite";
import { defineConfig } from "vitest/config";

// Three self-contained builds (phase 15; 01 §7.3, §7.4; decision G), one
// per `--mode`, because each is served on its own path and none may load a
// shared chunk:
//
// - `worker`: `src/worker.ts` → `preview.js`, a module worker served at
//   `/ui/worker/preview.js` under the worker CSP;
// - `frame`: `src/frame.ts` → `frame.js`, the frame's script served at
//   `/p/{cap}/frame.js` (a classic script: `frame.html` loads it with
//   `defer`);
// - `dev`: the test-only dev page, `dev/index.html` → `dev/`, served at
//   `/ui/dev/preview/` only by a `dev-pages` build.
//
// `pnpm run build` runs all three. Output goes to the target folder,
// never into ui/ (docs/dev/ui.md): the environment's `CAMILLA_UI_OUT`,
// which `cargo xtask ui build` sets from CARGO_TARGET_DIR
// (xtask/src/target_dir.rs), else `../../target/ui/preview-worker`.
// `camilla`'s build script embeds `preview.js`, `frame.js` and, with
// `dev-pages`, `dev/`.
const here = new URL(".", import.meta.url);

export default defineConfig(({ mode }) => {
  const set = loadEnv(mode, decodeURIComponent(here.pathname), "CAMILLA_UI_")["CAMILLA_UI_OUT"];
  const out = set ?? decodeURIComponent(new URL("../../target/ui/preview-worker", here).pathname);
  const common = {
    // No source maps or eval anywhere: the frame and the worker run under
    // CSPs without 'unsafe-eval'.
    sourcemap: false,
    minify: false,
    target: "es2024",
  } as const;
  if (mode === "frame") {
    return {
      build: {
        ...common,
        outDir: out,
        emptyOutDir: false,
        lib: { entry: "src/frame.ts", formats: ["iife"], name: "camillaFrame", fileName: () => "frame.js" },
      },
    };
  }
  if (mode === "dev") {
    return {
      root: "dev",
      base: "/ui/dev/preview/",
      // No inline script: the dev page runs under the UI CSP.
      build: { ...common, outDir: `${out}/dev`, emptyOutDir: true, modulePreload: { polyfill: false } },
    };
  }
  return {
    build: {
      ...common,
      outDir: out,
      // The worker build runs first and clears the folder (it is outside
      // this package, so Vite would otherwise leave old files).
      emptyOutDir: mode === "worker",
      lib: { entry: "src/worker.ts", formats: ["es"], fileName: () => "preview.js" },
    },
    test: {
      // Unit tests only; tests/e2e/ runs with `pnpm run test:e2e`.
      include: ["src/**/*.test.ts"],
      environment: "node",
    },
  };
});

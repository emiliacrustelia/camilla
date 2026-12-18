import { defineConfig } from "vitest/config";

// The worker bundle (01 §7.1; phase 15 task 1). The lead's worker entry
// replaces the placeholder entry in phase 15.
//
// Output goes to the target folder, never into ui/ (docs/dev/ui.md):
// `../../target/ui/preview-worker` from this folder. `cargo xtask ui build`
// passes `--outDir <target>/ui/preview-worker` instead, so the output
// follows CARGO_TARGET_DIR (xtask/src/target_dir.rs).
export default defineConfig({
  build: {
    outDir: "../../target/ui/preview-worker",
    // The out folder is outside this package, so Vite would leave old files.
    emptyOutDir: true,
    lib: {
      entry: "src/index.ts",
      formats: ["es"],
      fileName: "preview-worker",
    },
  },
  test: {
    // Unit tests only; the Playwright tests under tests/e2e/ run with
    // `pnpm --filter preview-worker test:e2e`.
    include: ["src/**/*.test.ts"],
  },
});

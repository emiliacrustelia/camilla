// S11 Vite config: loopback only, fixed port, two comparison pages. public/ (vendored KaTeX,
// corpora, layout-shift pages) is copied as is.
import { defineConfig } from "vite";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
export const PORT = 5311;
export default defineConfig({
  root: here,
  logLevel: "warn",
  server: { host: "127.0.0.1", port: PORT, strictPort: true },
  preview: { host: "127.0.0.1", port: PORT, strictPort: true },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    rollupOptions: { input: { tiptap: `${here}tiptap.html`, plain: `${here}plain.html` } },
  },
});

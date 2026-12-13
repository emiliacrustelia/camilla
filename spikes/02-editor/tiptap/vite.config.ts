// S03 spike page. Loopback only, fixed port, no network.
import { defineConfig } from "vite";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL(".", import.meta.url));
export default defineConfig({
  root,
  logLevel: "warn",
  server: { host: "127.0.0.1", port: 5303, strictPort: true, open: false,
    fs: { allow: [fileURLToPath(new URL("..", import.meta.url))] } },
  preview: { host: "127.0.0.1", port: 5303, strictPort: true },
});

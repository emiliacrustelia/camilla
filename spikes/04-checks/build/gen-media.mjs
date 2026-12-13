// Generates the fixture images (plain PNGs, no metadata) into fixtures/site/media/. Deterministic, so
// re-running it changes nothing. Node built-ins only (zlib).
import { deflateSync, crc32 } from "node:zlib";
import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const dir = join(dirname(fileURLToPath(import.meta.url)), "../fixtures/site/media");
mkdirSync(dir, { recursive: true });
const chunk = (type, data) => {
  const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
  const td = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4); crc.writeUInt32BE(crc32(td) >>> 0);
  return Buffer.concat([len, td, crc]);
};
function png(w, h, rgb) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0); ihdr.writeUInt32BE(h, 4); ihdr[8] = 8; ihdr[9] = 2; // 8-bit RGB
  const raw = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y++) {
    raw[y * (w * 3 + 1)] = 0;
    for (let x = 0; x < w; x++) { const [r, g, b] = rgb(x, y); const o = y * (w * 3 + 1) + 1 + x * 3; raw[o] = r; raw[o + 1] = g; raw[o + 2] = b; }
  }
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw, { level: 9 })), chunk("IEND", Buffer.alloc(0))]);
}
// A "photo" with horizontal bands and a diagonal, so distortion is visible in screenshots.
const photo = (w, h, hue) => png(w, h, (x, y) => {
  const band = Math.floor((y / h) * 6);
  const diag = Math.abs(x / w - y / h) < 0.01 ? 255 : 0;
  return [Math.min(255, 40 + band * 30 + diag), Math.min(255, hue + band * 10 + diag), Math.min(255, 200 - band * 20 + diag)];
});
const files = {
  "photo-3x2.png": photo(1200, 800, 90),
  "photo-4x3.png": photo(800, 600, 140),
  "square.png": photo(400, 400, 60),
  "icon.png": png(48, 48, (x, y) => ((x >> 3) + (y >> 3)) % 2 ? [30, 30, 30] : [230, 230, 230]),
};
for (const [name, buf] of Object.entries(files)) writeFileSync(join(dir, name), buf);
console.log(`fixtures/site/media: ${Object.entries(files).map(([n, b]) => `${n} ${b.length} B`).join(", ")}`);

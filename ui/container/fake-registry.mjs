// A minimal npm registry for container/check-m21.sh (04 M21; phase 15
// task 1). It serves the packages that a JSON file describes on
// 127.0.0.1, so the pnpm policy checks need no network and don't depend on
// what the real registry holds today. It uses Node's built-ins only.
//
// Usage: node fake-registry.mjs <packages.json> <port file>
//
// <packages.json> maps each package name to its versions, in publish
// order. Each version has `published` (an ISO time, or "now"), optional
// `provenance` (true: the version carries a provenance attestation) and
// optional `dependencies`, in which "{other-host}" becomes this server as
// http://localhost:<port>. The registry itself is http://127.0.0.1:<port>,
// and pnpm counts a tarball URL on the registry's own host as a registry
// package, so an exotic tarball URL needs the other host name. Each
// tarball holds only package/package.json. The port goes to <port file>
// once the server listens.

import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { gzipSync } from "node:zlib";

const [specFile, portFile] = process.argv.slice(2);
if (specFile === undefined || portFile === undefined) {
  console.error("usage: node fake-registry.mjs <packages.json> <port file>");
  process.exit(2);
}
const spec = JSON.parse(readFileSync(specFile, "utf8"));
const now = new Date().toISOString();

/** A byte-stable .tgz holding package/package.json (one ustar entry). */
function tarball(manifest) {
  const body = Buffer.from(`${JSON.stringify(manifest, null, 2)}\n`);
  const header = Buffer.alloc(512);
  const put = (text, at) => header.write(text, at, "ascii");
  put("package/package.json", 0);
  put("0000644\0", 100); // mode
  put("0000000\0", 108); // uid
  put("0000000\0", 116); // gid
  put(`${body.length.toString(8).padStart(11, "0")}\0`, 124); // size
  put("00000000000\0", 136); // mtime
  put("        ", 148); // checksum, counted as spaces
  put("0", 156); // a regular file
  put("ustar\0", 257);
  put("00", 263);
  let sum = 0;
  for (const byte of header) sum += byte;
  put(`${sum.toString(8).padStart(6, "0")}\0 `, 148);
  const padding = Buffer.alloc((512 - (body.length % 512)) % 512);
  return gzipSync(Buffer.concat([header, body, padding, Buffer.alloc(1024)]));
}

/** Path to response body, filled once the port is known. */
const files = new Map();

const server = createServer((request, response) => {
  const path = decodeURIComponent(new URL(request.url ?? "/", "http://127.0.0.1").pathname);
  const body = files.get(path);
  if (body === undefined) {
    response.writeHead(404).end();
    return;
  }
  const type = path.endsWith(".tgz") ? "application/octet-stream" : "application/json";
  response.writeHead(200, { "content-type": type }).end(body);
});

server.listen(0, "127.0.0.1", () => {
  const { port } = server.address();
  const registry = `http://127.0.0.1:${port}`;
  for (const [name, versions] of Object.entries(spec)) {
    const packument = { name, "dist-tags": {}, versions: {}, time: {} };
    for (const [version, info] of Object.entries(versions)) {
      const dependencies = JSON.parse(
        JSON.stringify(info.dependencies ?? {}).replaceAll("{other-host}", `http://localhost:${port}`),
      );
      const manifest = { name, version, dependencies };
      const tgz = tarball(manifest);
      const path = `/${name}/-/${name}-${version}.tgz`;
      files.set(path, tgz);
      const dist = {
        tarball: `${registry}${path}`,
        integrity: `sha512-${createHash("sha512").update(tgz).digest("base64")}`,
      };
      if (info.provenance === true) {
        dist.attestations = {
          url: `${registry}/-/npm/v1/attestations/${name}@${version}`,
          provenance: { predicateType: "https://slsa.dev/provenance/v1" },
        };
      }
      packument.versions[version] = { ...manifest, dist };
      const published = info.published === "now" ? now : info.published;
      packument.time[version] = published;
      packument.time.created ??= published;
      packument.time.modified = published;
      packument["dist-tags"].latest = version;
    }
    files.set(`/${name}`, Buffer.from(JSON.stringify(packument)));
  }
  writeFileSync(portFile, String(port));
});

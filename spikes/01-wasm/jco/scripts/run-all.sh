#!/usr/bin/env bash
# S05 end to end: build the probe component, run it in wasmtime (4 configs)
# and in Chromium, Firefox and WebKit through jco sync glue, then compare.
# Run from spikes/01-wasm/jco after `npm ci --ignore-scripts` and
# `npx playwright install chromium firefox webkit`.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "$0")/.."

cargo build --locked --release -p s05-guest --target wasm32-unknown-unknown
mkdir -p out
wasm-tools component new target/wasm32-unknown-unknown/release/s05_guest.wasm -o out/probe.wasm
wasm-tools validate out/probe.wasm
echo "component imports (expect none):"; wasm-tools component wit out/probe.wasm | grep import || echo "  none"
shasum -a 256 out/probe.wasm

rm -rf out/web/glue
npx jco transpile out/probe.wasm -o out/web/glue --name probe --instantiation sync --no-wasi-shim --no-typescript --quiet

node scripts/gen-corpus.mjs
node scripts/corpus-list.mjs

cargo build --locked --release -p s05-host
for mode in canon default nan-only rsd-only; do
  ./target/release/s05-host out/probe.wasm out/corpus.txt "out/results/wasmtime-$mode" "$mode"
done

node scripts/run-browsers.mjs
node scripts/compare.mjs | tee out/compare.md

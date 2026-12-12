#!/bin/sh
# Builds the S04/S15 guest components into target/components/ (no WASI).
set -eu
cd "$(dirname "$0")"
cargo build --locked --release --target wasm32-unknown-unknown \
  -p rc-guest -p parent-guest -p child-guest -p bulk-guest
mkdir -p target/components
for g in rc parent child bulk; do
  wasm-tools component new "target/wasm32-unknown-unknown/release/${g}_guest.wasm" \
    -o "target/components/$g.wasm"
  wasm-tools validate "target/components/$g.wasm"
done
ls -l target/components

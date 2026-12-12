#!/bin/sh
# S14: build the Hayagriva component (wasm32-unknown-unknown, no WASI), wrap it with
# `wasm-tools component new`, strip, and report sizes and imports.
# Run from spikes/01-wasm/csl: sh build-wasm.sh
set -eu
export PATH="$HOME/.cargo/bin:$PATH"
mkdir -p out
for feat in "" fixed-styles; do
  cargo build --release --locked --target wasm32-unknown-unknown -p s14-comp ${feat:+--features $feat} 2>/dev/null
  tag=${feat:-all-styles}
  core=target/wasm32-unknown-unknown/release/s14_comp.wasm
  cp "$core" out/core-$tag.wasm
  wasm-tools component new "$core" -o out/csl-$tag.component.wasm
  wasm-tools strip --all out/csl-$tag.component.wasm -o out/csl-$tag.stripped.wasm
  printf '%-12s core=%8d component=%8d stripped=%8d gzip-9=%8d core-imports=%s\n' "$tag" \
    "$(wc -c < "$core")" "$(wc -c < out/csl-$tag.component.wasm)" \
    "$(wc -c < out/csl-$tag.stripped.wasm)" "$(gzip -9 -c out/csl-$tag.stripped.wasm | wc -c)" \
    "$(wasm-tools print "$core" | grep -c '(import' || true)"
done
echo "--- wasm-tools print out/core-all-styles.wasm | grep '(import'"
wasm-tools print out/core-all-styles.wasm | grep '(import' || echo "(no import lines)"
echo "--- wasm-tools component wit out/csl-all-styles.stripped.wasm"
wasm-tools component wit out/csl-all-styles.stripped.wasm
echo "--- wasm-tools objdump out/core-fixed-styles.wasm (sections)"
wasm-tools objdump out/core-fixed-styles.wasm | grep -E '^ *(code|data|custom)' || true

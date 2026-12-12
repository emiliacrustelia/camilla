#!/bin/sh
# S13: build both minimal Markdown components (wasm32-unknown-unknown, no WASI),
# wrap them with `wasm-tools component new`, strip, and report sizes and imports.
# Run from spikes/01-wasm/parsers: sh build-wasm.sh
set -eu
export PATH="$HOME/.cargo/bin:$PATH"
mkdir -p out
for feat in "" html; do
  cargo build --release --locked --target wasm32-unknown-unknown \
    -p s13-comp-pulldown -p s13-comp-comrak ${feat:+--features $feat} 2>/dev/null
  tag=${feat:-parse}
  for p in pulldown comrak; do
    core=target/wasm32-unknown-unknown/release/s13_comp_$p.wasm
    wasm-tools component new "$core" -o out/$p-$tag.component.wasm
    wasm-tools strip --all out/$p-$tag.component.wasm -o out/$p-$tag.stripped.wasm
    imports=$(wasm-tools print "$core" | grep -c '(import' || true)
    printf '%-9s %-6s core=%8d component=%8d stripped=%8d gzip-9=%8d core-imports=%s\n' \
      "$p" "$tag" "$(wc -c < "$core")" "$(wc -c < out/$p-$tag.component.wasm)" \
      "$(wc -c < out/$p-$tag.stripped.wasm)" "$(gzip -9 -c out/$p-$tag.stripped.wasm | wc -c)" "$imports"
  done
done
echo "--- wasm-tools component wit out/comrak-html.stripped.wasm"
wasm-tools component wit out/comrak-html.stripped.wasm
echo "--- wasm-tools component wit out/pulldown-html.stripped.wasm"
wasm-tools component wit out/pulldown-html.stripped.wasm

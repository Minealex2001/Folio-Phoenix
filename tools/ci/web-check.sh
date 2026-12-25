#!/usr/bin/env bash
# The notebook store in a real browser, and a browser in sync with a computer (crates/web-check). Needs the target wasm32-unknown-unknown, clang,
# node with playwright and its Chromium, and wasm-bindgen of the version in Cargo.lock (WASM_BINDGEN, or in the PATH).
set -euo pipefail
cd "$(dirname "$0")/../.."
out=$(mktemp -d); trap 'rm -rf "$out"' EXIT
cargo build --locked -p folio-cloud --bin folio-cloud -p folio-sync --example peer
cargo build --locked -p folio-web-check --target wasm32-unknown-unknown --profile web
"${WASM_BINDGEN:-wasm-bindgen}" --target web --no-typescript --out-dir "$out" --out-name check \
  "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/web/folio_web_check.wasm"
cp crates/web-check/page/* "$out"
ls -l "$out/check_bg.wasm" | awk '{ printf "%.1f MB\n", $5 / 1e6 }'
bin="${CARGO_TARGET_DIR:-target}/debug"
timeout 300 node "$out/store.cjs" "$out"
timeout 300 node "$out/sync.cjs" "$out" "$bin/folio-cloud" "$bin/examples/peer"

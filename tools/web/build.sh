#!/usr/bin/env bash
# Folio for the browser, ready to be served as it is: tools/web/build.sh <folder it goes to> [site]
# `site`: for Folio's website (Cloudflare Pages), where there is no Folio Cloud at the same address.
# It needs the target wasm32-unknown-unknown, clang and wasm-bindgen of the version in Cargo.lock (WASM_BINDGEN to say which).
set -euo pipefail
out=$(realpath -m "${1:?folder it goes to}")
cd "$(dirname "$0")/../.."

cargo build --locked --target wasm32-unknown-unknown --profile web -p folio-app
rm -rf "$out"
mkdir -p "$out"
"${WASM_BINDGEN:-wasm-bindgen}" --target web --no-typescript --remove-name-section --out-dir "$out" target/wasm32-unknown-unknown/web/folio.wasm
gzip -9 -n "$out/folio_bg.wasm"
cp crates/app/web/* "$out/"
if [ "${2:-}" = site ]; then sed -i 's/ data-server="here"//' "$out/index.html"; else rm "$out/_headers"; fi

# Cloudflare Pages takes no file over 25 MiB.
size=$(stat -c %s "$out/folio_bg.wasm.gz")
echo "folio_bg.wasm.gz: $((size / 1024)) KiB"
[ "${2:-}" != site ] || [ "$size" -le $((25 * 1024 * 1024)) ] || { echo "too big for Cloudflare Pages" >&2; exit 1; }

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
cargo run --locked -q -p folio-icons -- web "$out"
if [ "${2:-}" = site ]; then sed -i 's/ data-server="here"//' "$out/index.html"; else rm "$out/_headers"; fi

# In parts: Cloudflare Pages takes no file over 25 MiB, and Folio will grow past that. The page joins them again. Their name
# changes with what is inside, so that parts of two versions are never mixed.
whole="$out/folio_bg.wasm.gz"
size=$(stat -c %s "$whole")
name="folio-$(sha256sum "$whole" | cut -c1-12)"
split -b 8M -d -a 2 --additional-suffix=.bin "$whole" "$out/$name-"
rm "$whole"
parts=$(find "$out" -name "$name-*.bin" | wc -l)
sed -i "s/<html /<html data-program=\"$name\" data-parts=\"$parts\" data-size=\"$size\" /" "$out/index.html"
echo "Folio: $((size / 1024)) KiB in $parts parts"

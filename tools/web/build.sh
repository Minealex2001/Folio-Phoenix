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

# Android asks the domain of the passkeys which apps are Folio (crates/cloud-server/src/android.rs): this page can say it too.
cert=$(grep -v '^#' crates/cloud-server/android-cert.txt | head -1 || true)
if [ "${2:-}" = site ] && [ -n "$cert" ]; then
  mkdir -p "$out/.well-known"
  one='{"relation":["delegate_permission/common.handle_all_urls","delegate_permission/common.get_login_creds"],"target":{"namespace":"android_app","package_name":"%s","sha256_cert_fingerprints":["%s"]}}'
  printf "[$one,$one]\n" app.folio "$cert" app.folio.nightly "$cert" > "$out/.well-known/assetlinks.json"
fi

# In parts: Cloudflare Pages takes no file over 25 MiB, and Folio will grow past that. The page joins them again. Their name
# changes with what is inside, so that parts of two versions are never mixed.
whole="$out/folio_bg.wasm.gz"
size=$(stat -c %s "$whole")
name="folio-$(sha256sum "$whole" | cut -c1-12)"
split -b 8M -d -a 2 --additional-suffix=.bin "$whole" "$out/$name-"
rm "$whole"
parts=$(find "$out" -name "$name-*.bin" | wc -l)
# What each file must be: the page checks the program (page.js), and the browser the rest.
sums=$(cd "$out" && sha256sum "$name"-*.bin | cut -c1-64 | paste -sd,)
sed -i "s/<html /<html data-program=\"$name\" data-parts=\"$parts\" data-size=\"$size\" data-sums=\"$sums\" /" "$out/index.html"
sri() { printf 'sha256-%s' "$(printf "$(sha256sum "$1" | cut -c1-64 | sed 's/../\\x&/g')" | base64 -w0)"; }
sed -i "s#href=\"page.css\"#& integrity=\"$(sri "$out/page.css")\"#; s#src=\"page.js\"#& integrity=\"$(sri "$out/page.js")\"#" "$out/index.html"
links=$(cd "$out" && find folio.js snippets -name '*.js' | sort | while read -r f; do printf '<link rel="modulepreload" href="%s" integrity="%s">' "$f" "$(sri "$f")"; done)
sed -i "s#</head>#$links\n</head>#" "$out/index.html"
grep -q 'page.js" integrity' "$out/index.html" && grep -q 'folio.js" integrity' "$out/index.html"
echo "Folio: $((size / 1024)) KiB in $parts parts"

#!/bin/sh
# The official llama-server build pinned in crates/llm-worker/llama.json, for macOS (arm64, Metal) and Linux
# (x86_64, Vulkan): downloaded from the llama.cpp GitHub release, checked against its SHA-256, and only what
# llama-server needs copied into <out dir> (the server, its libraries with their version links). Windows:
# `./x.ps1 llm`.
#
#   tools/llama/fetch.sh <out dir> [<licence file>]
#
# The licence (llama.cpp's MIT text) goes to <out dir>/LICENSE-llama.cpp, or to <licence file> when given
# (macOS: Contents/Resources, since Contents/MacOS may only hold code). Needs curl, tar, and shasum or sha256sum.
set -eu
cd "$(dirname "$0")/../.."
OUT="${1:?usage: fetch.sh <out dir> [<licence file>]}"
LIC="${2:-$OUT/LICENSE-llama.cpp}"
# FOLIO_LLAMA_KEY=<asset key of llama.json> picks another system's build (to inspect it)
KEY="${FOLIO_LLAMA_KEY:-}"
if [ -z "$KEY" ]; then
    case "$(uname -s)-$(uname -m)" in
        Darwin-arm64) KEY=macos-aarch64 ;;
        Linux-x86_64) KEY=linux-x86_64 ;;
        *) echo "fetch.sh: no pinned llama.cpp build for $(uname -s) $(uname -m)" >&2; exit 1 ;;
    esac
fi
PIN=crates/llm-worker/llama.json
# tag, base URL, file and checksum for this system (python3: macOS and Ubuntu have it; no jq needed)
set -- $(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); a=d["assets"][sys.argv[2]]; print(d["tag"], d["base_url"], a["file"], a["sha256"])' "$PIN" "$KEY")
TAG=$1 BASE=$2 FILE=$3 SHA=$4
CACHE="${LLAMA_CACHE:-target/llama-cache}"
mkdir -p "$CACHE"
sum() { if command -v sha256sum > /dev/null; then sha256sum < "$1" | cut -d' ' -f1; else shasum -a 256 < "$1" | cut -d' ' -f1; fi; }
if [ ! -f "$CACHE/$FILE" ] || [ "$(sum "$CACHE/$FILE")" != "$SHA" ]; then
    echo "Downloading llama.cpp $TAG ($FILE) from GitHub..."
    curl -fsSL -o "$CACHE/$FILE.part" "$BASE$FILE"
    GOT=$(sum "$CACHE/$FILE.part")
    if [ "$GOT" != "$SHA" ]; then rm -f "$CACHE/$FILE.part"; echo "fetch.sh: checksum mismatch for $FILE ($GOT)" >&2; exit 1; fi
    mv "$CACHE/$FILE.part" "$CACHE/$FILE"
fi
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
tar -xzf "$CACHE/$FILE" -C "$TMP"
SRC="$TMP/llama-$TAG"
[ -x "$SRC/llama-server" ] || { echo "fetch.sh: no llama-server in $FILE" >&2; exit 1; }
rm -rf "$OUT"
mkdir -p "$OUT"
cp -P "$SRC/llama-server" "$OUT/"
# every shared library except the other tools' implementations (llama-cli-impl, llama-bench-impl…)
for f in "$SRC"/lib*; do
    b=$(basename "$f")
    case "$b" in
        libllama-server-impl.*) ;;
        *-impl.*) continue ;;
    esac
    cp -P "$f" "$OUT/"
done
mkdir -p "$(dirname "$LIC")"
cp licenses/texts/llama.cpp-LICENSE.txt "$LIC"
echo "llama.cpp $TAG ($KEY) in $OUT: $(ls "$OUT" | wc -l | tr -d ' ') files, $(du -sh "$OUT" | cut -f1)"

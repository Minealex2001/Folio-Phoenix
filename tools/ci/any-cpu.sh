#!/usr/bin/env bash
# Was the whisper.cpp under this target folder built for any computer, and not for this one's own processor?
# `tools/ci/any-cpu.sh <target>`. A cache can bring one built before (release.yml, GGML_NATIVE).
set -euo pipefail
found=0
while IFS= read -r c; do
  found=1
  grep -qi '^GGML_NATIVE:[A-Z]*=OFF' "$c" || { echo "::error::whisper.cpp was built for the runner's own processor ($c)"; exit 1; }
  # `build/whisper-rs-sys-<hash>/out`, and since Rust 1.101 `build/whisper-rs-sys/<hash>/out`.
  # Only its own: with Vulkan there is another below, of the program that prepares the shaders, which is not in Folio.
done < <(find "$1" -path '*/build/whisper-rs-sys*/out/build/CMakeCache.txt' -not -path '*/out/build/*/CMakeCache.txt')
[ $found = 1 ] || { echo "::error::no whisper.cpp under $1"; exit 1; }
echo "ok: whisper.cpp for any computer"

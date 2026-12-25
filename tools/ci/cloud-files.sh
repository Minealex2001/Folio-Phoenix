#!/usr/bin/env bash
# What is needed to install the server without Docker, out of its image: `tools/ci/cloud-files.sh <image> <folder>`.
# The program is static, so it runs in any Linux.
set -euo pipefail
image="$1" out="$2"
here=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$out"
c=$(docker create "$image" x)
trap 'docker rm "$c" > /dev/null' EXIT
docker cp "$c:/usr/local/bin/folio-cloud" "$out/folio-cloud"
docker cp "$c:/usr/local/bin/cloudflared" "$out/cloudflared"
docker cp "$c:/usr/share/licenses/cloudflared/LICENSE" "$out/LICENSE-cloudflared"
docker cp "$c:/web" "$out/web"
cp "$here/LICENSE" "$out/LICENSE"
"$out/folio-cloud" --help > /dev/null

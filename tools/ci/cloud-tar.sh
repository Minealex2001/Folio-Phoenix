#!/usr/bin/env bash
# The image as a file, for a NAS that imports it by hand, with what to paste for each server:
# `tools/ci/cloud-tar.sh <home image> <public image> <arch> <folder>`. The same as tools/windows/cloud-image.ps1.
# A plain .tar, not compressed: the Docker apps of some NAS only take that.
# Both images are taken away and loaded again from the file, so what is tried afterwards is the file.
set -euo pipefail
home="$1" public="$2" arch="$3" out="$4"
here=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$out"
tar="$out/folio-cloud-docker-$arch.tar"

docker tag "$home" folio-cloud:latest
docker tag "$public" folio-cloud:publico
docker save -o "$tar" folio-cloud:latest folio-cloud:publico
chmod 644 "$tar"
# The list every version of Docker reads, with both names.
tar -xOf "$tar" manifest.json | python3 -c '
import json, sys
names = sorted(t for i in json.load(sys.stdin) for t in i["RepoTags"] or [])
sys.exit(names != ["folio-cloud:latest", "folio-cloud:publico"] and f"the file has {names}")'

docker rmi -f folio-cloud:latest folio-cloud:publico "$home" "$public" > /dev/null 2>&1 || true
docker load -i "$tar"
[ "$(docker image inspect -f '{{.Architecture}}' folio-cloud:latest folio-cloud:publico | sort -u)" = "$arch" ]

# The compose of deploy/propio, with the imported image instead of the one of GitHub.
from='    image: ghcr.io/minealex2001/folio-cloud:nightly
    pull_policy: always # Para actualizar: parar y arrancar.'
yml=$(cat "$here/deploy/propio/compose.yml")
[[ "$yml" == *"$from"* ]] || { echo "deploy/propio/compose.yml has changed: this script has to follow it"; exit 1; }
for k in propio:latest publico:publico; do
  to="    image: folio-cloud:${k#*:}
    pull_policy: never # Para actualizar: importar el .tar nuevo y volver a crear el contenedor."
  printf '%s\n' "${yml/"$from"/"$to"}" > "$out/folio-cloud-docker-${k%%:*}-compose.yml"
done
ls -l "$out"

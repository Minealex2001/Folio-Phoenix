#!/usr/bin/env bash
# A server of one's own, tried whole: `tools/ci/cloud-own.sh [<image>]`, and Folio's, which is the same with another
# word: `tools/ci/cloud-own.sh <image> public`. With the image already built and Docker at
# hand. It starts deploy/propio/compose.yml as it is, with free ports and folders of its own, and removes all it made.
set -euo pipefail
# With `pipefail`, `grep -q` would end the pipe before the other side is done, and that is a failure: no -q here.

image="${1:-folio-cloud}" edition="${2:-home}"
case "$edition" in home) kind=own ;; public) kind=folio ;; *) echo "home or public"; exit 2 ;; esac
here=$(cd "$(dirname "$0")/../.." && pwd)
dir=$(mktemp -d)
export COMPOSE_PROJECT_NAME="folio-$edition-test-$$"
api="${FOLIO_TEST_API_PORT:-18787}" panel="${FOLIO_TEST_PANEL_PORT:-18788}"
cp "$here/deploy/propio/compose.yml" "$dir/"
cd "$dir"
dc() { docker compose -f compose.yml -f test.yml "$@"; }
finish() {
  local r=$?
  if [ $r -ne 0 ]; then dc ps -a || true; dc logs --tail 40 || true; fi
  dc down -v --timeout 20 > /dev/null 2>&1 || true
  rm -rf "$dir" 2> /dev/null || sudo rm -rf "$dir"
  exit $r
}
trap finish EXIT
cat > test.yml <<EOF
services:
  folio: { image: "$image", pull_policy: never, container_name: "$COMPOSE_PROJECT_NAME", ports: !override ["127.0.0.1:$api:23650", "127.0.0.1:$panel:23651"] }
EOF

dc up -d --wait --wait-timeout 90
jar=$dir/jar
call() { curl -fsS --noproxy '*' --retry 10 --retry-delay 1 --retry-all-errors -b "$jar" -c "$jar" -H "Origin: http://127.0.0.1:$panel" -H 'Content-Type: application/json' -X "$1" "http://127.0.0.1:$panel$2" ${3:+-d "$3"}; }

echo "- nothing to fill in: the panel asks for a password"
call GET /api/state | grep '"edition":"'"$kind"'"' > /dev/null
curl -fsS --noproxy '*' "http://127.0.0.1:$panel/" | grep '<html' > /dev/null
pw=$(head -c 12 /dev/urandom | base64 | tr -d '/+=')
call POST /api/own/password "{\"password\":\"$pw\"}" > /dev/null
call GET /api/own | grep '"folder":true' > /dev/null
call POST /api/own/finish '{}' > /dev/null

echo "- it looks for versions in its channel, at GitHub"
call POST "/api/$([ "$kind" = own ] && echo own || echo settings)/version" '{}' | grep -E '"state":"(ok|none|new)"' > /dev/null

echo "- Folio's port has https of its own, and nothing without it from outside"
curl -fsSk --noproxy '*' "https://127.0.0.1:$api/status" | grep '"service":"folio-cloud"' > /dev/null
if curl -fsS --noproxy '*' "http://127.0.0.1:$api/status" > /dev/null 2>&1; then echo "it answers without https"; exit 1; fi

echo "- it is not root any more, and the folders are its own"
c=$(dc ps -q folio)
pid=$(docker inspect -f '{{.State.Pid}}' "$c")
awk '/^Uid:/ { exit !($2 == 10001 && $3 == 10001 && $4 == 10001) }' "/proc/$pid/status"
awk '/^CapEff:/ { exit $2 !~ /^0+$/ }' "/proc/$pid/status"
[ "$(stat -c %u datos copias | sort -u)" = 10001 ]

echo "- Cloudflare's program for a tunnel is there, works, and does not run without one"
docker exec "$c" /usr/local/bin/cloudflared --version | grep '^cloudflared version' > /dev/null
if docker top "$c" | grep cloudflared > /dev/null; then echo "it runs"; exit 1; fi

echo "- a browser at the other port gets Folio"
page=$(curl -sk --noproxy '*' "https://127.0.0.1:$api/")
grep 'data-server="here"' <<< "$page" > /dev/null
part=$(sed -n 's/.*data-program="\([^"]*\)".*/\1/p' <<< "$page")-00.bin
curl -sk --noproxy '*' -o /dev/null -w '%{size_download}' "https://127.0.0.1:$api/$part" | grep '^8388608$' > /dev/null

echo "- a forgotten password: the code is in the log"
rm -f "$jar"
call POST /api/own/forgot '{}' > /dev/null
code=$(dc logs folio | grep -oE '[A-Z2-9]{4}-[A-Z2-9]{4}$' | tail -n 1)
call POST /api/own/forgot/finish "{\"code\":\"$code\",\"password\":\"$pw-2\"}" > /dev/null
rm -f "$jar"
call POST /api/own/login "{\"password\":\"$pw-2\"}" > /dev/null

echo "- everything is there after making the container again"
dc up -d --wait --wait-timeout 90 --force-recreate
call GET /api/state | grep '"ready":true' > /dev/null
t=$(date +%s)
dc stop > /dev/null 2>&1
[ $(($(date +%s) - t)) -lt 8 ] || { echo "it had to be killed"; exit 1; }
echo ok

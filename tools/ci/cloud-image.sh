#!/usr/bin/env bash
# The Folio Cloud image, tried whole: `tools/ci/cloud-image.sh [<image>]`, with the image already built and Docker
# at hand. It starts deploy/docker/compose.yml with Caddy and its own test certificate on free ports, under a
# name of its own, and removes all it made. Nothing leaves this machine.
set -euo pipefail
# With `pipefail`, `grep -q` would end the pipe before the other side is done, and that is a failure: no -q here.

image="${1:-folio-cloud}"
here=$(cd "$(dirname "$0")/../.." && pwd)
dir=$(mktemp -d)
export COMPOSE_PROJECT_NAME="folio-cloud-test-$$"
https="${FOLIO_TEST_HTTPS_PORT:-18443}"
cp -r "$here/deploy/docker/." "$dir/"
cd "$dir"
dc() { docker compose -f compose.yml -f compose.dev.yml -f test.yml "$@"; }
finish() {
  local r=$?
  if [ $r -ne 0 ]; then dc ps -a || true; dc logs --tail 40 || true; fi
  dc down -v --timeout 20 > /dev/null 2>&1 || true
  rm -rf "$dir"
  exit $r
}
trap finish EXIT

# `tls internal`: a certificate of Caddy's own, for names that exist only here.
sed -i 's/^{\$FOLIO.*} {$/&\n\ttls internal/' Caddyfile dev.caddy
cat > .env <<EOF
FOLIO_DOMAIN=cloud.localhost
FOLIO_DEV_DOMAIN=cloud-dev.localhost
FOLIO_PANEL_DOMAIN=panel.localhost
SMTP_HOST=smtp.invalid
SMTP_USER=test
MAIL_FROM=folio@example.org
SMTP_PASSWORD=$(head -c 24 /dev/urandom | base64)
ADMIN_EMAIL=admin@example.org
EOF
cat > test.yml <<EOF
services:
  folio-cloud: { image: "$image", ports: !override [] }
  folio-cloud-dev: { image: "$image", ports: !override [] }
  caddy: { ports: !override ["127.0.0.1:$https:443"] }
EOF

dc up -d --no-build --wait --wait-timeout 90
page() { curl -fsSk --noproxy '*' --retry 10 --retry-delay 1 --retry-all-errors --resolve "$1:$https:127.0.0.1" "https://$1:$https$2"; }
cli() { dc exec -T folio-cloud /usr/local/bin/folio-cloud "$@"; }

echo "- both servers answer through Caddy, each with its own address"
page cloud.localhost /status | grep '"service":"folio-cloud"' > /dev/null
page cloud.localhost /.well-known/openid-configuration | grep '"issuer":"https://cloud.localhost"' > /dev/null
page cloud-dev.localhost /.well-known/openid-configuration | grep '"issuer":"https://cloud-dev.localhost"' > /dev/null

echo "- the panel and the development routes are not on the public address"
for p in /dev/last-code /admin /metrics; do
  if page_status=$(curl -sk --noproxy '*' -o /dev/null -w '%{http_code}' --resolve "cloud.localhost:$https:127.0.0.1" "https://cloud.localhost:$https$p"); then
    [ "$page_status" = 404 ] || { echo "$p: $page_status"; exit 1; }
  fi
done

echo "- the panel has its own name, for the machines at home and nobody else"
panel() { curl -sk --noproxy '*' --resolve "panel.localhost:$https:127.0.0.1" -H 'Host: panel.localhost' "https://panel.localhost:$https/api/state"; }
panel | grep '"has_admin":false' > /dev/null
echo "- the first administrator's code is in the log"
dc logs folio-cloud | grep -E '15 minutes\): +[A-Z2-9]{4}-[A-Z2-9]{4}' > /dev/null
cp Caddyfile Caddyfile.home
sed 's/ private_ranges$/ 203.0.113.0\/24/' Caddyfile.home > Caddyfile
dc exec -T caddy caddy reload --config /etc/caddy/Caddyfile 2> /dev/null
if panel > /dev/null; then echo "it answers from outside"; exit 1; fi
cat Caddyfile.home > Caddyfile
dc exec -T caddy caddy reload --config /etc/caddy/Caddyfile 2> /dev/null

echo "- the terminal works next to the running server"
cli admin create admin@example.org --data-dir /data | grep 'administra' > /dev/null
cli admin web add web https://example.org/cb --data-dir /data | grep FOLIO_CLIENT_ID > /dev/null
cli admin stats --data-dir /data | grep accounts > /dev/null

echo "- it runs without privileges and stops when asked"
c=$(dc ps -q folio-cloud)
[ "$(docker inspect -f '{{.HostConfig.ReadonlyRootfs}}' "$c")" = true ]
pid=$(docker inspect -f '{{.State.Pid}}' "$c")
awk '/^Uid:/ { exit !($2 == 10001 && $3 == 10001 && $4 == 10001) }' "/proc/$pid/status"
awk '/^CapEff:/ { exit $2 !~ /^0+$/ }' "/proc/$pid/status"
t=$(date +%s)
dc stop folio-cloud > /dev/null 2>&1
[ $(($(date +%s) - t)) -lt 8 ] || { echo "it had to be killed"; exit 1; }
[ "$(docker inspect -f '{{.State.ExitCode}}' "$c")" = 0 ]

echo "- its data is there after making the container again, and in the backup"
dc up -d --no-build --wait --wait-timeout 90 --force-recreate folio-cloud
cli admin web --data-dir /data | grep example.org > /dev/null
for _ in $(seq 20); do cli backup check --backup-dir /backups > /dev/null 2>&1 && ok=1 && break; sleep 1; done
[ "${ok:-}" = 1 ] || { echo "no backup"; exit 1; }
echo "ok: $(docker image inspect -f '{{.Size}}' "$image" | awk '{printf "%.0f MB", $1/1e6}')"

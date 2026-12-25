#!/usr/bin/env bash
# The server without Docker, tried on this Linux: `tools/ci/cloud-service.sh <folder with folio-cloud>`. It installs a
# real systemd service, so it is only for a machine that is thrown away (CI).
set -euo pipefail
here=$(cd "$1" && pwd)
[ "${CI:-}" = true ] || { echo "only in CI: it installs a service"; exit 2; }
jar=$(mktemp) copies="/srv/copias de Folio"
trap 'r=$?; if [ $r -ne 0 ]; then sudo systemctl status folio-cloud --no-pager || true; sudo journalctl -u folio-cloud -n 40 --no-pager || true; fi' EXIT
call() { curl -fsS --retry 10 --retry-delay 1 --retry-all-errors -b "$jar" -c "$jar" -H "Origin: http://127.0.0.1:23651" -H 'Content-Type: application/json' -X "$1" "http://127.0.0.1:23651$2" ${3:+-d "$3"}; }
pid() { systemctl show -p MainPID --value folio-cloud; }

echo "- without the administrator it says so and changes nothing"
if "$here/folio-cloud" install 2> /tmp/said; then exit 1; fi
grep sudo /tmp/said > /dev/null

echo "- installed, it answers, starts with the computer and is not root"
sudo "$here/folio-cloud" install --backup-dir "$copies"
systemctl is-enabled folio-cloud | grep '^enabled$' > /dev/null
awk '/^Uid:/ { exit !($2 == 10001 && $4 == 10001) } ' "/proc/$(pid)/status"
awk '/^CapEff:/ { exit $2 !~ /^0+$/ }' "/proc/$(pid)/status"
[ "$(sudo stat -c %u /var/lib/folio-cloud "$copies" | sort -u)" = 10001 ]
call GET /api/state | grep 'home password' > /dev/null
pw=$(head -c 12 /dev/urandom | base64 | tr -d '/+=')
call POST /api/own/password "{\"password\":\"$pw\"}" > /dev/null
call GET /api/own | grep '"folder":true' > /dev/null
call POST /api/own/finish '{}' > /dev/null
call POST /api/backups > /dev/null
for _ in $(seq 40); do sudo find "$copies" -name '*.db*' | grep . > /dev/null && break; sleep 0.5; done
sudo find "$copies" -type f | grep . > /dev/null
if [ -d "$here/web" ]; then curl -fsSk https://127.0.0.1:23650/ | grep 'data-server="here"' > /dev/null; fi

echo "- it comes back when it falls"
was=$(pid); sudo kill -9 "$was"
for _ in $(seq 40); do [ "$(pid)" != "$was" ] && [ "$(pid)" != 0 ] && break; sleep 0.5; done
[ "$(pid)" != "$was" ]
/usr/local/bin/folio-cloud health || { sleep 5; /usr/local/bin/folio-cloud health; }

echo "- installed again it is updated, and remembers its folders"
sudo "$here/folio-cloud" install
rm -f "$jar"; call POST /api/own/login "{\"password\":\"$pw\"}" > /dev/null
grep -F "copias de Folio" /etc/systemd/system/folio-cloud.service > /dev/null

echo "- a forgotten password"
new=$(sudo folio-cloud home password 2> /dev/null)
rm -f "$jar"; call POST /api/own/login "{\"password\":\"$new\"}" > /dev/null

echo "- uninstalled, what it keeps stays"
sudo folio-cloud uninstall
if systemctl is-active folio-cloud > /dev/null; then exit 1; fi
sudo test -f /var/lib/folio-cloud/folio-cloud.db
[ ! -e /usr/local/bin/folio-cloud ]
echo ok

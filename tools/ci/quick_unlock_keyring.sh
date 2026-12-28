#!/usr/bin/env bash
# Desbloqueo rápido against a real Secret Service on Linux: a private session bus with gnome-keyring
# (its login keyring unlocked with a throwaway password), then
#  1. the ignored test that enables, uses and disables quick unlock through the real keyring;
#  2. with FOLIO_BIN and DISPLAY set, the app itself: an encrypted notebook with quick unlock on, Folio
#     opened on its lock screen, «Abrir con el llavero» clicked with xdotool, and the notebook must open
#     (its database gets opened, so SQLite's -wal file appears). Screenshots go to $SHOTS.
# Usage: dbus-run-session -- tools/ci/quick_unlock_keyring.sh
#        FOLIO_BIN=target/debug/folio DISPLAY=:99 SHOTS=dir dbus-run-session -- tools/ci/quick_unlock_keyring.sh
set -euo pipefail
export XDG_DATA_HOME="${XDG_DATA_HOME:-$(mktemp -d)}"
# gnome-keyring creates and unlocks the "login" collection with the password on stdin.
printf 'folio-ci' | gnome-keyring-daemon --unlock --components=secrets --daemonize >/dev/null
cargo test ${PACKAGES:--p folio-app} --bin folio -- --ignored real_secret_service_round_trip

[ -n "${FOLIO_BIN:-}" ] || exit 0
SHOTS="${SHOTS:-$(mktemp -d)}"
mkdir -p "$SHOTS"
DATA="$(mktemp -d)"
FOLIO_QUICK_E2E_DIR="$DATA" cargo test ${PACKAGES:--p folio-app} --bin folio -- --ignored --exact \
  quick_unlock::tests::ci_seed_notebook_with_quick_unlock --nocapture
DB="$(find "$DATA" -name '*.db' -not -path '*trash*' | head -n1)"
[ -n "$DB" ] || { echo "no notebook was seeded"; exit 1; }
[ ! -e "$DB-wal" ] || { echo "the notebook is already open"; exit 1; }

"$FOLIO_BIN" --data-dir "$DATA" &
PID=$!
trap 'kill $PID 2>/dev/null || true' EXIT
WIN="$(xdotool search --sync --onlyvisible --pid "$PID" | head -n1)"
sleep 6
eval "$(xdotool getwindowgeometry --shell "$WIN")"
import -window root "$SHOTS/1-bloqueo.png"
[ ! -e "$DB-wal" ] || { echo "the notebook opened without being unlocked"; exit 1; }
# The lock card is centred in the window; «Abrir con el llavero» sits 131 px below its centre.
xdotool mousemove $((X + WIDTH / 2)) $((Y + HEIGHT / 2 + 131)) click 1
for _ in $(seq 1 20); do
  [ -e "$DB-wal" ] && break
  sleep 0.5
done
sleep 2
import -window root "$SHOTS/2-abierta.png"
[ -e "$DB-wal" ] || { echo "«Abrir con el llavero» did not open the notebook"; exit 1; }
kill -0 "$PID" || { echo "Folio is not running"; exit 1; }
echo "quick unlock opened the notebook through the real keyring"

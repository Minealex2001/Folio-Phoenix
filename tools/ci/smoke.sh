#!/bin/sh
# Smoke tests of Folio's system pieces on a CI runner (macOS and Linux), beyond «it starts»:
#   1. it starts with an empty data folder and keeps running;
#   2. a second launch with the same data folder finds the first one and exits;
#   3. a .foliobackup passed on the command line of a second launch reaches the first one's restore flow;
#   4. the «abrir al iniciar sesión» entry is written, read back and removed (FOLIO_AUTOSTART_NAME, so it
#      is never the real one);
#   5. Linux (X11): started with --background the window is withdrawn (unmapped), and a second launch
#      maps it again.
# Usage: tools/ci/smoke.sh path/to/folio      (on Linux, run with DISPLAY set to a virtual X server)
set -eu
BIN="$1"
T="${RUNNER_TEMP:-$(mktemp -d)}/folio-smoke"
rm -rf "$T"
mkdir -p "$T"
D="$T/data"
LOG="$T/first.log"
OS="$(uname -s)"
fail() { echo "::error::$1"; echo "--- log of the first Folio ---"; cat "$LOG" || true; exit 1; }

# -- 4. autostart (no window needed) ----------------------------------------------------------------
export FOLIO_AUTOSTART_NAME="Folio CI"
if [ "$OS" = Darwin ]; then ENTRY="$HOME/Library/LaunchAgents/app.folio.folio-ci.plist"; else ENTRY="${XDG_CONFIG_HOME:-$HOME/.config}/autostart/folio-ci.desktop"; fi
"$BIN" --autostart status --data-dir "$D" | grep -qx "autostart: off" || fail "autostart already on before the test"
"$BIN" --autostart on --data-dir "$D" | grep -qx "autostart: on" || fail "autostart did not turn on"
[ -f "$ENTRY" ] || fail "no autostart entry at $ENTRY"
echo "--- autostart entry ---"; cat "$ENTRY"
grep -q -- "--background" "$ENTRY" || fail "the entry does not start Folio in the background"
grep -q -- "$D" "$ENTRY" || fail "the entry does not keep the data folder"
if [ "$OS" = Darwin ]; then
  plutil -lint "$ENTRY" || fail "the LaunchAgent is not a valid property list"
elif command -v desktop-file-validate >/dev/null; then
  desktop-file-validate "$ENTRY" || fail "the autostart entry is not a valid desktop entry"
fi
"$BIN" --autostart status --data-dir "$D" | grep -qx "autostart: on" || fail "autostart does not read back as on"
"$BIN" --autostart off --data-dir "$D" | grep -qx "autostart: off" || fail "autostart did not turn off"
[ ! -e "$ENTRY" ] || fail "the autostart entry is still there"
echo "ok: autostart entry written, read back and removed"

# -- 1. the first Folio -------------------------------------------------------------------------------
FOLIO_DEBUG_FONTS=1 FOLIO_AUTO_NOTEBOOK=1 "$BIN" --data-dir "$D" --background > "$LOG" 2>&1 &
PID=$!
sleep 20
kill -0 "$PID" 2>/dev/null || fail "Folio did not keep running"
# Without gpui's `font-kit` feature the window shows no text at all (NoopTextSystem) on macOS.
if grep -q "without the \`font-kit\` feature\| 0 font families" "$LOG"; then fail "GPUI has no text system: no text would be drawn"; fi
echo "ok: Folio runs (pid $PID)"

# -- 5. Linux: --background withdraws the window ---------------------------------------------------------
map_state() {
  # The top-level window gpui created for the main window (its WM_NAME is the window title).
  W="$(xwininfo -root -tree | awk '/"Folio( \(dev\))?"/ {print $1; exit}')"
  [ -n "$W" ] || { echo none; return; }
  xwininfo -id "$W" | awk -F': *' '/Map State/ {print $2}'
}
if [ "$OS" = Linux ] && command -v xwininfo >/dev/null; then
  S="$(map_state)"
  echo "map state after --background: $S"
  [ "$S" = IsUnMapped ] || fail "the window is not hidden after --background ($S)"
  echo "ok: --background leaves no window on screen"
fi

# -- 2. a second launch finds the first -------------------------------------------------------------
OUT="$T/second.log"
"$BIN" --data-dir "$D" > "$OUT" 2>&1 &
P2=$!
for _ in $(seq 1 30); do kill -0 "$P2" 2>/dev/null || break; sleep 1; done
if kill -0 "$P2" 2>/dev/null; then kill "$P2"; cat "$OUT"; fail "the second launch did not exit"; fi
wait "$P2" || { cat "$OUT"; fail "the second launch failed"; }
grep -q "already running" "$OUT" || { cat "$OUT"; fail "the second launch did not find the first"; }
kill -0 "$PID" 2>/dev/null || fail "the first Folio went away"
echo "ok: the second launch found the first and exited"

if [ "$OS" = Linux ] && command -v xwininfo >/dev/null; then
  sleep 3
  S="$(map_state)"
  echo "map state after the second launch: $S"
  [ "$S" = IsViewable ] || fail "the second launch did not show the hidden window ($S)"
  echo "ok: the second launch brought the window back"
fi

# -- 3. a backup on the command line reaches the restore flow --------------------------------------------
B="$T/copia de prueba.foliobackup"
printf 'not a real backup: the restore flow opens and reports it\n' > "$B"
"$BIN" --data-dir "$D" "$B" > "$OUT" 2>&1 || { cat "$OUT"; fail "the launch with a backup failed"; }
for _ in $(seq 1 30); do grep -q "restore flow opened for a backup file" "$LOG" && break; sleep 1; done
grep -q "restore flow opened for a backup file" "$LOG" || fail "the backup did not reach the restore flow"
echo "ok: the backup reached the running Folio's restore flow"

kill "$PID"
echo "--- log of the first Folio ---"; cat "$LOG"
ls -la "$D"

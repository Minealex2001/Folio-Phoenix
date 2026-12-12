#!/bin/sh
# Smoke tests of Folio's system pieces on a CI runner (macOS and Linux), beyond «it starts»:
#   1. it starts with an empty data folder and keeps running;
#   2. a second launch with the same data folder finds the first one and exits;
#   3. a .foliobackup passed on the command line of a second launch reaches the first one's restore flow;
#   4. the «abrir al iniciar sesión» entry is written, read back and removed (FOLIO_AUTOSTART_NAME, so it
#      is never the real one);
#   5. Linux (X11): started with --background the window is withdrawn (unmapped), and a second launch
#      maps it again;
#   6. a crash (debug builds: FOLIO_DEBUG_PANIC) leaves a report without any path under the home folder, the
#      next start offers it once («Informes de fallo» on), and the start after that does not.
#   7. an error Folio survives (FOLIO_DEBUG_ERROR: a background thread panics) is offered while it runs, Folio
#      keeps running, and the next start does not offer it again.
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

# -- 6. a crash leaves a report, offered once on the next start -------------------------------------------
C="$T/crash"
mkdir -p "$C"
echo '{"crashReports": true}' > "$C/settings.json"
CL="$T/crash1.log"
set +e
FOLIO_AUTO_NOTEBOOK=1 FOLIO_DEBUG_PANIC=8000 "$BIN" --data-dir "$C" > "$CL" 2>&1 &
CP=$!
for _ in $(seq 1 60); do kill -0 "$CP" 2>/dev/null || break; sleep 1; done
if kill -0 "$CP" 2>/dev/null; then kill "$CP"; LOG="$CL"; fail "Folio did not stop on FOLIO_DEBUG_PANIC"; fi
wait "$CP"; CODE=$?
set -e
echo "exit code after the provoked panic: $CODE"
LOG="$CL"
[ "$CODE" -ne 0 ] || fail "Folio exited cleanly after a panic"
R="$(ls "$C"/informes/fallo-*.txt 2>/dev/null | head -n 1)"
[ -n "$R" ] || fail "no crash report was written"
[ -f "$C/logs/sesion.json" ] || fail "the session marker was removed by a crash"
echo "--- crash report ---"; cat "$R"
grep -q "FOLIO_DEBUG_PANIC" "$R" || fail "the report does not carry the panic message"
grep -q "^Versión: " "$R" || fail "the report has no version"
grep -q "^Sistema: " "$R" || fail "the report has no system"
grep -q "Traza:" "$R" || fail "the report has no backtrace"
if grep -qF "$HOME" "$R" "$C"/logs/folio.log*; then fail "a path under the home folder reached the report or the log"; fi
grep -q "cambios pendientes escritos ok=true" "$C/logs/folio.log" || fail "the writer did not write its queue from the panic hook"
echo "ok: the crash left a scrubbed report"
offered() {
  # $1: log file. Starts Folio on the crashed data folder, waits for the start-up, quits it.
  FOLIO_AUTO_NOTEBOOK=1 "$BIN" --data-dir "$C" > "$1" 2>&1 &
  P=$!
  # «updater:» is printed while the app is built, right before the report is offered (or not).
  for _ in $(seq 1 60); do grep -q "updater:" "$1" 2>/dev/null && break; sleep 1; done
  grep -q "updater:" "$1" || { LOG="$1"; fail "Folio did not start on the crashed data folder"; }
  sleep 2
  kill "$P" 2>/dev/null || true
  wait "$P" 2>/dev/null || true
}
offered "$T/crash2.log"
LOG="$T/crash2.log"
grep -q "crash report offered: $(basename "$R" .txt)" "$T/crash2.log" || fail "the report was not offered on the next start"
echo "ok: the next start offered the report"
offered "$T/crash3.log"
LOG="$T/crash3.log"
if grep -q "crash report offered" "$T/crash3.log"; then fail "the same report was offered twice"; fi
echo "ok: it is not offered a second time"
LOG="$T/first.log"

# -- 7. an error Folio survives is offered while it runs, once ---------------------------------------------
E7="$T/error"
mkdir -p "$E7"
echo '{"crashReports": true}' > "$E7/settings.json"
EL="$T/error1.log"
LOG="$EL"
FOLIO_AUTO_NOTEBOOK=1 FOLIO_DEBUG_ERROR=5000 "$BIN" --data-dir "$E7" > "$EL" 2>&1 &
EP=$!
for _ in $(seq 1 60); do grep -q "offered while running" "$EL" && break; sleep 1; done
grep -q "error report offered while running: fallo-" "$EL" || { kill "$EP" 2>/dev/null; fail "the error was not offered while Folio ran"; }
sleep 2
kill -0 "$EP" 2>/dev/null || fail "Folio did not survive an error on a background thread"
ls "$E7"/informes/fallo-*.txt >/dev/null 2>&1 || fail "the error left no report"
if grep -qF "$HOME" "$E7"/informes/fallo-*.txt; then fail "a path under the home folder reached the error report"; fi
kill "$EP"; wait "$EP" 2>/dev/null || true
echo "ok: an error Folio survives was offered while it ran"
E2L="$T/error2.log"
LOG="$E2L"
FOLIO_AUTO_NOTEBOOK=1 "$BIN" --data-dir "$E7" > "$E2L" 2>&1 &
EP=$!
for _ in $(seq 1 60); do grep -q "updater:" "$E2L" && break; sleep 1; done
sleep 2
kill "$EP" 2>/dev/null || true; wait "$EP" 2>/dev/null || true
if grep -q "crash report offered" "$E2L"; then fail "an error already offered was offered again on the next start"; fi
echo "ok: it is not offered again on the next start"
LOG="$T/first.log"

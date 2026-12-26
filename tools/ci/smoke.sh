#!/bin/sh
# Smoke tests of Folio's system pieces on a CI runner (macOS and Linux), beyond «it starts»:
#   1. it starts with an empty data folder and keeps running;
#   2. a second launch with the same data folder finds the first one and exits;
#   3. a folio:// address of a second launch is read by the first one, and a .foliobackup passed on the command line of a second launch reaches the first one's restore flow;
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
fail() {
  echo "::error::$1"; echo "--- console of the Folio under test ---"; cat "$LOG" || true
  if [ -n "${FLOG:-}" ]; then echo "--- its lines in Folio's log ---"; cat "$FLOG" || true; fi
  exit 1
}
# Folio's own log (crates/log) is <data>/logs/folio.log, in English, and most of what this script checks is
# only there, not on the console. Every start appends to it: a check reads only the lines its own start
# wrote (log_mark before starting it, log_since after). Lines are written straight to the file, unbuffered.
log_mark() { if [ -f "$1/logs/folio.log" ]; then wc -l < "$1/logs/folio.log" | tr -d ' '; else echo 0; fi; }
log_since() { tail -n "+$(( $2 + 1 ))" "$1/logs/folio.log" 2>/dev/null || true; }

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
# Without gpui's `font-kit` feature the window shows no text at all (NoopTextSystem) on macOS. gpui's own
# warning goes to Folio's log; the font count (FOLIO_DEBUG_FONTS) to the console.
if grep -qs "without the \`font-kit\` feature\| 0 font families" "$LOG" "$D/logs/folio.log"; then fail "GPUI has no text system: no text would be drawn"; fi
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

# -- 3. a link on the command line reaches the running Folio ----------------------------------------------
"$BIN" --data-dir "$D" "folio://open/no-such-page" > "$OUT" 2>&1 || { cat "$OUT"; fail "the launch with a link failed"; }
for _ in $(seq 1 20); do grep -rq "a page was asked for from outside" "$D/logs" && break; sleep 1; done
grep -rq "a page was asked for from outside" "$D/logs" || fail "the link did not reach the running Folio"
echo "ok: the link reached the running Folio"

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
# `informes/fallo-…` in a Spanish installation, `reports/crash-…` in an English one (folio_i18n::names_lang).
R="$(ls "$C"/informes/fallo-*.txt "$C"/reports/crash-*.txt 2>/dev/null | head -n 1)"
[ -n "$R" ] || fail "no crash report was written"
[ -f "$C/logs/sesion.json" ] || [ -f "$C/logs/session.json" ] || fail "the session marker was removed by a crash"
echo "--- crash report ---"; cat "$R"
grep -q "FOLIO_DEBUG_PANIC" "$R" || fail "the report does not carry the panic message"
grep -q "^Versión: " "$R" || fail "the report has no version"
grep -q "^Sistema: " "$R" || fail "the report has no system"
grep -q "Traza:" "$R" || fail "the report has no backtrace"
if grep -qF "$HOME" "$R" "$C"/logs/folio.log*; then fail "a path under the home folder reached the report or the log"; fi
FLOG="$C/logs/folio.log"
grep -q "crash: pending changes written ok=true" "$C/logs/folio.log" || fail "the writer did not write its queue from the panic hook"
FLOG=
echo "ok: the crash left a scrubbed report"
started() {
  # $1: data folder, $2: console file, $3: log mark. Waits for the start-up, quits Folio (pid $P), and
  # leaves the lines this start wrote to Folio's log in $2.folio (FLOG, shown by fail).
  # «update: updater ready» is logged while the app is built, right before a report is offered (or not).
  for _ in $(seq 1 60); do log_since "$1" "$3" | grep -q "update: updater ready" && break; sleep 1; done
  FLOG="$2.folio"; log_since "$1" "$3" > "$FLOG"
  grep -q "update: updater ready" "$FLOG" || { kill "$P" 2>/dev/null; LOG="$2"; fail "Folio did not start on the data folder of the earlier test"; }
  sleep 2
  kill "$P" 2>/dev/null || true
  wait "$P" 2>/dev/null || true
  log_since "$1" "$3" > "$FLOG"
}
offered() {
  # $1: console file. Starts Folio on the crashed data folder and quits it once it is up.
  M="$(log_mark "$C")"
  FOLIO_AUTO_NOTEBOOK=1 "$BIN" --data-dir "$C" > "$1" 2>&1 &
  P=$!
  started "$C" "$1" "$M"
}
offered "$T/crash2.log"
LOG="$T/crash2.log"
grep -q "crash: report offered.*$(basename "$R" .txt)" "$FLOG" || fail "the report was not offered on the next start"
echo "ok: the next start offered the report"
offered "$T/crash3.log"
LOG="$T/crash3.log"
if grep -q "crash: report offered" "$FLOG"; then fail "the same report was offered twice"; fi
echo "ok: it is not offered a second time"
LOG="$T/first.log"; FLOG=

# -- 7. an error Folio survives is offered while it runs, once ---------------------------------------------
E7="$T/error"
mkdir -p "$E7"
echo '{"crashReports": true}' > "$E7/settings.json"
EL="$T/error1.log"
LOG="$EL"
FOLIO_AUTO_NOTEBOOK=1 FOLIO_DEBUG_ERROR=5000 "$BIN" --data-dir "$E7" > "$EL" 2>&1 &
EP=$!
FLOG="$EL.folio"
for _ in $(seq 1 60); do log_since "$E7" 0 | grep -q "crash: error report offered" && break; sleep 1; done
log_since "$E7" 0 > "$FLOG"
grep -Eq "crash: error report offered.*report=«(fallo|crash)-" "$FLOG" || { kill "$EP" 2>/dev/null; fail "the error was not offered while Folio ran"; }
sleep 2
kill -0 "$EP" 2>/dev/null || fail "Folio did not survive an error on a background thread"
ls "$E7"/informes/fallo-*.txt "$E7"/reports/crash-*.txt 2>/dev/null | grep -q . || fail "the error left no report"
if cat "$E7"/informes/fallo-*.txt "$E7"/reports/crash-*.txt 2>/dev/null | grep -qF "$HOME"; then fail "a path under the home folder reached the error report"; fi
kill "$EP"; wait "$EP" 2>/dev/null || true
echo "ok: an error Folio survives was offered while it ran"
E2L="$T/error2.log"
LOG="$E2L"
M="$(log_mark "$E7")"
FOLIO_AUTO_NOTEBOOK=1 "$BIN" --data-dir "$E7" > "$E2L" 2>&1 &
P=$!
started "$E7" "$E2L" "$M"
if grep -qE "crash: (error )?report offered" "$FLOG"; then fail "an error already offered was offered again on the next start"; fi
echo "ok: it is not offered again on the next start"
LOG="$T/first.log"; FLOG=

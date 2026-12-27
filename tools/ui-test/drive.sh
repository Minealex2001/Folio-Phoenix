#!/bin/bash
# Drives Folio on Linux in a screen of its own (Xvfb), like kdrive.ps1 does on Windows. Nothing touches the real
# screen, keyboard or clipboard. Needs: xvfb, xdotool, imagemagick, xclip and a Vulkan driver (mesa-vulkan-drivers).
#
#   DATA=<data dir> OUT=<captures dir> tools/ui-test/drive.sh start [VAR=value …]
#   OUT=… tools/ui-test/drive.sh do 'click:80,241|wait:1|text:hola|key:ctrl+z|snap:uno'
#   OUT=… tools/ui-test/drive.sh stop [all]        (all: the screen too)
#
# Verbs: click: rclick: dbl: move: (x,y)  drag:x,y,X,Y  scroll:x,y,n  key:<xdotool key>  text:  wait:<s>  snap:<name>
# Unlike on Windows, the shortcuts with Ctrl, Alt and Shift can be tried. A data dir with pages: `seed_pages_data_dir`.
set -u
OUT=${OUT:?a folder for the captures}
export DISPLAY=${FOLIO_UI_DISPLAY:-:97}
exe="$(cd "$(dirname "$0")/../.." && pwd)/target/debug/folio"
case ${1:-} in
start)
  shift
  if ! { [ -f "$OUT/xvfb.pid" ] && kill -0 "$(cat "$OUT/xvfb.pid")" 2>/dev/null; }; then
    Xvfb "$DISPLAY" -screen 0 1400x900x24 >/dev/null 2>&1 &
    echo $! >"$OUT/xvfb.pid"
    sleep 1
  fi
  mkdir -p "$OUT/backups"
  env FOLIO_LANG=es FOLIO_AUTO_NOTEBOOK=1 FOLIO_BACKUP_DIR="$OUT/backups" FOLIO_TEST_NO_KEYRING=1 "$@" \
    "${EXE:-$exe}" --data-dir "${DATA:?a temporary data dir}" >"$OUT/app.log" 2>&1 &
  echo $! >"$OUT/app.pid"
  for _ in $(seq 40); do
    sleep .5
    win=$(xdotool search --pid "$(cat "$OUT/app.pid")" --onlyvisible 2>/dev/null | tail -1)
    [ -n "$win" ] && break
  done
  [ -n "$win" ] || { echo "no window; see $OUT/app.log" >&2; exit 1; }
  xdotool windowmove "$win" 0 0 windowsize "$win" 1400 900 windowfocus "$win"
  sleep 2
  ;;
do)
  IFS='|' read -ra verbs <<<"$2"
  for v in "${verbs[@]}"; do
    a=${v%%:*} r=${v#*:}
    case $a in
    click) xdotool mousemove ${r/,/ } sleep .05 click 1 ;;
    rclick) xdotool mousemove ${r/,/ } sleep .05 click 3 ;;
    dbl) xdotool mousemove ${r/,/ } click --repeat 2 --delay 60 1 ;;
    move) xdotool mousemove ${r/,/ } ;;
    drag)
      IFS=, read -r x y X Y <<<"$r"
      xdotool mousemove "$x" "$y" mousedown 1 sleep .1 mousemove $(((x + X) / 2)) $(((y + Y) / 2)) sleep .1 mousemove "$X" "$Y" sleep .2 mouseup 1
      ;;
    scroll)
      IFS=, read -r x y n <<<"$r"
      b=5
      [ "$n" -lt 0 ] && { b=4; n=$((-n)); }
      xdotool mousemove "$x" "$y" click --repeat "$n" --delay 30 $b
      ;;
    key) xdotool key --clearmodifiers "$r" ;;
    text) xdotool type --delay 25 -- "$r" ;;
    wait) sleep "$r" ;;
    snap) sleep .4; import -window root "$OUT/$r.png" ;;
    *) echo "unknown verb: $a" >&2; exit 2 ;;
    esac
    sleep .15
  done
  ;;
stop)
  kill "$(cat "$OUT/app.pid")"
  if [ "${2:-}" = all ]; then kill "$(cat "$OUT/xvfb.pid")"; fi
  ;;
*) sed -n '2,12p' "$0"; exit 2 ;;
esac

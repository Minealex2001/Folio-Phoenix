#!/usr/bin/env bash
# What a CI run tests (.github/workflows/ci.yml, job `scope`). By default everything, on the three systems.
# To test less:
#   - Actions > CI > Run workflow: "paquetes" and "sistemas".
#   - Or in the message of the commit pushed (not on master, which always gets the whole run):
#       [ci: core store]           only those packages ("folio-" may be left out; "app" is folio-app)
#       [ci-sistemas: linux]       only those systems (windows, macos, linux, android)
# Writes to $GITHUB_OUTPUT: all, cargo_args, pure_args, app, windows, macos, linux, android.
# Inputs (environment): PAQUETES, SISTEMAS, MSG (head commit message), REF (github.ref).
set -euo pipefail

out="${GITHUB_OUTPUT:-/dev/stdout}"
summary="${GITHUB_STEP_SUMMARY:-/dev/stderr}"

pkgs="${PAQUETES:-}"
systems="${SISTEMAS:-}"
from="la ejecución a mano"
if [ -z "$pkgs$systems" ] && [ "${REF:-}" != "refs/heads/master" ]; then
  # The first [ci: …] / [ci-sistemas: …] of the commit message.
  pkgs=$(printf '%s\n' "${MSG:-}" | sed -n 's/.*\[ci:\([^]]*\)\].*/\1/p' | head -n 1)
  systems=$(printf '%s\n' "${MSG:-}" | sed -n 's/.*\[ci-sistemas:\([^]]*\)\].*/\1/p' | head -n 1)
  from="el mensaje del commit"
fi
norm() { printf '%s' "$1" | tr ',' ' ' | tr -s ' ' | sed 's/^ //; s/ $//'; }
pkgs=$(norm "$pkgs")
systems=$(norm "$systems")
case "$pkgs" in ""|todo|todos|all) pkgs="" ;; esac
case "$systems" in ""|todo|todos|all) systems="" ;; esac

# The workspace's packages (no network: --no-deps).
known=$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(" ".join(p["name"] for p in json.load(sys.stdin)["packages"]))')
# Packages whose tests run on macOS and Linux (the rest only build there; Windows runs every test).
# folio-setup (the Windows installer: payload, undo, uninstall against a fake system) is tested on the three.
# Folio Cloud (folio-cloud-proto, folio-cloud and folio-sync: the server binary on 127.0.0.1) too.
# Names that are not a package of the workspace are dropped, so this list may run ahead of the code.
pure=""
for p in folio-i18n folio-core folio-store folio-pdf folio-media folio-update folio-sign folio-secrets folio-llm folio-llm-worker folio-quill folio-setup folio-cloud-proto folio-cloud folio-sync folio-mobile; do
  if printf ' %s ' "$known" | grep -q " $p "; then pure="$pure $p"; fi
done

if [ -z "$pkgs" ]; then
  all=true; cargo_args="--workspace"; app=true
  pure_args=$(for p in $pure; do printf -- '-p %s ' "$p"; done)
  chosen="todos"
else
  all=false; cargo_args=""; pure_args=""; app=false; chosen=""
  for p in $pkgs; do
    case "$p" in app) p=folio-app ;; folio-*) ;; *) p="folio-$p" ;; esac
    if ! printf ' %s ' "$known" | grep -q " $p "; then
      echo "::error::«$p» no es un paquete del espacio de trabajo. Hay: $known"
      exit 1
    fi
    cargo_args="$cargo_args -p $p"
    chosen="$chosen $p"
    # Its tests start the server.
    if [ "$p" = folio-mobile ]; then cargo_args="$cargo_args -p folio-cloud"; pure_args="$pure_args -p folio-cloud"; fi
    if [ "$p" = folio-app ]; then app=true
    elif printf ' %s ' "$pure" | grep -q " $p "; then pure_args="$pure_args -p $p"; fi
  done
fi

win=false; mac=false; lin=false; droid=false
if [ -z "$systems" ]; then
  win=true; mac=true; lin=true; droid=true
else
  for s in $systems; do
    case "$s" in
      windows|win) win=true ;;
      macos|mac) mac=true ;;
      linux) lin=true ;;
      android) droid=true ;;
      *) echo "::error::«$s» no es un sistema: windows, macos, linux o android"; exit 1 ;;
    esac
  done
fi

{
  echo "all=$all"
  echo "cargo_args=$(norm "$cargo_args")"
  echo "pure_args=$(norm "$pure_args")"
  echo "app=$app"
  echo "windows=$win"
  echo "macos=$mac"
  echo "linux=$lin"
  echo "android=$droid"
} >> "$out"

{
  if [ "$all" = true ] && [ -z "$systems" ]; then
    echo "### Ejecución completa"
  else
    echo "### Ejecución parcial (según $from)"
    echo "- Paquetes: $(norm "$chosen")"
    echo "- Sistemas: $( [ $win = true ] && printf 'Windows ')$( [ $mac = true ] && printf 'macOS ')$( [ $lin = true ] && printf 'Linux ')$( [ $droid = true ] && printf 'Android')"
    if [ "$all" = false ]; then
      ran="$(norm "${pure_args//-p /} $( [ $app = true ] && printf 'folio-app (piezas del sistema)')")"
      echo "- En macOS y Linux solo se ejecutan las pruebas de: ${ran:-ninguno (solo se compila)}"
      [ "$app" = true ] || echo "- Sin folio-app: no hay prueba de humo, ni Folio.app, ni binario de Linux."
    fi
  fi
} >> "$summary"

#!/bin/sh
# Makes Folio's disk image with its own design (docs/INSTALADOR.md): night landscape, Quill on the hill with
# the instruction in Spanish and English, Folio's icon, an arrow, and the link to Applications.
#
#   tools/macos/dmg.sh <Folio.app> <out.dmg> <volume name> <version shown on the picture>
#
# Needs `dmgbuild` on PATH (release.yml installs a pinned version into a virtualenv) and, from Xcode's tools,
# `tiffutil`. dmgbuild writes the disk image's .DS_Store itself (it does not drive Finder), so it works on a
# CI runner without a screen: https://dmgbuild.readthedocs.io/en/latest/
#
# The background is two PNGs (660x420 and 1320x840) joined into one TIFF with `tiffutil -cathidpicheck`, the
# multi-resolution form Finder shows sharp on a Retina screen (dmgbuild's own documentation does the same).
set -eu
cd "$(dirname "$0")/../.."
APP="$1"
OUT="$2"
VOL="$3"
VERSION="$4"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

cargo run -q --release -p folio-icons --features dmg -- dmg-background "$WORK" --version "$VERSION"
tiffutil -cathidpicheck "$WORK/background.png" "$WORK/background@2x.png" -out "$WORK/background.tiff"
rm -f "$OUT"
# The disk's icon is the app's: folio.icns, already inside the bundle (tools/macos/icons.sh).
dmgbuild -s tools/macos/dmg_settings.py \
    -D "app=$APP" -D "background=$WORK/background.tiff" -D "icon=$APP/Contents/Resources/folio.icns" \
    "$VOL" "$OUT"
echo "Built $OUT"

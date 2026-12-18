#!/usr/bin/env bash
# Launcher entry and AppStream metadata of the AppImage's AppDir, for the channel in FOLIO_CHANNEL
# (nightly is "Folio Nightly", a separate app). Used by release.yml before appimagetool, and by ci.yml to
# validate the result with appstreamcli on every push: appimagetool refuses to build when it warns.
#
#   FOLIO_CHANNEL=nightly tools/linux/appdir-meta.sh dist/Folio.AppDir
#
# appstreamcli wants the metainfo file named after the component id (metainfo-filename-cid-mismatch) and
# an id of three or more parts (cid-desktopapp-is-not-rdns):
# https://www.freedesktop.org/software/appstream/docs/chap-Metadata.html#sect-Metadata-GenericComponent
set -euo pipefail
APPDIR=${1:?usage: appdir-meta.sh <AppDir>}
HERE=$(cd "$(dirname "$0")" && pwd)

if [ "${FOLIO_CHANNEL:-stable}" = nightly ]; then
  ID=app.folio.nightly NAME="Folio Nightly"
else
  ID=app.folio.folio NAME=Folio
fi

mkdir -p "$APPDIR/usr/share/applications" "$APPDIR/usr/share/metainfo"
sed "s/^Name=Folio\$/Name=$NAME/" "$HERE/folio.desktop" > "$APPDIR/folio.desktop"
cp "$APPDIR/folio.desktop" "$APPDIR/usr/share/applications/folio.desktop"
# AppStream metadata, which appimagetool looks for: https://docs.appimage.org/packaging-guide/optional/appstream.html
sed -e "s|<id>app.folio.folio</id>|<id>$ID</id>|" -e "s|<name>Folio</name>|<name>$NAME</name>|" \
  "$HERE/folio.metainfo.xml" > "$APPDIR/usr/share/metainfo/$ID.metainfo.xml"
grep -q "<id>$ID</id>" "$APPDIR/usr/share/metainfo/$ID.metainfo.xml"
grep -q "^Name=$NAME\$" "$APPDIR/folio.desktop"
echo "$APPDIR: folio.desktop ($NAME), usr/share/metainfo/$ID.metainfo.xml"

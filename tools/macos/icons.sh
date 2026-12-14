#!/bin/sh
# Puts Folio's icon into an app bundle (tools/macos/bundle.sh calls it; CI calls it on a bare bundle to
# check what macOS shows).
#
#   tools/macos/icons.sh <App.app> [work folder]
#
# - Contents/Resources/folio.icns, from the PNGs of tools/folio-icons (Apple's iconutil), named by
#   CFBundleIconFile: what macOS 11 to 15 show.
# - Contents/Resources/Assets.car with the icon "AppIcon", compiled by Xcode 26's actool from the Icon
#   Composer document tools/folio-icons writes (AppIcon.icon), named by CFBundleIconName: what macOS 26
#   and later draw app icons from. With only the .icns, macOS 27 showed Folio's Dock and Finder icon as an
#   empty grey tile.
#
# The actool arguments are the ones electron-builder uses for the same job (macosIconComposer.ts):
# --compile, --app-icon <name of the .icon>, --include-all-app-icons, --platform macosx, --target-device mac.
#
#   ICON_CAR=0          leave Assets.car out (only the .icns, as Folio shipped until 2026-12-14)
#   REQUIRE_ICON_CAR=1  fail when actool cannot make Assets.car (CI and releases), instead of a warning
set -eu
cd "$(dirname "$0")/../.."
APP="$1"
WORK="${2:-${CARGO_TARGET_DIR:-target}/icons}"
RES="$APP/Contents/Resources"
PLIST="$APP/Contents/Info.plist"
mkdir -p "$RES"

cargo run -q -p folio-icons -- "$WORK"
iconutil -c icns "$WORK/folio.iconset" -o "$RES/folio.icns"
/usr/libexec/PlistBuddy -c "Delete :CFBundleIconName" "$PLIST" 2>/dev/null || true

if [ "${ICON_CAR:-1}" = 0 ]; then
    echo "icons: only folio.icns (ICON_CAR=0)"
    exit 0
fi
no_car() {
    if [ "${REQUIRE_ICON_CAR:-0}" = 1 ]; then
        echo "error: $1" >&2
        exit 1
    fi
    echo "warning: $1; Folio.app gets only folio.icns, and macOS 26 and later may show an empty icon" >&2
    exit 0
}
xcrun --find actool >/dev/null 2>&1 || no_car "no actool (Xcode 26 or later is needed for the macOS 26+ icon)"
xcrun actool --version > "$WORK/actool-version.plist" 2>/dev/null || no_car "actool --version failed"
V=$(/usr/libexec/PlistBuddy -c "Print :com.apple.actool.version:short-bundle-version" "$WORK/actool-version.plist" 2>/dev/null || echo 0)
[ "${V%%.*}" -ge 26 ] 2>/dev/null || no_car "actool $V is older than Xcode 26 and cannot compile Icon Composer icons"

CAR="$WORK/car"
rm -rf "$CAR"
mkdir -p "$CAR"
xcrun actool "$WORK/AppIcon.icon" --compile "$CAR" \
    --output-format human-readable-text --notices --warnings --errors \
    --output-partial-info-plist "$CAR/partial.plist" \
    --app-icon AppIcon --include-all-app-icons \
    --enable-on-demand-resources NO --development-region es \
    --target-device mac --platform macosx --minimum-deployment-target 11.0
[ -s "$CAR/Assets.car" ] || no_car "actool made no Assets.car"
cp "$CAR/Assets.car" "$RES/Assets.car"
/usr/libexec/PlistBuddy -c "Add :CFBundleIconName string AppIcon" "$PLIST"
echo "icons: folio.icns and Assets.car (actool $V)"

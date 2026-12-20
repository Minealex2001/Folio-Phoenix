#!/bin/sh
# Builds Folio.app on macOS: the app, the meeting worker (whisper.cpp with Metal) next to it, and the
# Info.plist that gives the microphone and system-audio permission prompts their text.
#
#   tools/macos/bundle.sh                 release build -> target/release/Folio.app
#   PROFILE=debug tools/macos/bundle.sh   debug build   -> target/debug/Folio.app (bundle id app.folio.dev)
#   CHANNEL=nightly tools/macos/bundle.sh Nightly: "Folio Nightly.app", bundle id app.folio.nightly (installs beside Folio)
#   WORKER=0 tools/macos/bundle.sh        without the meeting worker (Meetings then says it cannot record)
#   LLM=1 tools/macos/bundle.sh           with Quill's engine: folio-llm-worker and the official llama-server
#                                         (Metal) in Contents/MacOS/llama (tools/llama/fetch.sh; its licence
#                                         in Contents/Resources/LICENSE-llama.cpp)
#   BUILD=2026.1213.1848 tools/macos/bundle.sh
#                                         CFBundleVersion (default: the Cargo.toml version). Apple: "For macOS
#                                         apps, increment the build version before you distribute a build"
#                                         (developer.apple.com, CFBundleVersion: one to three integers). Every
#                                         Nightly has the same Cargo.toml version, so the release workflow
#                                         passes the commit's time; without it macOS can keep the icon and
#                                         other details of the build installed before.
#
#   MACOS_SIGN_IDENTITY="Developer ID Application: …" tools/macos/bundle.sh
#                                         signed for distribution (hardened runtime, timestamp, entitlements);
#                                         notarising is a separate step (docs/FIRMA.md, release workflow)
#
# Needs Xcode (26 or later for the macOS 26+ icon; the command line tools alone leave it out), Rust, and for the worker CMake (`brew install cmake`).
# Without MACOS_SIGN_IDENTITY the bundle is signed ad hoc: enough to run it on this Mac; not notarised.
# The icon comes from assets/icon/folio.svg (tools/macos/icons.sh: folio.icns by iconutil and, with
# Xcode 26 or later, Assets.car by actool for macOS 26+; REQUIRE_ICON_CAR=1 makes a missing Assets.car an
# error). LICENSE and THIRD-PARTY-NOTICES.md go in Contents/Resources.
set -eu
cd "$(dirname "$0")/../.."
PROFILE="${PROFILE:-release}"
WORKER="${WORKER:-1}"
LLM="${LLM:-0}"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
BUILD="${BUILD:-$VERSION}"
case "$BUILD" in
    *[!0-9.]* | .* | *. | *..* | *.*.*.*) echo "BUILD must be one to three integers separated by dots: $BUILD" >&2; exit 1 ;;
esac
CHANNEL="${CHANNEL:-}"
NAME=Folio
if [ "$PROFILE" = release ]; then
    FLAG=--release
    if [ "$CHANNEL" = nightly ]; then ID=app.folio.nightly; NAME="Folio Nightly"; else ID=app.folio; fi
else
    FLAG=
    ID=app.folio.dev
fi
# The build bakes the channel into the binary (crates/update/src/channel.rs).
if [ -n "$CHANNEL" ]; then FOLIO_CHANNEL="$CHANNEL"; export FOLIO_CHANNEL; fi
TARGET="${CARGO_TARGET_DIR:-target}"

cargo build $FLAG -p folio-app
if [ "$WORKER" = 1 ]; then
    # sherpa-onnx's prebuilt libraries live outside the worker's target dir; after a restored cache (issue #64)
    sh tools/ci/sherpa-prebuilt.sh "$TARGET/worker"
    cargo build --release --manifest-path crates/meeting-worker/Cargo.toml --no-default-features --features metal --target-dir "$TARGET/worker"
fi
if [ "$LLM" = 1 ]; then
    cargo build --release -p folio-llm-worker
fi

APP="$TARGET/$PROFILE/$NAME.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$TARGET/$PROFILE/folio" "$APP/Contents/MacOS/folio"
if [ "$WORKER" = 1 ]; then
    cp "$TARGET/worker/release/folio-meeting-worker" "$APP/Contents/MacOS/"
fi
if [ "$LLM" = 1 ]; then
    cp "$TARGET/release/folio-llm-worker" "$APP/Contents/MacOS/"
    tools/llama/fetch.sh "$APP/Contents/MacOS/llama" "$APP/Contents/Resources/LICENSE-llama.cpp"
fi
sed -e "s/@VERSION@/$VERSION/g" -e "s/@BUILD@/$BUILD/g" -e "s/@BUNDLE_ID@/$ID/g" -e "s/@APP_NAME@/$NAME/g" tools/macos/Info.plist > "$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist"
# The icon: folio.icns (macOS 11-15) and Assets.car (macOS 26+, needs Xcode 26), see tools/macos/icons.sh.
tools/macos/icons.sh "$APP" "$TARGET/icons"
cp LICENSE THIRD-PARTY-NOTICES.md "$APP/Contents/Resources/"
if [ -n "${MACOS_SIGN_IDENTITY:-}" ]; then
    # Inside out, each executable with the hardened runtime and a secure timestamp, as notarisation
    # requires: https://developer.apple.com/documentation/security/resolving-common-notarization-issues
    # (no --deep: https://developer.apple.com/documentation/xcode/creating-distribution-signed-code-for-the-mac).
    ENT=tools/macos/entitlements.plist
    if [ -f "$APP/Contents/MacOS/folio-meeting-worker" ]; then
        codesign --force --options runtime --timestamp --entitlements "$ENT" --sign "$MACOS_SIGN_IDENTITY" "$APP/Contents/MacOS/folio-meeting-worker"
    fi
    # Quill's engine: llama-server and its libraries (not the version links), then the worker; no entitlements
    if [ -d "$APP/Contents/MacOS/llama" ]; then
        for f in "$APP/Contents/MacOS/llama/"*; do
            [ -L "$f" ] || codesign --force --options runtime --timestamp --sign "$MACOS_SIGN_IDENTITY" "$f"
        done
    fi
    if [ -f "$APP/Contents/MacOS/folio-llm-worker" ]; then
        codesign --force --options runtime --timestamp --sign "$MACOS_SIGN_IDENTITY" "$APP/Contents/MacOS/folio-llm-worker"
    fi
    codesign --force --options runtime --timestamp --entitlements "$ENT" --sign "$MACOS_SIGN_IDENTITY" "$APP"
    codesign --verify --strict --verbose=2 "$APP"
else
    codesign --force --deep --sign - "$APP"
fi
echo "Built $APP"

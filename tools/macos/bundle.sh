#!/bin/sh
# Builds Folio.app on macOS: the app, the meeting worker (whisper.cpp with Metal) next to it, and the
# Info.plist that gives the microphone and system-audio permission prompts their text.
#
#   tools/macos/bundle.sh                 release build -> target/release/Folio.app
#   PROFILE=debug tools/macos/bundle.sh   debug build   -> target/debug/Folio.app (bundle id app.folio.dev)
#   CHANNEL=nightly tools/macos/bundle.sh Nightly: "Folio Nightly.app", bundle id app.folio.nightly (installs beside Folio)
#   WORKER=0 tools/macos/bundle.sh        without the meeting worker (Meetings then says it cannot record)
#
# Needs Xcode (or its command line tools), Rust, and for the worker CMake (`brew install cmake`).
# The bundle is signed ad hoc: enough to run it on this Mac; not notarised.
set -eu
cd "$(dirname "$0")/../.."
PROFILE="${PROFILE:-release}"
WORKER="${WORKER:-1}"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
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
    cargo build --release --manifest-path crates/meeting-worker/Cargo.toml --no-default-features --features metal --target-dir "$TARGET/worker"
fi

APP="$TARGET/$PROFILE/$NAME.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$TARGET/$PROFILE/folio" "$APP/Contents/MacOS/folio"
if [ "$WORKER" = 1 ]; then
    cp "$TARGET/worker/release/folio-meeting-worker" "$APP/Contents/MacOS/"
fi
sed -e "s/@VERSION@/$VERSION/g" -e "s/@BUNDLE_ID@/$ID/g" -e "s/@APP_NAME@/$NAME/g" tools/macos/Info.plist > "$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist"
codesign --force --deep --sign - "$APP"
echo "Built $APP"

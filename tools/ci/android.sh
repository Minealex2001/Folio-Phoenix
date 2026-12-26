#!/usr/bin/env bash
# Folio for Android on an emulator, against a real Folio Cloud on this machine: installs both APKs, touches the
# screen (android/app/src/androidTest) and brings the pictures. Used by .github/workflows/ci.yml, job `android`.
#   tools/ci/android.sh <where the pictures go>
# Needs: an emulator already started, `cargo build -p folio-cloud` and
# `./gradlew :app:assembleDebug :app:assembleDebugAndroidTest -Pfolio.abis=x86_64`.
set -euo pipefail
out="$1"
mkdir -p "$out"
apk=android/app/build/outputs/apk
data=$(mktemp -d)
"${CARGO_TARGET_DIR:-target}/debug/folio-cloud" --dev --listen 127.0.0.1:8787 --data-dir "$data" > "$out/server.txt" 2>&1 &
srv=$!
trap 'kill $srv 2>/dev/null || true; rm -rf "$data"; timeout 20 adb emu kill >/dev/null 2>&1 || true' EXIT

# Nothing here waits for ever: a phone that does not start is said at once.
timeout 180 adb wait-for-device || { echo "the emulator did not start"; exit 1; }
timeout 300 bash -c 'until [ "$(adb shell getprop sys.boot_completed | tr -d "\r")" = 1 ]; do sleep 2; done'
adb shell settings put system screen_off_timeout 1800000
adb shell settings put secure show_ime_with_hard_keyboard 1
adb shell input keyevent 82
adb reverse tcp:8787 tcp:8787
echo "started: $(date +%T)"
timeout 180 adb install -r -t "$apk/debug/app-debug.apk"
timeout 120 adb install -r -t "$apk/androidTest/debug/app-debug-androidTest.apk"
adb logcat -c || true
ok=0
# The test runs in the phone by itself and leaves its result there: the connection to an emulator can drop halfway
# (2026-12-26, "device offline" with the test still running), and that says nothing about Folio.
far=/data/local/tmp/folio-test.txt
adb shell "rm -f $far; nohup am instrument -w -r app.folio.nightly.test/androidx.test.runner.AndroidJUnitRunner > $far 2>&1 &"
for _ in $(seq 120); do
    sleep 5
    # (the way to the server goes with the connection)
    timeout 20 adb reverse tcp:8787 tcp:8787 > /dev/null 2>&1 || { echo "no connection to the phone, trying again"; continue; }
    timeout 20 adb pull "$far" "$out/test.txt" > /dev/null 2>&1 || continue
    if grep -q '^INSTRUMENTATION_CODE' "$out/test.txt"; then break; fi
done
cat "$out/test.txt" || true
grep -q '^OK (' "$out/test.txt" && ok=1
echo "done: $(date +%T)"
timeout 60 adb pull /sdcard/Android/data/app.folio.nightly/files "$out/pictures" || true
timeout 60 adb logcat -d -v time '*:W' > "$out/logcat.txt" || true
if [ $ok != 1 ]; then grep -A30 "FATAL EXCEPTION" "$out/logcat.txt" | head -60; exit 1; fi

#!/usr/bin/env bash
# Will phones take this APK? `tools/ci/android-signed.sh <apk>`.
# - Signed with Folio's key, the one of crates/cloud-server/android-cert.txt: with any other, Android would not install it over
#   the one people have.
# - Without the permissions for which Play Protect blocks what is downloaded from the web
#   (https://developers.google.com/android/play-protect/warning-dev-guidance). Also those a library brings.
set -euo pipefail
here=$(cd "$(dirname "$0")/../.." && pwd)
want=$(grep -v '^#' "$here/crates/cloud-server/android-cert.txt" | head -n 1 | tr -d ': \r' | tr 'A-F' 'a-f')
tools=$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -n 1)
got=$("$tools/apksigner" verify --print-certs "$1" | sed -n 's/.*certificate SHA-256 digest: *//p' | sort -u)
[ "${#want}" = 64 ] && [ "$got" = "$want" ] || { echo "::error::$1 is signed with «$got», not with Folio's key"; exit 1; }
echo "ok: signed with Folio's key"
names=$("$tools/aapt2" dump xmltree --file AndroidManifest.xml "$1")
[ -n "$names" ] || { echo "::error::the manifest of $1 cannot be read"; exit 1; }
if grep -E 'RECEIVE_SMS|READ_SMS|BIND_NOTIFICATION_LISTENER_SERVICE|BIND_ACCESSIBILITY_SERVICE' <<< "$names"; then
  echo "::error::Play Protect would block $1: it names one of the permissions above"; exit 1
fi
echo "ok: nothing that Play Protect blocks"

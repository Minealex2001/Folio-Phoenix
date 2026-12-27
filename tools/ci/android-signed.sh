#!/usr/bin/env bash
# Is this APK signed with Folio's key, the one of crates/cloud-server/android-cert.txt? `tools/ci/android-signed.sh <apk>`.
# Signed with any other, Android would not install it over the one people have.
set -euo pipefail
here=$(cd "$(dirname "$0")/../.." && pwd)
want=$(grep -v '^#' "$here/crates/cloud-server/android-cert.txt" | head -n 1 | tr -d ': \r' | tr 'A-F' 'a-f')
tools=$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -n 1)
got=$("$tools/apksigner" verify --print-certs "$1" | sed -n 's/.*certificate SHA-256 digest: *//p' | sort -u)
[ "${#want}" = 64 ] && [ "$got" = "$want" ] || { echo "::error::$1 is signed with «$got», not with Folio's key"; exit 1; }
echo "ok: signed with Folio's key"

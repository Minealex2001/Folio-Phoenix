#!/bin/sh
# Makes sure sherpa-onnx-sys's build script runs again when the prebuilt libraries it points the linker at are
# gone (issue #64). Run it before `cargo build --manifest-path crates/meeting-worker/Cargo.toml --target-dir <dir>`.
#
# Why: sherpa-onnx-sys downloads its prebuilt libraries into `<first ancestor of OUT_DIR named "target">/
# sherpa-onnx-prebuilt`, which for `--target-dir target/worker` is `target/sherpa-onnx-prebuilt`, outside the
# worker's target dir. Swatinem/rust-cache keeps that folder's directories but deletes every file in it (its
# cleanTargetDir walks into any folder that is not a profile), so a restored cache has
# `sherpa-onnx-v<ver>-<platform>/lib/` empty, without the archive. It also drops the shared libraries the script
# copies into the profile dir, but keeps the script's recorded output, and the script only reruns when
# SHERPA_ONNX_LIB_DIR, SHERPA_ONNX_ARCHIVE_DIR or DOCS_RS change: the link fails with «unable to find library
# -lsherpa-onnx-c-api» (Linux, shared) or «could not find native static library `sherpa-onnx-c-api`» (macOS,
# static, once its rlib is rebuilt).
# Two things are needed (issue #68): remove the emptied folder, because the script reuses any existing `lib/`
# folder without looking inside and would not download again, and `cargo clean -p sherpa-onnx-sys`, which drops
# the recorded output so the script runs. With the libraries in place nothing is cleaned and nothing is downloaded.
#
# Usage: tools/ci/sherpa-prebuilt.sh <worker target dir>      (release profile; from the repository root)
set -eu
TD="$1"
MANIFEST=crates/meeting-worker/Cargo.toml

# The version the worker pins (sherpa-onnx-sys follows sherpa-onnx), read from the worker's lockfile so this keeps up.
VER=$(awk '/^name = "sherpa-onnx-sys"$/ { getline; gsub(/[^0-9.]/, ""); print; exit }' crates/meeting-worker/Cargo.lock)
[ -n "$VER" ] || { echo "sherpa-prebuilt: sherpa-onnx-sys is not in crates/meeting-worker/Cargo.lock" >&2; exit 1; }

# Where the build script puts the archive: CARGO_TARGET_DIR if set, else the deepest folder named "target" in
# the target dir's path (the first one walking up from OUT_DIR), else the target dir itself.
ROOT=$(printf '/%s\n' "$TD" | sed -n 's#^\(.*/target\)\(/.*\)\{0,1\}$#\1#p' | sed 's#^/##')
ROOT="${CARGO_TARGET_DIR:-${ROOT:-$TD}}"

# Nothing built yet (cold cache): the script will run anyway.
if ! ls -d "$TD"/release/build/sherpa-onnx-sys* >/dev/null 2>&1; then
  echo "sherpa-prebuilt: sherpa-onnx-sys not built yet in $TD"
  exit 0
fi

ok=no
for lib in "$ROOT"/sherpa-onnx-prebuilt/sherpa-onnx-v"$VER"-*/lib; do
  [ -d "$lib" ] && [ -n "$(ls -A "$lib")" ] && ok=yes
done
# Linux links the shared libraries, which the script also copies next to the worker (Windows builds in C:\fmw
# through x.ps1: no "target" above it, so they stay in OUT_DIR, which its cache keeps whole).
if [ "$ok" = yes ] && [ "$(uname -s)" = Linux ]; then
  [ -f "$TD/release/libsherpa-onnx-c-api.so" ] && [ -f "$TD/release/libonnxruntime.so" ] || ok=no
fi

if [ "$ok" = yes ]; then
  echo "sherpa-prebuilt: sherpa-onnx $VER libraries in place under $ROOT/sherpa-onnx-prebuilt"
else
  echo "sherpa-prebuilt: sherpa-onnx $VER libraries missing; its build script will download them again"
  rm -rf "$ROOT"/sherpa-onnx-prebuilt/sherpa-onnx-v"$VER"-*
  cargo clean --release -p sherpa-onnx-sys --manifest-path "$MANIFEST" --target-dir "$TD"
fi

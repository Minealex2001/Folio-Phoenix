#!/usr/bin/env bash
# The tests of some packages, with what `cargo test $PACKAGES --no-run` has already built: tools/ci/tests-of.sh -p <package>…
# `cargo test -p …` by itself is another choice of packages: cargo turns on fewer features in what they share, and builds
# hundreds of crates again (174 on 2026-12-29). So cargo is asked for the same packages, and only.sh runs those wanted.
set -euo pipefail
cd "$(dirname "$0")/../.."
ONLY=$(printf '%s ' "$@" | sed 's/-p //g')
ONLY_RAN=$(mktemp)
export ONLY ONLY_RAN
host=$(rustc -vV | sed -n 's/^host: //p' | tr 'a-z-' 'A-Z_')
export "CARGO_TARGET_${host}_RUNNER=$PWD/tools/ci/only.sh"
# shellcheck disable=SC2086
cargo test $PACKAGES
# Not a green for having run nothing.
for p in $ONLY; do
  grep -qx "$p" "$ONLY_RAN" || { echo "::error::no test program of $p was run"; exit 1; }
done
rm -f "$ONLY_RAN"

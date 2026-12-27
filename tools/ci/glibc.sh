#!/usr/bin/env bash
# Can Linux distributions that are not the newest open these programs? `tools/ci/glibc.sh <program or folder>…`
# A program built on a newer system asks for its C library and does not start on an older one. The most that
# Folio may ask for is Ubuntu 24.04's (glibc 2.39, libstdc++ 3.4.33), so it is built there and not on
# `ubuntu-latest`, which moves on by itself.
set -euo pipefail
GLIBC=2.39 GLIBCXX=3.4.33
looked=0 bad=0
while IFS= read -r f; do
  head -c 4 "$f" | grep -q ELF || continue
  looked=$((looked + 1))
  symbols=$(objdump -T "$f")
  for want in "GLIBC $GLIBC" "GLIBCXX $GLIBCXX"; do
    set -- $want
    most=$(grep -oE "\b$1_[0-9.]+" <<< "$symbols" | cut -d_ -f2 | sort -V | tail -n 1 || true)
    [ -n "$most" ] || continue
    if [ "$(printf '%s\n%s\n' "$most" "$2" | sort -V | tail -n 1)" != "$2" ]; then
      echo "::error::$f asks for $1 $most; the most it may ask for is $2"; bad=1
    fi
  done
done < <(find "$@" -type f)
[ $looked -gt 0 ] || { echo "::error::no programs under $*"; exit 1; }
[ $bad = 0 ] || exit 1
echo "ok: $looked programs, nothing newer than glibc $GLIBC and libstdc++ $GLIBCXX"

#!/usr/bin/env bash
# What cargo runs each test program with in tests-of.sh: only those of the packages in ONLY; the rest are left built.
if [ -n "${CARGO_PKG_NAME:-}" ]; then
  case " $ONLY " in *" $CARGO_PKG_NAME "*) echo "$CARGO_PKG_NAME" >> "$ONLY_RAN" ;; *) echo "(not here: $CARGO_PKG_NAME)"; exit 0 ;; esac
fi
exec "$@"

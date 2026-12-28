#!/usr/bin/env bash
# «Calendario del sistema» on Linux, end to end against a real Evolution Data Server: the ignored test
# `real_eds_round_trip` writes a local calendar with invented events into a throwaway profile and reads it
# back through syscal/linux.rs. Run it inside a private session bus:
#
#   tools/ci/eds_round_trip.sh
#
# Never touches the real HOME: everything EDS reads or writes lives in a temporary directory. The private
# bus (dbus-run-session) is started here, after HOME and the XDG_* directories are set, because the
# services the bus starts (the source registry, the calendar factory) inherit the bus daemon's environment,
# not the test's.
set -euo pipefail

# Cargo and rustup keep their files under the real HOME: pin them before it changes.
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"

scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
export FOLIO_EDS_TEST_DIR="$scratch"
export HOME="$scratch/home" XDG_CONFIG_HOME="$scratch/config" XDG_DATA_HOME="$scratch/data" \
  XDG_CACHE_HOME="$scratch/cache" XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-$scratch/run}"
mkdir -p "$HOME" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME"
mkdir -p -m 700 "$scratch/run"
# Another language than the developer's would change the calendar names EDS gives back.
export LANG=C.UTF-8 LC_ALL=C.UTF-8 LANGUAGE=

dbus-run-session -- cargo test ${PACKAGES:--p folio-app} --bin folio -- --ignored --nocapture real_eds_round_trip

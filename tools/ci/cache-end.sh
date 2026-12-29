#!/usr/bin/env bash
# The last step of a job that saves a cache: the crates as they were downloaded are taken out of it. Cargo brings them again
# in seconds, and each cache had its own copy of the same ones.
rm -rf "${CARGO_HOME:-$HOME/.cargo}/registry/cache" || true

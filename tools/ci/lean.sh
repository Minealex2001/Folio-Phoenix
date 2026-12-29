#!/usr/bin/env bash
# Before Swatinem/rust-cache, in the jobs that build with the dev profile: no line numbers for the crates of others, which
# are nearly all a cache holds (about 40 % smaller). Ours keep theirs, for the crash reports. Only in CI: the file is not in git.
# rust-cache counts it in the name of the cache. https://doc.rust-lang.org/cargo/reference/config.html#profile
set -euo pipefail
mkdir -p .cargo
printf '[profile.dev.package."*"]\ndebug = false\n' > .cargo/config.toml

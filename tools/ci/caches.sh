#!/usr/bin/env bash
# GitHub keeps 10 GB of caches for the repository and throws out whatever has gone longest without being read. Each time a
# Cargo.toml or Cargo.lock changes, every job saves another one, and the ones before stay a week for nothing: Windows' and
# macOS' were thrown out before being read once (2026-12-29). This leaves the newest of each job.
# `tools/ci/caches.sh` says what there is; with `clean`, it deletes. Needs GH_TOKEN (actions: write to delete).
# https://docs.github.com/en/rest/actions/cache
set -euo pipefail
list=$(mktemp)
for p in 1 2 3; do
  gh api "repos/$GITHUB_REPOSITORY/actions/caches?per_page=100&page=$p&sort=created_at&direction=desc" \
    --jq '.actions_caches[] | [.id, .size_in_bytes, .ref, .created_at, .key] | @tsv' >> "$list"
done
python3 - "$list" <<'P' > "$list.old"
import sys
seen, new, old = set(), 0, 0
for line in open(sys.argv[1]):
    id, size, ref, at, key = line.rstrip("\n").split("\t")
    # rust-cache: v0-rust-<job>-<system>-<hash of the compiler>-<hash of the Cargo files>. The rest is left alone.
    whose = (ref, key.rsplit("-", 2)[0]) if key.startswith("v0-rust-") else id
    was = whose in seen
    seen.add(whose)
    mb = int(size) >> 20
    if was: old += mb; print(id)
    else: new += mb
    print(f"{'old' if was else '   '} {mb:6} MB  {at}  {ref}  {key}", file=sys.stderr)
print(f"in use: {new} MB; old: {old} MB; GitHub keeps 10240 MB", file=sys.stderr)
P
if [ "${1:-}" = clean ]; then
  while read -r id; do gh api -X DELETE "repos/$GITHUB_REPOSITORY/actions/caches/$id" || echo "::warning::the cache $id was not deleted"; done < "$list.old"
fi
rm -f "$list" "$list.old"

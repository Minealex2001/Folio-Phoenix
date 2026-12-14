#!/usr/bin/env bash
# Signs and publishes the update index the apps read (crates/update, docs/ACTUALIZACIONES.md), with an
# entry for every installer found in dist/. Used by release.yml twice: by `publish` (Windows and Linux,
# and macOS if it was ready) and by `publish-macos` when the macOS build finishes later.
# Without the secret the release is still published; installed apps just are not told about it.
# Secrets in Actions: https://docs.github.com/en/actions/security-for-github-actions/security-guides/using-secrets-in-github-actions
# Inputs (environment): FOLIO_UPDATE_SIGNING_KEY, CHANNEL, BASE, NIGHTLY_VERSION, GH_TOKEN,
# GITHUB_REPOSITORY, GITHUB_SHA.
set -eu

if [ -z "${FOLIO_UPDATE_SIGNING_KEY:-}" ]; then
  echo "::notice::Secret FOLIO_UPDATE_SIGNING_KEY is not set: the release is published but no update index is signed, so installed Folios will not see it."
  exit 0
fi
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
if [ "$CHANNEL" = nightly ]; then TAG=nightly; VERSION="$NIGHTLY_VERSION"; elif [ "$CHANNEL" = beta ]; then TAG="v$VERSION-beta"; else TAG="v$VERSION"; fi
BASE_URL="https://github.com/$GITHUB_REPOSITORY/releases/download/$TAG"
cargo build --release -p folio-sign
SIGN=target/release/folio-sign
NOTES="$RUNNER_TEMP/notes.txt"
printf '%s\n' "Sin firma de código: Windows avisa de editor desconocido; en macOS, ver docs/INSTALAR_EN_MAC.md." > "$NOTES"
ASSETS=""
add() { # platform file
  if [ -f "dist/$2" ]; then ASSETS="$ASSETS --asset $1=dist/$2=$BASE_URL/$2"; else echo "::warning::$2 is missing: no $1 update in the index"; fi
}
add windows-x86_64 "$BASE-windows-x64-setup.exe"
add macos-aarch64 "$BASE-macos-arm64.app.zip"
add linux-x86_64 "$BASE-linux-x86_64.AppImage"
# shellcheck disable=SC2086
"$SIGN" index --channel "$CHANNEL" --version "$VERSION" --notes-file "$NOTES" \
  --published-ms "$(date -u +%s)000" --date "$(date -u +%Y-%m-%dT%H:%M:%SZ)" $ASSETS --out "$RUNNER_TEMP/index.json"
mkdir -p index
"$SIGN" sign --index "$RUNNER_TEMP/index.json" --out "index/folio-update-$CHANNEL.json"
# One pre-release holds the three index files. https://cli.github.com/manual/gh_release_create
gh release view update-index >/dev/null 2>&1 || gh release create update-index --prerelease --target "$GITHUB_SHA" \
  --title "Índices de actualización" --notes "Listas firmadas que leen las apps para buscar actualizaciones. No son versiones: no instalar nada de aquí."
# https://cli.github.com/manual/gh_release_upload
gh release upload update-index "index/folio-update-$CHANNEL.json" --clobber

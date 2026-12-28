#!/usr/bin/env bash
# Signs and publishes the update index the apps read (crates/update, docs/ACTUALIZACIONES.md), with an
# entry for every installer found in dist/. Run by tools/ci/publish.sh each time a system's installers
# are published, with every installer the release holds by then.
# Without the secret the release is still published; installed apps just are not told about it.
# Secrets in Actions: https://docs.github.com/en/actions/security-for-github-actions/security-guides/using-secrets-in-github-actions
# The server has lists of its own (`folio-cloud-update-<channel>.json`), signed only when its files are published.
# Inputs (environment): SERVER, FOLIO_UPDATE_SIGNING_KEY, ANDROID_SIGNED, CHANNEL, BASE, NIGHTLY_VERSION, GH_TOKEN,
# GITHUB_REPOSITORY, GITHUB_SHA.
set -eu

if [ -z "${FOLIO_UPDATE_SIGNING_KEY:-}" ]; then
  echo "::notice::Secret FOLIO_UPDATE_SIGNING_KEY is not set: the release is published but no update index is signed, so installed Folios will not see it."
  exit 0
fi
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
if [ "$CHANNEL" = nightly ]; then TAG=nightly; VERSION="$NIGHTLY_VERSION"; elif [ "$CHANNEL" = beta ]; then TAG="v$VERSION-beta"; else TAG="v$VERSION"; fi
BASE_URL="https://github.com/$GITHUB_REPOSITORY/releases/download/$TAG"
SIGN=target/release/folio-sign
# Compiled once for the whole Release (release.yml: signer). An artifact loses its permission to run.
if [ -f "$SIGN" ]; then chmod +x "$SIGN"; else cargo build --release -p folio-sign; fi
NOTES="$RUNNER_TEMP/notes.txt"
# What the app shows: the changes section of the release notes publish.sh wrote (the release already
# exists here), without the download notes above it, which only matter on the GitHub page.
# https://cli.github.com/manual/gh_release_view
gh release view "$TAG" --json body -q .body | sed -n '/^## Cambios/,$p' > "$NOTES"
[ -s "$NOTES" ] || echo "::warning::$TAG has no changes section: the update index has no notes"
mkdir -p index
make() { # name of the list, its assets
  # shellcheck disable=SC2086
  "$SIGN" index --channel "$CHANNEL" --version "$VERSION" --notes-file "$NOTES" \
    --published-ms "$(date -u +%s)000" --date "$(date -u +%Y-%m-%dT%H:%M:%SZ)" $2 --out "$RUNNER_TEMP/index.json"
  "$SIGN" sign --index "$RUNNER_TEMP/index.json" --out "index/$1-$CHANNEL.json"
}
ASSETS=""
add() { # platform file
  if [ -f "dist/$2" ]; then ASSETS="$ASSETS --asset $1=dist/$2=$BASE_URL/$2"; else echo "::warning::$2 is missing: no $1 update in the index"; fi
}
add windows-x86_64 "$BASE-windows-x64-setup.exe"
add macos-aarch64 "$BASE-macos-arm64.app.zip"
add linux-x86_64 "$BASE-linux-x86_64.AppImage"
# Android installs a version only over one signed with the same key: without the owner's, phones are not told.
if [ "${ANDROID_SIGNED:-}" = true ]; then add android-aarch64 "$BASE-android-arm64.apk"; fi
if [ -n "$ASSETS" ]; then
  make folio-update "$ASSETS"
else
  # Only the server, or an APK phones are not told of: the index stays as it was.
  echo "::notice::No installer of this version yet: the update index is not touched."
fi
ASSETS=""
if [ "${SERVER:-}" = true ]; then
  add cloud-linux-x86_64 folio-cloud-linux-amd64.tar.gz
  add cloud-linux-aarch64 folio-cloud-linux-arm64.tar.gz
  add cloud-windows-x86_64 folio-cloud-windows-x64.zip
fi
if [ -n "$ASSETS" ]; then make folio-cloud-update "$ASSETS"; fi
[ -n "$(ls index)" ] || exit 0
# One pre-release holds all of them. https://cli.github.com/manual/gh_release_create
gh release view update-index >/dev/null 2>&1 || gh release create update-index --prerelease --target "$GITHUB_SHA" \
  --title "Índices de actualización" --notes "Listas firmadas que leen las apps para buscar actualizaciones. No son versiones: no instalar nada de aquí."
# https://cli.github.com/manual/gh_release_upload
gh release upload update-index index/*.json --clobber

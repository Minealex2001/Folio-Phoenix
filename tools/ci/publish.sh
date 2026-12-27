#!/usr/bin/env bash
# Publishes one system's installers as soon as its build finishes (release.yml: publish-windows,
# publish-linux, publish-macos; then publish-android and publish-cloud, the APK and the server).
# The first one to arrive creates the channel's release for this commit (a nightly replaces
# the previous one); the rest add their files to it. The jobs run one at a time
# (a queued concurrency group), so two of them never create or index at once.
# Each one sums and indexes every installer on the release, its own and those already there.
# A run of only some systems (SISTEMAS, release.yml) that replaces a nightly of an older commit keeps the
# other systems' installers of that nightly; the update index lists only this version's (update-index.sh).
# Inputs (environment): CHANNEL, BASE, NIGHTLY_VERSION, SISTEMAS, FOLIO_UPDATE_SIGNING_KEY, GH_TOKEN,
# GITHUB_REPOSITORY, GITHUB_SHA; dist/ holds this system's installers. Needs full history and tags.
set -eu

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
if [ "$CHANNEL" = nightly ]; then TAG=nightly; elif [ "$CHANNEL" = beta ]; then TAG="v$VERSION-beta"; else TAG="v$VERSION"; fi
MINE=$(cd dist && ls)
# Without that tag, gh writes GitHub's error where the commit would go.
NOW=$(gh api "repos/$GITHUB_REPOSITORY/commits/$TAG" -q .sha 2>/dev/null) || NOW=""

if [ -n "$NOW" ] && [ "$NOW" != "$GITHUB_SHA" ] && git merge-base --is-ancestor "$GITHUB_SHA" "$NOW" 2>/dev/null; then
  echo "::notice::$TAG already points to a newer commit: this build is not published"
  exit 0
fi

if [ "$NOW" != "$GITHUB_SHA" ]; then
  # GitHub refuses a release of a commit whose workflows are not master's (403; https://docs.github.com/en/rest/releases/releases,
  # «Create a release»). Asked here, before anything is deleted: the release that people download stays.
  git fetch -q origin master
  if ! git diff --quiet "$GITHUB_SHA" FETCH_HEAD -- .github/workflows; then
    echo "::error::master changed .github/workflows while this was being built, and GitHub does not let it be published. The previous version stays; run Release again."
    exit 1
  fi
  # First system of this commit: notes, then the release.
  if [ "$CHANNEL" = nightly ]; then
    PREV=$NOW
  else
    # The newest earlier v* tag behind this commit (beta or stable).
    PREV=$(git tag --list 'v*' --merged HEAD --sort=-v:refname | grep -vx "v$VERSION\(-beta\)\?" | head -n 1 || true)
  fi
  KEPT=""
  if [ "$CHANNEL" = nightly ] && [ -n "$NOW" ]; then
    for s in windows macos linux android cloud; do
      case "${SISTEMAS:-windows macos linux android cloud}" in *"$s"*) continue ;; esac
      # The server has files for Windows and Linux too: folio-cloud-windows-x64.zip.
      if [ "$s" = cloud ]; then p="folio-cloud-*"; else p="Folio-*-$s-*"; fi
      # https://cli.github.com/manual/gh_release_download
      if gh release download nightly -D dist -p "$p" 2>/dev/null; then KEPT="$KEPT $s"; fi
    done
  fi
  N="$RUNNER_TEMP/notes.md"
  {
    echo "Sin firma de código: Windows avisa de editor desconocido; en macOS, ver docs/INSTALAR_EN_MAC.md."
    echo "Comprueba las descargas con \`SHA256SUMS\`."
    echo "Cada sistema se añade a esta versión cuando termina de compilarse: si falta el tuyo, aún no ha terminado."
    echo "\`folio-cloud-*\` es el servidor, no la aplicación:"
    echo "- Con Docker (un NAS): importa \`folio-cloud-docker-amd64.tar\` (o \`-arm64\`) y pega \`folio-cloud-docker-propio-compose.yml\`."
    echo "- Sin Docker, como servicio: \`folio-cloud-linux-*.tar.gz\` y \`folio-cloud-windows-x64.zip\`. No son imágenes de Docker."
    [ -z "$KEPT" ] || echo "Sin compilar en esta versión, se quedan los de la Nightly anterior:$KEPT."
    echo
    if [ -n "$PREV" ] && [ "$CHANNEL" = nightly ]; then
      echo "## Cambios desde la Nightly anterior"
      git log --no-merges --pretty='- %s (%h)' "$PREV..HEAD"
    elif [ -n "$PREV" ]; then
      echo "## Cambios desde $(git describe --tags --always "$PREV" 2>/dev/null || echo "$PREV")"
      git log --no-merges --pretty='- %s (%h)' "$PREV..HEAD"
    else
      echo "## Cambios (últimos 50)"
      git log --no-merges --pretty='- %s (%h)' -n 50
    fi
  } > "$N"
  cat "$N"
  (cd dist && sha256sum -- * > SHA256SUMS && cat SHA256SUMS)
  SHORT=$(git rev-parse --short HEAD)
  # https://cli.github.com/manual/gh_release_create
  if [ "$CHANNEL" = nightly ]; then
    gh release delete nightly --cleanup-tag -y || true
    gh release create nightly dist/* --prerelease --target "$GITHUB_SHA" --title "Folio Nightly $NIGHTLY_VERSION ($SHORT)" --notes-file "$N"
  elif [ "$CHANNEL" = beta ]; then
    gh release create "$TAG" dist/* --prerelease --target "$GITHUB_SHA" --title "Folio $VERSION (Beta)" --notes-file "$N"
  else
    gh release create "$TAG" dist/* --target "$GITHUB_SHA" --title "Folio $VERSION" --notes-file "$N"
  fi
else
  # The release exists: bring the other systems' installers for the sums and the index, then add ours.
  # https://cli.github.com/manual/gh_release_download
  gh release download "$TAG" -D dist --skip-existing
  rm -f dist/SHA256SUMS
  (cd dist && sha256sum -- * > SHA256SUMS && cat SHA256SUMS)
  # https://cli.github.com/manual/gh_release_upload
  # shellcheck disable=SC2086
  (cd dist && gh release upload "$TAG" $MINE SHA256SUMS --clobber)
fi

# The server's files have no version in their name: only the run that made them says that they are of this one.
case "$MINE" in *folio-cloud-*) SERVER=true ;; *) SERVER=false ;; esac
SERVER=$SERVER bash tools/ci/update-index.sh

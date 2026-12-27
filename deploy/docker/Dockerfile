# syntax=docker/dockerfile:1
# The Folio Cloud server. From the root of the repository:
#   docker build -f deploy/docker/Dockerfile -t folio-cloud .
# One static program, Cloudflare's for its tunnels, Folio in the browser, and nothing else: no shell, no packages to keep up to date. As it is, a server of one's own
# (deploy/propio); `--target public`, Folio's, set up the same way. compose.yml here is the long way, with Caddy.

ARG RUST_IMAGE=rust:1-alpine
ARG WEB_IMAGE=rust:1-bookworm
# What the server and the page say they are; without it, the version in Cargo.toml.
ARG FOLIO_VERSION=
FROM ${RUST_IMAGE} AS build
# For SQLCipher and its OpenSSL, built from source.
RUN apk add --no-cache musl-dev gcc make perl linux-headers
WORKDIR /src
COPY . .
ARG FOLIO_VERSION
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target \
    cargo build --locked --release -p folio-cloud && cp target/release/folio-cloud /folio-cloud
# The folders a new volume takes its owner from.
RUN mkdir -p /out/data /out/backups /out/copias /out/tmp && chmod 700 /out/data /out/backups /out/copias && chmod 1777 /out/tmp

# Cloudflare's program for its tunnels (Apache-2.0), for whoever has the name there and cannot open ports: the server
# runs it only then (crates/cloud-server/src/home/tunnel.rs). To update it: the version and the sums its release says
# (github.com/cloudflare/cloudflared/releases). One static program too.
FROM ${RUST_IMAGE} AS tunnel
ARG TARGETARCH
ARG CLOUDFLARED=2026.12.2
RUN set -eu; \
    get() { for n in 1 2 3 4 5; do wget -qO "$1" "$2" && return 0; sleep $((n * 4)); done; return 1; }; \
    case "$TARGETARCH" in \
      amd64) sum=758796d8fdea3c095a6899865e50a7a80b99d12d63a6e0e881ac14dcb1da51c2 ;; \
      arm64) sum=4dcab96c353485a9b7f3919c2762f2875560553469460c821a696b6f16e2d947 ;; \
      *) echo "no cloudflared for $TARGETARCH"; exit 1 ;; \
    esac; \
    mkdir -p /out/usr/local/bin /out/usr/share/licenses/cloudflared /out/etc/ssl/certs; \
    get /out/usr/local/bin/cloudflared "https://github.com/cloudflare/cloudflared/releases/download/$CLOUDFLARED/cloudflared-linux-$TARGETARCH"; \
    get /out/usr/share/licenses/cloudflared/LICENSE "https://raw.githubusercontent.com/cloudflare/cloudflared/$CLOUDFLARED/LICENSE"; \
    echo "$sum  /out/usr/local/bin/cloudflared" | sha256sum -c -; \
    echo "58d1e17ffe5109a7ae296caafcadfdbe6a7d176f0bc4ab01e12a689b0499d8bd  /out/usr/share/licenses/cloudflared/LICENSE" | sha256sum -c -; \
    chmod 755 /out/usr/local/bin/cloudflared; \
    cp /etc/ssl/certs/ca-certificates.crt /out/etc/ssl/certs/

# Folio in the browser (docs/FOLIO_WEB.md): the same files whatever the server's processor.
FROM --platform=$BUILDPLATFORM ${WEB_IMAGE} AS web
RUN apt-get update && apt-get install -y --no-install-recommends clang && rustup target add wasm32-unknown-unknown
WORKDIR /src
COPY . .
ARG FOLIO_VERSION
# Caches of its own: this stage is built at the same time as the first one, and what keeps two cargos apart is outside them.
RUN --mount=type=cache,target=/usr/local/cargo/registry,id=folio-web-crates --mount=type=cache,target=/src/target,id=folio-web \
    v=$(sed -n '/^name = "wasm-bindgen"$/{n;s/version = "\(.*\)"/\1/p}' Cargo.lock) && \
    cargo install wasm-bindgen-cli --version "$v" --locked --target-dir /tmp/wb && tools/web/build.sh /out/web

FROM scratch AS home
COPY --from=build /folio-cloud /usr/local/bin/folio-cloud
COPY --from=tunnel /out/ /
COPY --from=web /out/ /
COPY --from=build --chown=10001:10001 /out/ /
# It starts as root to make its folders its own, and gives it up before opening a port (crates/cloud-server/src/home/start.rs).
VOLUME ["/data", "/copias"]
# 23650: Folio. 23651: the administration panel, never open to the internet.
EXPOSE 23650 23651
LABEL org.opencontainers.image.source=https://github.com/Minealex2001/Folio-Phoenix org.opencontainers.image.title="Folio Cloud"
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 CMD ["/usr/local/bin/folio-cloud", "health"]
ENTRYPOINT ["/usr/local/bin/folio-cloud"]
CMD ["home"]

# Folio's own server (`--target public`): the same, with its plans and for anyone.
FROM home AS public
CMD ["public"]

# Without a target, a server of one's own.
FROM home

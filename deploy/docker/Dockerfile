# syntax=docker/dockerfile:1
# The Folio Cloud server. From the root of the repository:
#   docker build -f deploy/docker/Dockerfile -t folio-cloud .
# One static program and nothing else: no shell, no packages to keep up to date. As it is, a server of one's own
# (deploy/propio); `--target public`, Folio's, set up the same way. compose.yml here is the long way, with Caddy.

ARG RUST_IMAGE=rust:1-alpine
FROM ${RUST_IMAGE} AS build
# For SQLCipher and its OpenSSL, built from source.
RUN apk add --no-cache musl-dev gcc make perl linux-headers
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target \
    cargo build --locked --release -p folio-cloud && cp target/release/folio-cloud /folio-cloud
# The folders a new volume takes its owner from.
RUN mkdir -p /out/data /out/backups /out/copias /out/tmp && chmod 700 /out/data /out/backups /out/copias && chmod 1777 /out/tmp

FROM scratch AS home
COPY --from=build /folio-cloud /usr/local/bin/folio-cloud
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

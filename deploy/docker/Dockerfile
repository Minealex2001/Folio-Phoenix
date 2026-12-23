# syntax=docker/dockerfile:1
# The Folio Cloud server (docs/FOLIO_CLOUD_SERVIDOR.md). From the root of the repository:
#   docker build -f deploy/docker/Dockerfile -t folio-cloud .
# One static program and nothing else: no shell, no packages to keep up to date.

ARG RUST_IMAGE=rust:1-alpine
FROM ${RUST_IMAGE} AS build
# For SQLCipher and its OpenSSL, built from source.
RUN apk add --no-cache musl-dev gcc make perl linux-headers
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target \
    cargo build --locked --release -p folio-cloud && cp target/release/folio-cloud /folio-cloud
# The folders a new volume takes its owner from.
RUN mkdir -p /out/data /out/backups /out/tmp && chmod 700 /out/data /out/backups && chmod 1777 /out/tmp

FROM scratch
COPY --from=build /folio-cloud /usr/local/bin/folio-cloud
COPY --from=build --chown=10001:10001 /out/ /
USER 10001:10001
VOLUME ["/data", "/backups"]
# 8787: the API, for the proxy in front. 8788: the administration panel, never open to the internet.
EXPOSE 8787 8788
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 CMD ["/usr/local/bin/folio-cloud", "health"]
ENTRYPOINT ["/usr/local/bin/folio-cloud"]
CMD ["--help"]

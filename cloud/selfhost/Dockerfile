# camstead-helper: rendezvous + push relay for people who run their own.
# Build from the repository root (the helper uses hub crates, ADR 0017):
#   docker build -f cloud/selfhost/Dockerfile -t camstead-helper .
# or `docker compose up -d` in cloud/selfhost (see README.md there).
# Dockerfile.dockerignore next to this file keeps the context to hub/ and
# cloud/.
FROM docker.io/library/rust:1.98.1-slim-bookworm AS build
WORKDIR /src
# aws-lc-rs (TLS, crypto) builds C code.
RUN apt-get update \
 && apt-get install -y --no-install-recommends cmake clang make perl pkg-config \
 && rm -rf /var/lib/apt/lists/*
COPY hub/ hub/
COPY cloud/ cloud/
RUN cd cloud \
 && cargo build --release -p camstead-selfhost --bin camstead-helper --locked \
 && cp target/release/camstead-helper /camstead-helper \
 && mkdir /data

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /camstead-helper /usr/local/bin/camstead-helper
# The licences: the MPL-2.0 hub crates and the AGPL-3.0 cloud code in the binary,
# NOTICE for the code ported from other projects, LICENSES/ for their texts.
COPY LICENSE NOTICE /usr/share/doc/camstead/
COPY LICENSES/ /usr/share/doc/camstead/LICENSES/
COPY cloud/LICENSE /usr/share/doc/camstead/LICENSE-cloud-AGPL-3.0
# Owned by the image's user, so a new named volume is writable.
COPY --from=build --chown=65532:65532 /data /data
ENV DATA_DIR=/data PORT=8787
VOLUME ["/data"]
EXPOSE 8787/tcp
ENTRYPOINT ["/usr/local/bin/camstead-helper"]

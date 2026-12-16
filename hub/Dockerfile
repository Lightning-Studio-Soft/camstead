# Camstead hub: multi-stage build → small non-root runtime image.
#   docker build -t camstead-hub .
#   docker compose up -d        (see docker-compose.yml)
# RUNTIME=nonroot (default) runs the hub as an unprivileged user; the Home
# Assistant add-on builds with RUNTIME=latest (root, build.yaml) because the
# Supervisor's /data belongs to root.
ARG RUNTIME=nonroot
# The licence texts (LICENSE, NOTICE, LICENSES/) live at the repository root,
# outside this build context. release.sh passes them as the named context
# `legal` (docker build --build-context legal=<dir>); without it this stage
# is empty and the image has no licence files.
FROM scratch AS legal
FROM docker.io/library/rust:1.98-slim-bookworm AS build
WORKDIR /src
# aws-lc-rs (TLS, crypto) builds C code.
RUN apt-get update \
 && apt-get install -y --no-install-recommends cmake clang make perl pkg-config \
 && rm -rf /var/lib/apt/lists/*
COPY . .
RUN cargo build --release -p camstead-hub --locked \
 && cp target/release/camstead-hub /camstead-hub

FROM gcr.io/distroless/cc-debian12:${RUNTIME}
COPY --from=build /camstead-hub /usr/local/bin/camstead-hub
COPY --from=legal / /usr/share/doc/camstead/
ENV CAMSTEAD_DATA_DIR=/data
VOLUME ["/data"]
# HTTPS API for the app, UDP for WebRTC video.
EXPOSE 8443/tcp 8555/udp
ENTRYPOINT ["/usr/local/bin/camstead-hub"]
CMD ["run"]

# The builder for the hub's Linux downloads (hub/release/README.md):
# Debian bookworm (glibc 2.36, the same as the Docker image's distroless
# runtime), Rust 1.98.1 for x86_64 and arm64, Debian's aarch64 cross gcc
# (no emulation), and what packaging needs (zip, file, binutils).
#   docker build -t camstead-hub-release-builder:1.98.1 -f linux.Containerfile .
FROM docker.io/library/rust:1.98.1-slim-bookworm
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      cmake clang make perl pkg-config \
      gcc-aarch64-linux-gnu g++-aarch64-linux-gnu libc6-dev-arm64-cross \
      binutils binutils-aarch64-linux-gnu file zip \
 && rm -rf /var/lib/apt/lists/*
# hub/rust-toolchain.toml names these; with them here rustup installs nothing.
RUN rustup component add rustfmt clippy \
 && rustup target add aarch64-unknown-linux-gnu
ENV CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
    CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc \
    CXX_aarch64_unknown_linux_gnu=aarch64-linux-gnu-g++ \
    AR_aarch64_unknown_linux_gnu=aarch64-linux-gnu-ar \
    CARGO_INCREMENTAL=0

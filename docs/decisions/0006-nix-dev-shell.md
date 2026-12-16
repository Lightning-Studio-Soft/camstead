# Nix flake dev shell

## Context

Toolchains lived in the home directory (rustup, FVM, `~/Android/Sdk`, a
JDK in `~/.local/share`). Agents increasingly run in sandboxes with a
separate home, where none of that exists and NixOS offers only the system
`cargo` (older than the pinned 1.98.1), no `make` and no `/bin/bash`. Builds
then fail in ways unrelated to the code.

## Decision

`flake.nix` at the root defines the toolchain, pinned in `flake.lock`:

- `default`: everything. `rust`: hub and cloud only (no Android SDK).
- Rust from rust-overlay, read from `cloud/rust-toolchain.toml` (the same
  channel as the hub's, plus the arm64 Lambda target).
- make, cmake, pkg-config, cargo-lambda, zig, awscli2, aws-sam-cli, JDK 21,
  ffmpeg, sqlite, openssl and `fvm` from nixpkgs.
- The Android SDK from nixpkgs `androidenv` (unfree, licence accepted in the
  flake): platforms 34–37, build-tools 36.0.0, NDK 28.2.13676358 (Flutter's
  default), CMake 3.22.1, emulator and an API 36 x86_64 image.
- Flutter stays on FVM: nixpkgs carries 3.47.4, the app pins 3.47.5, and
  goldens depend on the exact engine. FVM's prebuilt SDK runs through nix-ld.

The shells unset `LD_LIBRARY_PATH` (host libraries break nix-built binaries)
and export `ANDROID_HOME`, `JAVA_HOME` and an aapt2 override. Makefiles use
`/usr/bin/env bash` and only fall back to home-directory installs when those
variables are unset.

## Consequences

`nix develop -c make check` works the same in a sandbox, on a fresh machine or
in your own shell. The Android SDK is read-only, so a plugin that needs a new
platform or build-tools version fails the Gradle build until it is added to
the flake. `androidenv` downloads an emulator image for every listed platform
(34–36 today, ~1.5 GB each) once; splitting the SDK in two would need wrapper
scripts for `emulator` and `avdmanager`, so it stays one SDK. Updating tools
means `nix flake update` and a look at the versions it brings. Flutter
upgrades still go through `.fvmrc` and `fvm install`.
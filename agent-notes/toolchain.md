# Toolchain and the dev machine
Read before changing `flake.nix` or a tool's version, setting up the Android emulator, writing a shell script, or when a build or command fails for a reason outside the code.

## Toolchain

The project is developed on NixOS. **Work inside the flake's dev shell** (`flake.nix`,
inputs pinned in `flake.lock`): `nix develop` (everything) or
`nix develop .#rust` (hub and cloud, no Android SDK); one-off commands with
`nix develop .#rust -c make check`. ADR 0006 explains the choices.
`nix develop .#desktop` builds and runs the Linux desktop app (ADR 0109:
GTK 3, clang, ninja, libsecret, libmpv, Xvfb, GNOME Keyring; no Android
SDK): `app/agent-notes/builds-and-release.md` "Desktop builds".

| Tool | Version (2026-10-08) | Used for |
|---|---|---|
| Rust | 1.98.1, edition 2024 (read from `cloud/rust-toolchain.toml` by rust-overlay) | hub, cloud |
| make, cmake, pkg-config, gcc | nixpkgs | builds (opus and aws-lc build C with cmake) |
| cargo-lambda + zig, awscli2, aws-sam-cli | nixpkgs | cloud Lambdas (arm64), deploys |
| cargo-ndk, Rust Android targets | nixpkgs; `aarch64-linux-android`, `armv7-linux-androideabi` (32-bit phones), `x86_64-linux-android` in `cloud/rust-toolchain.toml` | the hub built into the app (Android: every ABI the bundle ships Flutter for); iOS builds it on a Mac with rustup |
| Terraform | 1.16.4 (nixpkgs, unfree; AWS provider 6.68 in `cloud/infra/dns/.terraform.lock.hcl`) | the mycamstead.com Route 53 zone |
| Flutter / Dart | 3.47.5 via FVM (`app/.fvmrc`; `fvm` from the shell installs it in `~/fvm`) | app — `make` targets or `fvm flutter …`, never bare `flutter` |
| JDK | 21 (nixpkgs) | Gradle, DynamoDB Local |
| Android SDK | platforms 34–37, build-tools 36.0.0, NDK 28.2.13676358, CMake 3.22.1, emulator, API 36 `google_apis` x86_64 image (nixpkgs `androidenv`) | app builds and e2e |
| ffmpeg / ffprobe | nixpkgs | media debugging only (never a runtime dependency) |
| Python + reolink_aio | `nix build nixpkgs#python3Packages.reolink-aio` | behaviour reference for the Reolink driver |

## FVM, the Android SDK and the emulator

FVM's Flutter is a prebuilt SDK: on NixOS it runs through nix-ld (enabled on
the dev machine). The shell exports `ANDROID_HOME`, `JAVA_HOME` and an aapt2
override; `app/Makefile` only falls back to `~/Android/Sdk` and
`~/.local/share/jdk-21` when they aren't set. Emulator:
`avdmanager create avd -n camstead_api36 -k "system-images;android-36;google_apis;x86_64" -d pixel_8`,
then `emulator -avd camstead_api36 -no-window -gpu swiftshader_indirect -port 5556`.
QA scripts boot emulators of their own on other ports (`emulator-5580` to
`emulator-5628`, each named in its command in `agent-notes/qa.md` or
`agent-notes/brands.md`).

## Agents in a sandbox

Agents may run inside a sandbox (bwrap) whose home is a separate directory:
the test camera's login file and earlier installs may be missing there, and
the nix daemon socket may be hidden (then `nix develop` fails with a
read-only store; ask your user to expose it).

## Traps: the dev machine

- **NixOS has no `/bin/bash`** (only `/bin/sh`): Makefiles use
  `SHELL := /usr/bin/env bash`.
- **Desktop sessions export `LD_LIBRARY_PATH`** with host libraries built
  against another glibc; nix-built `java` then fails with
  `GLIBC_2.43 not found`. The flake's shells unset it.
- **Build caches fill the shared disk.** `hub/target` and `cloud/target`
  each grow past 50 GB (debug builds, tests, examples). When the disk is
  nearly full, delete `target/debug` (or its
  `incremental/`), and build with `CARGO_INCREMENTAL=0`.
- **`/tmp` can be a small tmpfs that fills up** (2026-10-12,
  92% full). `flutter test` then stalled with no test running, and the
  hub's tests lost their clips (the disk guard deletes clips below 10%
  free; tests now pass `watch_disk: false`). Run `make check` in `app/`
  with `TMPDIR` on the real disk (`TMPDIR=$PWD/build/tmp`). Not in `hub/`
  while the disk is nearly full (2026-10-18, 97%): the export test
  (`exports_join_minutes…`) then answers `disk_full`, since an export keeps
  Clip storage's 10% free. The hub's tests keep the default `TMPDIR`.
- **The dev shell's `avdmanager` writes new AVDs to
  `~/.config/.android/avd`**, and `emulator` looks in `~/.android/avd`
  ("Unknown AVD name", 2026-10-26). Start those with
  `ANDROID_AVD_HOME=$HOME/.config/.android/avd`. Ports above 5586 work
  (adb warns): the tablet and foldable QA emulators used 5650 and 5652.
- **The NixOS firewall blocks inbound connections** (e.g. camera → webhook,
  phone → hub). Opening a port needs an administrator.
- **Isolated network namespaces (`pasta`) forward no ports in by default.**
  When running inside a rootless container or sandbox namespace with
  `--tcp-ports none --udp-ports none`, outbound connections (such as the
  cloud rendezvous) work, while inbound LAN connections from a phone to
  `:8443` reach the host where nothing listens ("connection refused"). To
  test direct LAN pairing, run the hub on the host network and open `8443/tcp`
  and `8555/udp` on the host firewall.

## Traps: writing scripts and the shell

- **No apostrophe in `${VAR:?message}` inside double quotes**
  (2026-10-12, three scripts): `"${CAM_PASS:?the camera's password}"`
  opens a quote that never closes; `bash -n` reports it at the end of the
  file. Word the message without one.
- **One argument can't exceed 128 KB**: Play's recording subscription (28
  base plans in every region) failed as a `jq --argjson`/`curl --data`
  argument. Pass big JSON through files (`--slurpfile`, `--data-binary @`).
- **zsh doesn't split `$var` into words**
  (2026-10-17): in a loop over `"name file"` pairs, `set -- $j` passed
  the whole pair as the name and an empty file, the journey's target
  became `integration_test/`, and `flutter test` ran every journey in
  the folder on the Simulator for 6 minutes (stopped before any reached
  the camera). Write the commands out, or `${=j}`; QA wrappers refuse a
  target that isn't one `integration_test/*_test.dart` file.
- **A QA script's function named like a command replaces it** (2026-10-18):
  `network_qa.sh` had `cut()` (cut the network), so every `cut -d' ' -f1`
  in it ran that instead and the hub's times came out empty. Name them
  `net_down`, `net_back` and so on.
- **`perl -0pi -e 's|…|…|'` with `\|` in the pattern is an alternation**
  (2026-10-17, three files): the escaped delimiter reaches the regex as a
  plain `|`, an empty branch matches at the start of the file, and the
  replacement lands on line 1. Use another delimiter (`s{…}{…}`) or an
  editor for patterns with `|` (Rust closures, `||`).

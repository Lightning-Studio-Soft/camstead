# The hub on Linux (2026-11-18)

This folder is the Linux run, on NixOS 26.11 (x86_64, kernel 7.2.9). The
Mac, Windows and Android runs have their own folders next to this one.

Snapshots, clips, hub logs and anything with LAN addresses are kept out of
git. LAN addresses in the lines below are `<lan>`.

## Summary

| # | Check | Result |
|---|---|---|
| 1 | `make check` in `hub/` (fmt, clippy `-D warnings`, the workspace's tests, the Python sample driver) | **pass** |
| 2 | The hub from source against a real camera | **not run:** the test E1 Pro was offline. The same steps passed against a test-pattern camera (below) |
| 3 | The Linux download (`release.sh linux`) on non-Nix systems | x86_64 and arm64 built, `GLIBCXX_3.4` only, `GLIBC_2.34` newest. **Stock `ubuntu:24.04` and `debian:12` (no `ca-certificates`): the hub panicked at start**, fixed (below). With `ca-certificates` added, every step passes on both against the test-pattern camera |
| 4 | The Docker image (`release.sh image`) | builds (amd64 75.7 MB, arm64 79.6 MB); every step passes against the test-pattern camera; not run against a real camera |
| 5 | The desktop app as the hub, headless (`as_hub.sh`) | **pass**, once its client test clicks the prefilled pair link (below) |

## Found and fixed: the hub panicked on a system without CA certificates

A stock `ubuntu:24.04` or `debian:12` image has no `ca-certificates`
package. There, `./camstead-hub run` (README.txt's first step) aborted before
the API was up, even with `--no-cloud`:

```text
thread 'main' panicked at crates/camstead-ring/src/auth.rs:222:21:
an HTTP client: reqwest::Error { kind: Builder, source: General("No CA certificates were loaded from the system") }
```

reqwest 0.13's `rustls` feature verifies with `rustls-platform-verifier`,
whose Linux verifier fails to build when the system has no root
certificates; `camstead-ring`'s `http_client()` (and `camstead-nest`'s,
`camstead-wyze`'s) `expect` it, and the Ring driver builds its client at
start. 28 places in the hub's crates build a reqwest client the same way.
With only `ca-certificates` installed, the same binary passes every step.
The Docker image is unaffected (distroless `cc` carries CA certificates),
and desktop installs of Ubuntu, Debian and Fedora have them; minimal
containers, LXC templates and stripped servers may not. `camstead-hub pair`
works there (no HTTP client).

**The fix:** every TLS client takes its roots from `camstead_core::tls`, the
system's or else Mozilla's bundled ones. The download with the fix (x86_64)
in stock `ubuntu:24.04` and `debian:12` with no
`ca-certificates`: README.txt's flow starts and logs "no CA certificates on
this system … using Mozilla's bundled roots", `pair` prints the link, and
SIGINT ends it with "shutting down"; `hub_run.sh` against the test-pattern
camera passes every step on both (paired, online at once, both snapshots,
15 s live sub and main, 10 s recording read by ffprobe, 7 and 6 events, exit
0, no panic or ERROR).

## 1. `make check`

`cd hub && CARGO_INCREMENTAL=0 nix develop ..#rust -c make check` (25 min,
from an empty `hub/target`):

| Step | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean (3 min 38 s) |
| `cargo test --workspace` | 216 `test result: ok` lines: **1777 passed, 0 failed, 3 ignored** |
| The Python sample driver | `Ran 4 tests in 0.502s` `OK` |

The 3 ignored need an S3 server or the app, as on 2026-10-18.

## 2. The hub from source

`cargo build --release -p camstead-hub` (4 min 38 s), then
[`hub_run.sh`](hub_run.sh): the steps of
`docs/qa/2026-10-18-hub-macos-windows/hub_run.sh` (fresh hub,
`--no-cloud`, `camstead-hub pair` and `POST /v1/pair`, the camera online,
headless Chrome on the console's soak page, a 10 s recording, SIGINT) plus
a main-stream snapshot, a 15 s HD viewer, ffprobe of the clip and the
events list. It runs the hub on this machine, or in a container with host
networking (`IMAGE=`, with `BIN=` for a stock image and the download's
binary). Ports 18443 / UDP 18555 / 127.0.0.1:18181, away from the
defaults other runs hold.

On a real camera (not run here), holding the camera lock:

```sh
app/tool/lock.sh camera bash -c 'set -a; . ~/.config/camstead/cam.env; set +a; exec "$0" "$@"' \
  docs/qa/2026-11-18-hub-platforms/linux/hub_run.sh docs/qa/2026-11-18-hub-platforms/linux/private/camera <host> 10 60
```

Against the test-pattern camera ([`pattern_camera.sh`](pattern_camera.sh):
mediamtx and ffmpeg, H.264 main 1280×720 and sub 640×360 at 10 fps, behind
the fake ONVIF camera, which sees a vehicle every 20 s):

```sh
nix develop .#rust -c docs/qa/2026-11-18-hub-platforms/linux/pattern_camera.sh <private>/pattern start
BRAND=onvif CAM_USER=camstead CAM_PASS=fake-camera-pw docs/qa/2026-11-18-hub-platforms/linux/hub_run.sh <private>/<run> 127.0.0.1:18165 10 25
```

| Step | NixOS (source) | Ubuntu 24.04 + ca-certificates (download) | Debian 12 + ca-certificates (download) | Docker image |
|---|---|---|---|---|
| Hub, glibc | 0.1.0, Nix | 0.1.0, glibc 2.39 | 0.1.0, glibc 2.36 | 0.1.0, distroless `cc-debian12` |
| API up, LAN address | `<lan>:18443` | `<lan>:18443` | `<lan>:18443` | `<lan>:18443` |
| Paired | owner | owner | owner | owner |
| Camera online | at once | at once | at once | at once |
| Snapshot sub / main | 200 JPEG 640×360 / 1280×720 | same | same | same |
| Live sub, 15 s (Chrome WebRTC) | 149 frames, 2 dropped, 640×360, connected | 152, 5 dropped | 150, 2 dropped | 158, 5 dropped |
| Live main, 15 s | 149 frames, 9 dropped, 1280×720, connected | 154, 3 dropped | 150, 0 dropped | 149, 0 dropped |
| Recording, 10 s of sub | 10.2 s, 1.23 MB; ffprobe h264 640×360, 102 frames, 10.2 s | 10.4 s, 104 frames | 10.1 s, 101 frames | 10.2 s, 102 frames |
| Events (fake camera's vehicle every 20 s) | 3 motion, 3 vehicle | 4 motion, 9 vehicle | 5 motion, 7 vehicle | 3 motion, 3 vehicle |
| Stop (SIGINT) | exit 0, "shutting down", no panic or ERROR | same | same | same |
| `hub.db`, `identity.pk8`, `tls/key.pem` | `-rw-------` | `-rw-------` | `-rw-------` | `-rw-------` (uid 65532) |

## 3. The Linux download

`RELEASE_WORK=… RELEASE_OUT=… hub/release/release.sh linux`: x86_64 6 min 51 s, arm64 7 min 11 s, in the Debian bookworm builder.

| | x86_64 | arm64 |
|---|---|---|
| Archive | `camstead-hub-0.1.0-linux-x86_64.tar.gz`, 21.8 MB, sha256 `8b4ff30f…bd70897` | `camstead-hub-0.1.0-linux-arm64.tar.gz`, 20.6 MB, sha256 `eb22acb9…0be193` |
| Contents | `camstead-hub`, `README.txt`, `LICENSE`, `NOTICE` | same |
| `file` | ELF 64-bit PIE, x86-64, interpreter `/lib64/ld-linux-x86-64.so.2`, stripped | ELF 64-bit PIE, ARM aarch64, interpreter `/lib/ld-linux-aarch64.so.1`, stripped |
| `readelf -V`: GLIBCXX | `GLIBCXX_3.4` only | `GLIBCXX_3.4` only |
| Newest GLIBC | `GLIBC_2.34` | `GLIBC_2.34` |
| Needs | `libstdc++.so.6 libgcc_s.so.1 libm.so.6 libc.so.6` | same |
| Runs | below | not run (no emulation here) |

The x86_64 binary in stock containers (podman 5.8.7 is `docker` here):

| | `ubuntu:24.04` | `debian:12` |
|---|---|---|
| System | Ubuntu 24.04.5 LTS, glibc 2.39, libstdc++ 6.0.33 | Debian 12, glibc 2.36, libstdc++ 6.0.30 |
| `ldd`: not found | 0 | 0 |
| `--version` | `camstead-hub 0.1.0` | `camstead-hub 0.1.0` |
| README.txt as a user (`./camstead-hub run` in the folder, then `pair`) | **panic** before the fix (CA certificates, above); `pair` prints a link; `.data` files `-rw-------` | same |
| `hub_run.sh`, stock | **the API never answers** (the same panic) | same |
| `hub_run.sh`, + `ca-certificates` only | every step passes (table above) | every step passes |
| README.txt flow, + `ca-certificates` (Debian) | | QR code printed, webrtc listening, "shutting down" on SIGINT |

## 4. The Docker image

`hub/release/release.sh image` (same work folder): `camstead-hub:0.1.0`
amd64 (75.7 MB, from `hub/Dockerfile`) and `:0.1.0-arm64` (79.6 MB, the
cross-built binary on distroless), saved as
`camstead-hub-0.1.0-docker-{amd64,arm64}.tar.gz` (31.0 MB, 29.6 MB). Run
with host networking and a named volume for `/data`:
`IMAGE=localhost/camstead-hub:0.1.0 … hub_run.sh` (the table above, last
column).

## 5. The desktop app as the hub

`app/tool/build_native.sh linux`: `libcamstead_embed.so`, needs
`GLIBC_2.34` and `GLIBCXX_3.4` at most. Then
`docs/qa/2026-10-26-desktop-hub/linux/as_hub.sh`. Every step passed
([`desktop-hub.txt`](desktop-hub.txt); the screenshots show the LAN address,
so they're kept out of git):

| # | Step | Result |
|---|---|---|
| 1 | Test pattern behind the fake ONVIF camera | 127.0.0.1:18145 |
| 2 | App A: Welcome → This computer | the hub inside the app on 127.0.0.1:8443 after 2.5 s, home, sealed; keep-alive running, login item on, tray shown (StatusNotifierItem "Camstead hub", Active) |
| 3 | App B opens A's link | asks to join, waits |
| 4 | A approves in People, closes its window | A still runs, its hub answers ("Home", 1 camera), `hub.lock` held, autostart `--hidden`; a standalone `camstead-hub` on 8443 refused ("another hub on this computer answers on port 8443…") |
| 5 | B with A's window closed | let in after 3 s as a viewer; the camera online; first frame (sub) in 1390 ms; still live after 5 s |
| 6 | The tray's Open Camstead | A's window back; devices: A owner, B viewer |

**Two earlier runs failed at step 3, a stale QA test, not the hub:** a
`camstead://pair` link opened on a computer is prefilled on Pair and waits
for a click (`pair_screen.dart`: "never auto-submitted without a click"),
while `app/integration_test/desktop_hub_test.dart` waited for
`pair.waiting` right after opening the link. The test now taps
`pair.submit` first.

## Not covered here

- A real camera (steps 2 to 4, and its motion).
- The arm64 binary and image running (no arm64 machine or emulation).

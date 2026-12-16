# The hub on the Mac (2026-11-18)

This folder covers macOS. Linux, Windows and Android have their own folders.

**No real camera took part:** the test E1 Pro was offline, so the camera run
(step 2) was done against the fake ONVIF camera and its test patterns.

Snapshots, clips and logs with LAN addresses are kept out of git. Nothing
was installed on the Mac, no setting or firewall rule changed, and the QA
folders were deleted after the runs.

## The machine

| | Mac |
|---|---|
| System | macOS 26.6 (25G72), Apple silicon (arm64) |
| Rust | 1.98.1 (`hub/rust-toolchain.toml`) |
| C toolchain | Xcode 27.1 (`DEVELOPER_DIR`); CMake from Homebrew |
| Viewer | Google Chrome 157, headless |

## 1. Builds and tests (`checks.txt`)

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean, 1 min 33 s |
| `cargo test --workspace` | **1777 passed, 0 failed, 3 ignored**: 162 test binaries plus 54 doc-test runs, 2 min 59 s to build. The 3 ignored: two need an S3 server, one writes a fixture |
| `python3 -m unittest discover -s drivers/sample-python` (Python 3.9.6) | `Ran 4 tests`, OK |
| `cargo build --release -p camstead-hub` | 4 min 05 s |

## 2. The camera run

[`hub_run_hd.sh`](hub_run_hd.sh) is
`docs/qa/2026-10-18-hub-macos-windows/hub_run.sh` with two steps added
after the sub stream: HD (a `?stream=main` snapshot and 10 s of
`?soak=main` in headless Chrome), and the events counted while a sub
viewer stays connected for a set time. `CAM_BRAND` picks the driver
(default `reolink`). Nothing moves the camera.

| # | Step | Fake ONVIF camera, test patterns (`fake-camera.txt`) |
|---|---|---|
| 1 | Default data folder | `/Users/<user>/Library/Application Support/Camstead` |
| 2 | API up, LAN address | the Mac's address, `:8443` |
| 3 | `camstead-hub pair`, `POST /v1/pair` | owner |
| 4 | The camera | "Fakecam FC-1", online |
| 5 | Snapshot, sub | 200 JPEG 640×360 |
| 6 | Live, sub, 15 s (WebRTC) | connected, 156 frames, 19 dropped, 640×360 |
| 7 | Snapshot, HD (`stream=main`) | 200 JPEG 1280×720 |
| 8 | Live, HD, 10 s (WebRTC) | connected, 208 frames, 12 dropped, 1280×720 |
| 9 | Events, 30 s with a viewer connected | 18 before, 22 after (`motion`, `vehicle`, every 10 s from the fake) |
| 10 | Manual recording, sub, 10 s | `durationMs` **7400** (see below); download 200 `video/mp4`; ffprobe: H.264 640×360, 74 frames, 7.4 s |
| 11 | Stop | Ctrl+C: exit 0, "shutting down" once |
| 12 | hub.db, identity.pk8, tls/key.pem | `-rw-------` |

The recording asked for 10 s and got 7.4 s: the hub logged "no video from
the camera; waiting" 9.8 s into the capture, so about 2.5 s of the test
server's stream didn't arrive. That test server (`pattern_rtsp`) is known
not to answer RTSP keepalives, and the hub's session to it had already
restarted three times during the run ("Server failed to respond to keepalive");
the same recording taken earlier in a run, in the download check below,
was 10.2 s, and a real E1 Pro gave 10.1 s on 2026-10-18. Most likely the test
server, not the hub, but this run doesn't prove it.

## 3. A phone's view: the API from another machine on the LAN

During three hub runs on the Mac (the download check, the fake-camera
run, the desktop app as the hub), a Linux machine called the Mac's LAN
address with `curl -k`, as a phone on the Wi-Fi would. The Mac's firewall
was off.

| Call from another machine | Result, each of the 3 runs |
|---|---|
| `GET https://<the Mac>:8443/v1/hub` | 200, the hub's name, `lanAddresses` the Mac's LAN address, 0.07 to 0.35 s |
| `GET /v1/cameras`, no token; `GET /v1/devices`, a wrong token | 401, 401 |
| Plain `http://` on 8443 | no HTTP answer (the port speaks only TLS) |
| The certificate | self-signed (`CN=rcgen self signed cert`) |
| The dev console, `:8181` | connection refused: it listens on 127.0.0.1 only |

What the hub does with the macOS firewall on wasn't checked (README, "Run
the hub on macOS or Windows").

## 4. The macOS download (`downloads.txt`)

`MAC=… hub/release/release.sh macos sums` built
`camstead-hub-0.1.0-macos-arm64.tar.gz` and `-x86_64.tar.gz` (6 min 37 s;
unsigned, ad hoc). Then the download check
(`docs/qa/2026-10-25-hub-downloads-mac`):

| # | Check | Result |
|---|---|---|
| 1 | The archive | checksum OK; `LICENSE` (MPL-2.0), `NOTICE`, `README.txt`, `camstead-hub` |
| 2 | The binary | Mach-O arm64, macOS 11.0 or newer, ad hoc signature (x86_64: Mach-O x86_64, macOS 11.0; no Rosetta on this Mac to run it) |
| 3 | Gatekeeper | quarantined after `tar`, "rejected"; `README.txt`'s `xattr` step removes the mark, and it runs |
| 4 | Start, pair | API up; owner |
| 5 | The camera | fake ONVIF, online, main and sub H.264 |
| 6 | Snapshot | 200 JPEG (the keyframe picture, ADR 0106) |
| 7 | Live, 15 s | connected, 154 frames, 18 dropped, 640×360 |
| 8 | Events | `motion`, `vehicle` |
| 9 | Recording | 10.2 s, 565012 bytes, download 200, ffprobe H.264 640×360 |
| 10 | Stop, files | Ctrl+C exit 0; `-rw-------` |

Gatekeeper rejects an unsigned download until the user follows
`README.txt`; the signed and notarized ones are in
`docs/qa/2026-10-27-mac-signing`.

## 5. The desktop app as the hub

Over SSH: `app/tool/build_native.sh macos` (arm64 and x86_64, 7 min 43 s),
then `flutter test integration_test/desktop_hub_smoke_test.dart -d macos
--dart-define-from-file=env/local.json --dart-define=CLEAN_UP=true
--dart-define=MEMORY_SECRETS=true` (MEMORY_SECRETS because the login
keychain is locked to an SSH session):

| Step | Result |
|---|---|
| The hub library | loads; the hub on 127.0.0.1:8443, home mode, home network the Mac's address :8443, sealed |
| Keep-alive, login item, tray | running, login item on, tray shown; Settings → Hub the same |
| A phone asks at the Mac's LAN address | HTTP 202, approved, the phone's token then HTTP 200 |
| The window closes | hidden, the hub answers 200; the window comes back |
| Clean up | login item **off**, the hub erased |
| Result | `All tests passed!` in 20 s (2 min 38 s with the build) |

## Not checked

A real camera (HD snapshot and live view, its events, the 10 s recording),
the macOS firewall on, an Intel Mac, a launchd agent, the signed build.

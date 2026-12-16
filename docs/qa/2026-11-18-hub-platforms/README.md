# The hub on Linux, macOS, Windows and Android — 2026-11-18

Each platform's run is in its folder: [`linux/`](linux/README.md),
[`mac/`](mac/README.md), [`windows/`](windows/README.md),
[`android/`](android/README.md). Camera frames, clips and logs with LAN
addresses are kept out of git.

**No real camera took part:** the test E1 Pro was offline, so every journey
ran against a test-pattern camera (mediamtx or the hub's fake ONVIF camera).

## What the runs found and fixed

| Found | Where | Fix |
|---|---|---|
| The Linux download panicked at start on a system without CA certificates (stock `ubuntu:24.04`, `debian:12`) | Linux | `camstead_core::tls`: the system's roots, else Mozilla's bundled ones; no client build can panic |
| 12 tests failed on Windows: an ICMP port-unreachable makes the next UDP `recv` fail (WSAECONNRESET), and drivers ended their sessions | Windows | `camstead-udp`: every UDP socket has `SIO_UDP_CONNRESET` and `SIO_UDP_NETRESET` off on Windows; clippy refuses plain binds |
| Matter over TCP never connected on Windows: peers are IPv4-mapped IPv6 addresses, and a Windows IPv6 socket is IPv6-only (commissioning 94 s, the add timed out) | Windows | mapped addresses go out as plain IPv4; the TCP listener is dual-stack |
| The Matter test fake hit Hyper-V's reserved port ranges (10013) | Windows | random ports after the first try |
| A short motion (start and end in one read) was lost | all | each state a read passes through is reported |
| The pairing QR listed the WSL adapter before Wi-Fi | Windows | virtual adapters after physical ones, every OS |
| A Windows hub on a Wi-Fi set to Public can't be reached by a phone | Windows | README.txt, the README and the site say the home network must be Private (the rule stays Private-only) |
| The desktop hub's journey predated the Pair click | Linux | the test clicks Pair |

## Results on the code with the fixes

| | Linux (x86_64) | macOS (Apple silicon) | Windows 11 (x86_64) | Android (Moto G Play 2023, armv7) |
|---|---|---|---|---|
| fmt, clippy `-D warnings` | clean | clean | clean | |
| `cargo test --workspace` | 1791 passed, 0 failed, 3 ignored | 1792 passed, 0 failed, 3 ignored | 1793 passed, 0 failed, 3 ignored on the final code (one run, `-j 8`; before the fixes: 12 failed). A Matter live-view stall, seen in about 1 run in 4 before the last fixes, didn't recur in 46 single runs or this one | |
| Python sample driver | `Ran 4 tests` OK | OK | OK | |
| From source: pair, snapshot sub and HD, 15 s live (headless Chrome), 10 s recording, events, stop | all pass | all pass | pair and stop pass (`-NoCamera`) | Use as hub: live on the phone, a second client at 10 fps (sub) and 20 fps (main), recordings, 3 min backgrounded and swiped away |
| The download, as a user gets it | x86_64 in stock `ubuntu:24.04` and `debian:12` without `ca-certificates` (after the fix); arm64: `file` and `readelf` only | the archive, Gatekeeper's README step, the whole journey | the zip: unpacks, starts, pairs, stops | the APK carries all three ABIs |
| Docker image | pass | | | |
| The desktop app as the hub | `as_hub.sh` pass | the smoke journey pass, no login item left | not run (a window over SSH isn't possible) | |
| LAN reachability | | 200 from Linux, 401 without a token | refused while the Wi-Fi is on the Public profile | 401 without a token, certificate matches the invite |

The rolling `dev` pre-release from GitHub Actions was checked too: its Linux hub archive, unpacked in stock `ubuntu:24.04` with no
certificates, answered `/v1/hub` in 1 s and logged Mozilla's bundled roots.

## Not checked

- **A real camera**, on every platform.
- **A cause for the Matter TCP stall on Windows** (not reproduced since).
- Running the arm64 Linux binary (no emulation here); Windows on ARM; an
  Intel Mac (its binary is built, not run).

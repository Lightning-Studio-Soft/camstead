# The hub on Windows (2026-11-18)

It reruns
[`2026-10-18-hub-macos-windows`](../../2026-10-18-hub-macos-windows/README.md)
on a Windows PC with the hub as it was a month later (151 test suites, not
51).

**Results:** fmt, clippy and the release build are clean, and the download
zip unpacks, starts and pairs. `cargo test --workspace` first failed on
Windows, 12 tests in 5 crates, most of them because of one Windows UDP
behaviour; section 5 has the fixes and the rerun. **No real camera took
part:** the test E1 Pro was offline.

## Machine

Windows 11 Home 10.0.26200 (25H2), x86_64, 32 threads, 63 GB of RAM. Rust
1.98.1 (`--profile minimal` with clippy and rustfmt) in the port folder's
own `RUSTUP_HOME`/`CARGO_HOME`. CMake 4.1.2 and VS 2026 (generated as
"Visual Studio 17 2022"), no NASM, Python 3.13.1. Nothing was installed
system-wide and no setting or firewall rule was changed.

## Scripts here

They take the PC from the environment:

| File | What |
|---|---|
| `ship.sh` | `git archive HEAD` of `hub` and `contracts` to the PC's `camstead-hub-port\src` (the PC only, not the Mac), with `cargo.cmd` and `hub_run.ps1` beside it |
| `cargo.cmd` | as 2026-10-18, with the folder taken from `%~dp0` |
| `hub_run.ps1` | as 2026-10-18, plus: the soak report's `camera` field, a stop on a refused login (`auth_failed`), the HD main stream (snapshot and 10 s of live view), a watch while connected that lists `/v1/events`, `-Bin` (another exe, such as the zip's), `-Short` and `-NoCamera` |
| `run.sh` | runs `hub_run.ps1` under `app/tool/lock.sh camera`, sources `cam.env` inside the lock and sends it on ssh's stdin, and polls `https://<pc lan>:8443/v1/hub` every 5 s from the Linux machine during the run, using the PC's SSH port as a control |

```sh
PC=<user>@<windows-host> docs/qa/2026-11-18-hub-platforms/windows/ship.sh
ssh <user>@<windows-host> '%USERPROFILE%\camstead-hub-port\cargo.cmd build --release -j 8 -p camstead-hub'
PC=<user>@<windows-host> PC_LAN=<pc address> docs/qa/2026-11-18-hub-platforms/windows/run.sh camera <camera host>
```

## 1. Checks before the fixes

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | clean (15 s) |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean (232 s) |
| `cargo test --workspace` (default jobs, 32) | **didn't build**: `rustc-LLVM ERROR: out of memory`, then `The paging file is too small for this operation to complete. (os error 1455)` while many test binaries linked at once. Use `-j 8` |
| `cargo test --workspace --no-fail-fast -j 8` | **1,789 passed, 12 failed, 3 ignored**, over several partial runs: one hung after `camstead-vivint`'s unit tests, so the remaining crates and the doc tests ran on their own |
| Python sample driver (`python -m unittest discover -s drivers/sample-python`) | `Ran 4 tests` OK (Python 3.13.1) |
| `cargo build --release -j 8 -p camstead-hub` | clean, 477 s |

The 12 failures:

| Crate, test | Error | Cause |
|---|---|---|
| eufy `driver`: `live_video_and_sound…` (1 run in 4), `a_stream_connects_again_while_the_cloud_is_down`; eufy `logs`: `secrets_stay_out_of_logs_and_debug_output` | `Offline("the socket closed")` | Windows UDP (below), at random |
| simplisafe `driver`: `webrtc_live_views_through_livekit_and_kinesis` | `timed out: frames from the next session` | Windows UDP (cloudkeys WebRTC) |
| matter `lib`: `fake::tests::the_fake_shows_its_codes`; `commission` ×2; `driver` ×3; `live` ×1 | `Os { code: 10013, kind: PermissionDenied }` from `FakeCamera::start` | the test fake's `bind_pair` (UDP port 0, then TCP on the same port) landed in a port range Hyper-V reserves |
| hub `tests/matter.rs`: `a_matter_camera_through_the_hub` | `POST /v1/cameras took over 60 s` | the hub's Matter node over TCP (section 5) |
| xiaomi `tutk`: `miss_over_tutk_sessions_16_and_25` | `frames in time: Elapsed(())` | Windows UDP, in the fakes' sockets |

**The Windows UDP cause:** on Windows, an ICMP "port unreachable" for a
datagram a UDP socket sent shows up as `ConnectionReset` (WSAECONNRESET) on
that socket's next read. Linux and macOS don't do this. Several drivers
ended their session on any read error, and the eufy driver triggers the ICMP
itself: it sends checks to the station's port and to the three ports on each
side of it.

## 2. The real run, without a camera

[`nocamera.txt`](nocamera.txt), on the release build (HD, events and the
recording weren't checked):

| # | Step | Result |
|---|---|---|
| 1 | Default data folder (`--help`) | `C:\Users\<user>\AppData\Local\Camstead` |
| 2 | API up | after 0.7 s; `lanAddresses` **`172.31.192.1:8443`, then the PC's Wi-Fi address**. 172.31.192.1 is the WSL/Hyper-V virtual switch, and it came first in the pairing QR's `a=` too (fixed, section 5) |
| 3 | `camstead-hub pair`, then `POST /v1/pair` | owner |
| 4 | Stop | `Stop-Process`, exited |
| 5 | hub.db, identity.pk8, tls/key.pem | protected access list, the user's full control only |
| 6 | Firewall rules made | none |

## 3. LAN reachability, as a phone would see it

During both runs a Linux machine asked `https://<pc lan>:8443/v1/hub` every
5 s. **Every request timed out**, while the PC's SSH port answered every
time: the firewall drops the hub's inbound traffic silently, and over SSH
Windows showed no prompt. The PC's Wi-Fi was on the **Public** network
profile, and the archive's `New-NetFirewallRule` line has `-Profile
Private`, so on a network set to Public that rule doesn't let a phone in.
The READMEs now say to set the home network to Private.

## 4. The Windows download as a user gets it

`PC=<user>@<windows-host> PC_DIR=C:/Users/<user>/camstead-hub-release hub/release/release.sh windows sums`:
it built in 5 min 34 s (`+crt-static`), with the known LNK4217/LNK4098 warnings
for `opusic-sys`. The exe was not signed.

| Step | Result |
|---|---|
| `camstead-hub-0.1.0-windows-x86_64.zip` | 20,206,490 bytes; the same hash on the PC as in SHA256SUMS |
| Unzip (`Expand-Archive`, a fresh folder) | `camstead-hub-0.1.0-windows-x86_64\`: `camstead-hub.exe` (44 MB), `LICENSE`, `NOTICE`, `README.txt` |
| `--version` | `camstead-hub 0.1.0`; Authenticode `NotSigned` |
| Start (README: `.\camstead-hub.exe run`) | API after 0.6 s; the QR and the `camstead://pair` link printed; `webrtc listening` on :8555 ([`release-zip.txt`](release-zip.txt)) |
| Pair (`pair`, then `POST /v1/pair`) | owner |
| The camera, live view | not run |
| Stop | exited; owner-only files as above; no firewall rules |

The zip came by scp, so it carried no Mark of the Web, and SmartScreen
wasn't exercised. The desktop hub's tests
(`docs/qa/2026-10-26-desktop-hub/windows`) weren't run.

## 5. The fixes

- **UDP resets:** a new crate, `camstead-udp`, binds every UDP socket the
  hub opens (drivers, fakes, tests, examples, rs-matter's node socket) and
  turns `SIO_UDP_CONNRESET` and `SIO_UDP_NETRESET` off on Windows.
  `hub/clippy.toml` refuses the plain std and tokio binds. str0m is sans-IO,
  so the WebRTC sockets are covered too. Its Windows test sends to a closed
  port and still receives, and shows that a plain socket gets
  `ConnectionReset`.
- **Matter fake, 10013:** Hyper-V/WSL reserve TCP ports (58045-58799 here)
  inside UDP's dynamic range. The fake's `bind_pair` now picks again on
  `PermissionDenied`.
- **Matter over TCP:** an IPv6 socket on Windows is IPv6-only, so the
  hub's Matter node couldn't connect to an IPv4-mapped address over TCP.
  Commissioning took 94 s on Windows (the 90 s timeout, then UDP)
  against 4 s on Linux. That was the hub's `POST /v1/cameras` timeout
  and the restore's "no answer in time". `PlainTcp` now connects as
  plain IPv4: 5 s.
- **Pairing QR:** virtual adapters come after physical ones. The QR now
  reads `a=<wifi>:8443,172.31.192.1:8443`
  ([`nocamera-fix.txt`](nocamera-fix.txt)).

| Check (Windows, `-j 8`) | Before | With these fixes |
|---|---|---|
| `cargo fmt --all -- --check` | clean | clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean | clean (220 s; Windows-only code included) |
| `cargo test --workspace --no-fail-fast` | 1,789 passed, 12 failed, 3 ignored | **1,783 passed, 1 failed, 3 ignored** in one run (1,692 s; no hang). Linux has the same 1,783, plus the one Windows-only test |
| Python sample driver | OK | `Ran 4 tests` OK |

**The one left** was hub `tests/matter.rs`,
`a_matter_camera_through_the_hub`, about 1 run in 4 on Windows (Linux 8 of
8). Twice it stopped at "frames from the camera": the hub's Matter TCP
session sent, but its receive stayed stuck, which looks like rs-matter
0.4.1's `TcpNetwork`/async-io receive on Windows. Once it missed a motion:
the driver folded a start and an end that arrive in one read into one state,
on any OS. The motion part was then fixed (each state a read passes through
is reported); the stall had no known cause and didn't recur in the later
runs ([the summary](../README.md)). It was async-io, fixed on 2026-12-24
(`hub/vendor/README.md`).

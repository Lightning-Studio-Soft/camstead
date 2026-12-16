# The hub on macOS and Windows — 2026-10-18

**Before you run the scripts:** `export MAC=user@mac-host` (the Mac over SSH; the scripts stop if it is unset). Windows: also `export PC=user@windows-host` and `export PC_HOME=C:/Users/<name>` (the Windows PC over SSH, and its home folder as scp writes it; the Windows side itself uses `%USERPROFILE%` and `$env:USERPROFILE`).

The hub was built, tested and run natively on
the build Mac and Windows PC, each in a folder of its own, against a
test E1 Pro (reset: admin with an empty password) under the camera lock. The
snapshots and clips show a real camera's picture, so they're kept out of git
and were deleted on the machines after checking.

## Machines

| | Mac | Windows PC |
|---|---|---|
| System | macOS 26.6, Apple silicon (arm64) | Windows 11 Home 25H2 (10.0.26200), x86_64 |
| Rust | 1.98.1 (rustup, already there) | 1.98.1 (rustup, `--profile minimal` + clippy, rustfmt) in the port folder's own `RUSTUP_HOME`/`CARGO_HOME`, deleted after the runs |
| C toolchain | Xcode 27.1, CMake 4.4.4 (Homebrew) | Visual Studio 2026 (18.4) C++ tools, found by `cc` through vswhere; CMake 4.1.2; Perl unused; no NASM (not needed) |
| Folder | `~/camstead-hub-port` | `C:\Users\<user>\camstead-hub-port` |
| Viewer | Google Chrome 155, headless | Google Chrome 155, headless |

Nothing was installed system-wide, no setting or firewall rule changed, and
nothing was left running.

## Builds and tests

On the final code, what CI runs
(`make check` on Linux and macOS; its steps one by one on Windows):

| | Linux (NixOS) | macOS | Windows |
|---|---|---|---|
| fmt, clippy `-D warnings` | clean | clean | clean |
| `cargo test --workspace` | 714 passed, 0 failed, 3 ignored (51 suites) | 714 passed, 0 failed, 3 ignored (51 suites) | 715 passed, 0 failed, 3 ignored (51 suites; the access-list test is Windows only) |
| The Python sample driver | `Ran 4 tests` OK | `Ran 4 tests` OK | `Ran 4 tests` OK (Python 3.13) |
| `cargo build --release -p camstead-hub` | | 1 min 20 s | 2 min 48 s |

The 3 ignored need an S3 server or the app. On Windows the scripted
drivers ran with Git for Windows' `sh` (none skipped), and
`tests/shutdown.rs` stopped the binary with Ctrl+Break.

Before the port, the same sources:
- **macOS:** 708 passed, 1 failed: `hub_time::an_irregular_year_is_caught`
  (macOS's own time zone database is 2025b).
- **Windows:** the release binary built once NASM and the generator were
  dealt with (below), but the tests didn't compile (`libc::kill` in
  `tests/external_driver.rs`). After that, 2 failed: a folder target of
  `/nonexistent/camstead`, which isn't absolute on Windows, and the
  exports test, once free space was measured, because that PC's disk was nearly
  full.

## The real run

`run.sh` (this machine) holds the camera lock (`app/tool/lock.sh camera`)
and runs `hub_run.sh` on the Mac or `hub_run.ps1` on the PC, in the
foreground, from the port folder: a fresh hub (`--no-cloud`, data in
`./qa/data`), paired with `camstead-hub pair` and `POST /v1/pair`, adds the
camera, waits for it online, takes a snapshot, keeps a headless Chrome
viewer on the hub console's `?soak=sub` for 15 s (WebRTC from the hub to
the browser on the same machine; the browser counts decoded frames), makes
a manual recording of 10 s of the sub stream, downloads the clip, removes
the camera and stops the hub. Every call goes to 127.0.0.1, so no firewall
rule was needed. The clip and snapshot come back here and ffprobe reads
them. The camera's login is `CAM_USER` and `CAM_PASS` in `run.sh`'s
environment (unset: admin with an empty password, the reset camera of this
run); `run.sh` sends it on ssh's stdin, and `hub_run.sh` / `hub_run.ps1` read
it from there (added after these runs; not run on either machine with a
login).

```sh
docs/qa/2026-10-18-hub-macos-windows/ship.sh       # git archive of HEAD to both port folders
ssh <user>@<mac-host> '~/camstead-hub-port/mac_cargo.sh build --release -p camstead-hub'
ssh <user>@<windows-host> 'C:\Users\<user>\camstead-hub-port\cargo.cmd build --release -p camstead-hub'
docs/qa/2026-10-18-hub-macos-windows/run.sh mac docs/qa/2026-10-18-hub-macos-windows <camera>
docs/qa/2026-10-18-hub-macos-windows/run.sh windows docs/qa/2026-10-18-hub-macos-windows <camera>
```

Each run's lines are in [`mac.txt`](mac.txt) and [`windows.txt`](windows.txt):

| # | Step | macOS | Windows |
|---|---|---|---|
| 1 | Default data folder (`--help`) | `/Users/<user>/Library/Application Support/Camstead` | `C:\Users\<user>\AppData\Local\Camstead` |
| 2 | API up, LAN address | `192.0.2.20:8443` | `192.0.2.30:8443`; a VPN's 100.x address is told apart |
| 3 | `camstead-hub pair`, then `POST /v1/pair` | owner | owner |
| 4 | The camera (Reolink, factory login) | E1 Pro, online | E1 Pro, online |
| 5 | Snapshot (`?stream=sub`) | 200, JPEG 896×512 | 200, JPEG 896×512 |
| 6 | Live video, 15 s (headless Chrome, WebRTC) | 138 frames, 2 dropped, 896×512, connected | 182 frames, 34 dropped, 896×512, connected |
| 7 | Manual recording, sub | `durationMs` 10124 | `durationMs` 10181 |
| 8 | The clip, ffprobe here | H.264 High 896×512, 101 frames, 10.12 s | H.264 High 896×512, 102 frames, 10.22 s |
| 9 | Stop | Ctrl+C (SIGINT): exit 0, "shutting down" | `Stop-Process` (Ctrl+Break: `tests/shutdown.rs`) |
| 10 | hub.db, identity.pk8, tls/key.pem | `-rw-------` | protected access list, the user's full control only |
| 11 | Firewall rules made | | none |

The frame counts include the cached GOP the hub sends first; headless
Chrome renders without a GPU, hence the dropped frames. The first run of
each script had a bug of its own (macOS: the log's colours hid the viewer's
last report, though 125 frames had played; Windows: the clip id read from
the wrong level of `ManualRecording`), fixed before these runs.

## How it was run on the PC

- **rustup's `cargo.exe` and `rustc.exe` can't start over SSH**: they
  are symlinks to `rustup.exe`, and the SSH session refuses them ("The
  system cannot execute the specified program", os error 448 "untrusted
  mount point"). [`cargo.cmd`](cargo.cmd), copied to the port folder,
  calls the toolchain's own `cargo.exe` with `RUSTC` set and
  `RUSTUP_AUTO_INSTALL=0`; nothing outside that window changes.
  ([`mac_cargo.sh`](mac_cargo.sh) does the same on the Mac, with its own
  target folder.)
- **CMake 4.1 and Visual Studio 2026:** the cmake crate asks for the
  "Visual Studio 18 2026" generator, which CMake 4.1 doesn't have, so
  `opusic-sys` stopped. `cargo.cmd` sets
  `CMAKE_GENERATOR=Visual Studio 17 2022` (VS 2022's C++ tools are there).
- **NASM:** none; aws-lc-sys used its prebuilt objects
  (`hub/.cargo/config.toml`).
- **The hub stops with `Stop-Process`** in `hub_run.ps1` (as the Linux QA
  scripts `kill` it): a script in the same console can't send Ctrl+C to
  the hub alone. `tests/shutdown.rs` checks Ctrl+Break to the hub's own
  process group on every Windows test run.

## Not checked

- A phone on the home network: the PC's and the Mac's firewalls weren't
  opened (README, "Run the hub on macOS or Windows").
- The restart after a restore on Windows (`restart_hub`: a child process;
  it needs a backup from the cloud). macOS uses exec, like Linux.
- HD (the main stream), PTZ and events on these two machines.
- Windows on ARM, an Intel Mac, a Windows service or a launchd agent,
  installers and signing.

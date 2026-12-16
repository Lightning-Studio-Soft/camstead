# The app on macOS, Windows and Linux — 2026-10-26

**Before you run the scripts:** `export MAC=user@mac-host` (the Mac over SSH; the scripts stop if it is unset). Windows: also `export PC=user@windows-host` and `export PC_HOME=C:/Users/<name>` (the Windows PC over SSH, and its home folder as scp writes it; the Windows side itself uses `%USERPROFILE%` and `$env:USERPROFILE`).

ADR 0109 (the owner's plan, phase 3): the Flutter app as a client of a hub
on computers. Demo mode and a test pattern only: no real camera, no real
home (root rule 11).

## Machines

| | Linux (this machine) | Mac | Windows PC |
|---|---|---|---|
| System | NixOS, x86_64, headless under Xvfb (1440×900, Mesa llvmpipe) | macOS 26.6, Apple silicon, lid closed | Windows 11 25H2, x86_64 |
| Toolchain | `nix develop .#desktop` (clang 21, CMake 4.4, GTK 3.24, libmpv 0.41) | Xcode 27.1, FVM's Flutter 3.47.5 | Flutter 3.47.5 in `C:\Users\<user>\camstead-app-release\flutter` (owner's OK), Visual Studio 2026 18.4, NASM 3.02 in the same folder |
| Folder | the checkout | `~/dev/camstead-desktop` (rsync of `app/`, `contracts/`) | `C:\Users\<user>\camstead-app-release\src` (git archive) |

## What ran

| | Linux | macOS | Windows |
|---|---|---|---|
| Release build | `flutter build linux --release`: built | `flutter build macos --release`: `Camstead.app`, 116.5 MB, 4 min 29 s | `flutter build windows --release`: `camstead.exe`, 4 min 31 s |
| Demo journey (`integration_test/desktop_shots_test.dart`) | passed, three themes, 20 screenshots (below) | passed (Lagoon, no pair step: `SHOT_SKIP_PAIR`); no screenshots, `screencapture` has no display with the lid closed | not run: an SSH session shows no window (it needs someone at the PC) |
| What the journey saw | `platform linux native true scanner false`, window 1280×800, pairing by link | `platform macos native true scanner true`, window 1280×800 | |
| A clip | played with libmpv (0:04 of 0:12 in the shots) | AVFoundation, no error | |
| `flutter test` | `make check` (below) | | 2150 passed, 6 skipped; the 36 golden files don't load off Linux (alchemist's Linux-only config), as before |
| A real hub | below | | |

How: `linux/shots.sh` (inside `linux/headless.sh`: its own Xvfb, a D-Bus
session that starts no portal, GNOME Keyring unlocked, its own HOME),
`mac/ship.sh` then `flutter test … -d macos` on the Mac, `windows/ship.sh`
then `windows/build.ps1` on the PC (`windows/setup.ps1` installs Flutter
and NASM there once). Commands: `app/agent-notes/builds-and-release.md`
"Desktop builds".

## Checks

- `make check` in `app/` (`TMPDIR=$PWD/build/tmp`): analyze "No issues
  found!", tests "+2517: All tests passed!" (goldens included: the copy
  pass changed 21 of them, text only, and three `desktop_*` are new).
- `make check` in `hub/` for `notify` (`CARGO_INCREMENTAL=0`): fmt and
  clippy clean, `cargo test --workspace` 1765 passed, 0 failed, 3 ignored
  (215 suites), the Python sample driver's 4 tests OK.

## The Linux app against a real hub

`linux/real_hub.sh` (`nix develop .#rust`): a fresh hub on its own ports
(no cloud), its owner paired with curl, the fake ONVIF camera in front of
a test pattern (mediamtx and ffmpeg, H.264); a second `camstead-hub pair`
link for the app, given as a camstead:// link would be
(`IncomingLinks`); the app asks to join (ADR 0107) and waits; the owner
approves it as a member with curl; the app opens the camera live
(`integration_test/desktop_hub_test.dart`). Its lines:
[`real_hub/qa.txt`](real_hub/qa.txt).

| # | Step | Result |
|---|---|---|
| 1 | A fresh hub on :18631, its owner paired with curl | owner |
| 2 | The fake ONVIF camera added | "QA pattern", online |
| 3 | The app given the second link | the pair screen asks, "Waiting for approval" |
| 4 | The owner approves the request (`POST /v1/pair/requests/{id}/approve`, member) | HTTP 201; the request said `"deviceName":"main","platform":"desktop"` (this machine's host name) |
| 5 | The app, let in | "main · desktop · member" from its own token |
| 6 | Live view of the pattern | first frame (sub) in 666 ms, still live after 5 s |
| 7 | The hub's devices | "Owner (QA)" android owner, "main" desktop member |

| # | Screen | File |
|---|---|---|
| 1 | Waiting for approval | [01_waiting.png](real_hub/01_waiting.png) |
| 2 | Let in | [02_approved.png](real_hub/02_approved.png) |
| 3 | Cameras, the pattern's picture | [03_cameras.png](real_hub/03_cameras.png) |
| 4 | Live view beside the list (WebRTC from the hub) | [04_live.png](real_hub/04_live.png) |

The first run crashed the app as live view started: under `headless.sh`
there was no sound server, and flutter_webrtc's libwebrtc opens an audio
device. With a PulseAudio null sink it plays (`headless.sh` starts one).
A real Linux desktop has PulseAudio or PipeWire; one without would crash
the same way.

## The Linux release build itself

`linux/release_checks.sh` (inside `headless.sh`), the release bundle with
no test driver: [`linux/release/release.txt`](linux/release/release.txt).

| # | Check | Result | File |
|---|---|---|---|
| 1 | Started with a camstead:// link (to nowhere: port 9) | the pair screen opens with it, "Can't reach your hub" | [01_started_with_a_link.png](linux/release/01_started_with_a_link.png) |
| 2 | Started again with another link while it runs | the second process exits 0 at once; still one window, the link's pair screen on top (its back arrow) | [02_second_launch_handed_over.png](linux/release/02_second_launch_handed_over.png) |
| 3 | No Secret Service (`NO_KEYRING=1`) | "Keyring needed", Retry | [03_no_keyring.png](linux/release/03_no_keyring.png) |

The third first crashed at launch (App lock read its secret before the
check could show the page); App lock now loads once the keyring answers.

## Screenshots (Linux, demo mode)

Captured from the Xvfb screen by `linux/shots.sh` at each
`CAMSTEAD_SHOT`, cropped to the 1280×800 window (Xvfb has no window
manager, so no title bar). Build: this branch, debug (`flutter test -d
linux`).

| # | Screen | File |
|---|---|---|
| 1 | Welcome (Pair hub with a link icon: no scanner) | [01_welcome.png](linux/shots/01_welcome.png) |
| 2 | Pair: paste the hub's link on the page | [02_pair.png](linux/shots/02_pair.png) |
| 3 | Cameras, Lagoon | [03_lagoon_cameras.png](linux/shots/03_lagoon_cameras.png) |
| 4 | Live view beside the list, Lagoon | [04_lagoon_live.png](linux/shots/04_lagoon_live.png) |
| 5 | A clip playing (libmpv), Lagoon | [05_lagoon_clip.png](linux/shots/05_lagoon_clip.png) |
| 6 | Settings, Lagoon | [06_lagoon_settings.png](linux/shots/06_lagoon_settings.png) |
| 7 | Settings → Hub, People, Lagoon | [07_lagoon_hub.png](linux/shots/07_lagoon_hub.png) |
| 8 | Notifications (no alert pictures), Lagoon | [08_lagoon_notifications.png](linux/shots/08_lagoon_notifications.png) |
| 9–14 | The same, Lagoon Night | [09](linux/shots/09_lagoon_night_cameras.png), [10](linux/shots/10_lagoon_night_live.png), [11](linux/shots/11_lagoon_night_clip.png), [12](linux/shots/12_lagoon_night_settings.png), [13](linux/shots/13_lagoon_night_hub.png), [14](linux/shots/14_lagoon_night_notifications.png) |
| 15–20 | The same, Sunrise | [15](linux/shots/15_sunrise_cameras.png), [16](linux/shots/16_sunrise_live.png), [17](linux/shots/17_sunrise_clip.png), [18](linux/shots/18_sunrise_settings.png), [19](linux/shots/19_sunrise_hub.png), [20](linux/shots/20_sunrise_notifications.png) |

The demo's own device is still "Pixel 9" (the demo data); a computer
paired to a real hub shows as itself (the real-hub run above).

## Not checked

- The Windows app on screen, its notifications, Windows Hello, the
  registry's camstead:// link opening it (the owner's session).
- The Mac app on screen, its menu bar and notifications (the lid was
  closed; `app_menu_bar_test.dart` checks the menus).
- Local notifications on any real desktop; Google and Apple sign-in on
  computers (the Desktop OAuth client and the Mac's signing are the
  owner's).
- The demo clip under Xvfb looks washed out (its light greys white)
  where ffmpeg's frame of the same file is grey: llvmpipe or media_kit's
  rendering, to check on a real Linux desktop.
- H.265 clips on Windows (Media Foundation needs the HEVC extension).
- Wayland: under it a Linux window can't be placed, only sized.

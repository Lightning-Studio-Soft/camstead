# The desktop app as the hub — 2026-10-26/27

**Before you run the scripts:** `export MAC=user@mac-host` (the Mac over SSH; the scripts stop if it is unset). Windows: also `export PC=user@windows-host` and `export PC_HOME=C:/Users/<name>` (the Windows PC over SSH, and its home folder as scp writes it; the Windows side itself uses `%USERPROFILE%` and `$env:USERPROFILE`).

ADR 0109, "The desktop hub" (the owner's plan, phase 4): on macOS,
Windows and Linux the hub runs inside the app, as the home's hub, in the
menu bar or tray and opening at login. A test pattern behind the fake
ONVIF camera only, no real camera, no real home (root rule 11).

## Machines and builds

| | Linux (this machine) | Mac | Windows PC |
|---|---|---|---|
| System | NixOS x86_64, headless (Xvfb 1440×900, its own D-Bus session, GNOME Keyring, PulseAudio null sink) | macOS 26.6, Apple silicon, lid closed, firewall off | Windows 11 25H2 x86_64 |
| Hub library | `tool/build_native.sh linux`: the hub's Debian bookworm builder, 52 MB, needs glibc 2.34 and `GLIBCXX_3.4` at most (`libstdc++`, `libgcc_s`, `libm`, `libc`) | `tool/build_native.sh macos`: arm64 and x86_64, macOS 11, 13 `camstead_*` exports; Flutter joins them into a universal `Contents/Frameworks/camstead_embed.framework` (`@rpath/camstead_embed.framework/camstead_embed`, signed ad hoc with the app) | `tool/build_native.sh windows`: `camstead_embed.dll`, 55.9 MB, static CRT (only system DLLs), 13 exports |
| App build | `flutter build linux --debug` and `flutter test -d linux` (debug) | `flutter build macos --release`: `Camstead.app`, 208.4 MB, universal; `flutter test -d macos` (debug) | `build_hub.ps1`: `flutter build windows --release`, `camstead.exe` beside `camstead_embed.dll`, 244 s |
| Folder | the checkout; app B in `linux/private/client-app` | `~/dev/camstead-desktop-hub` (`mac/ship.sh`) | `C:\Users\<user>\camstead-app-release\src-hub` (`windows/ship.sh`) |

## Linux: the whole journey (`linux/as_hub.sh`)

`nix develop .#rust -c docs/qa/2026-10-26-desktop-hub/linux/as_hub.sh <out>`
from the root. App A (`integration_test/desktop_as_hub_test.dart`, run by
`linux/hub_journey.sh` with a StatusNotifierWatcher of its own,
`linux/sni_watcher.dart`, standing in for the desktop's tray) and app B
(`integration_test/desktop_hub_test.dart` from the desktop clients' QA,
in a copy of `app/`), each in its own headless session and home. Its
lines: [`linux/run/qa.txt`](linux/run/qa.txt); the apps' own:
[`linux/run/hub/results.txt`](linux/run/hub/results.txt),
[`linux/run/client/results.txt`](linux/run/client/results.txt).

| # | Step | Result |
|---|---|---|
| 1 | The test pattern (mediamtx, ffmpeg) behind the fake ONVIF camera | at 127.0.0.1:18145 |
| 2 | App A: Welcome → This computer | the hub inside the app on 127.0.0.1:8443, home mode, home network 192.0.2.10:8443, sealed; 0.8 to 8.3 s (8.3 s with `make check` running beside it); keep-alive running, login item on, tray shown |
| 2 | Its tray, as the watcher saw it | a StatusNotifierItem `com.mycamstead.app`, title "Camstead hub", status Active, the app's icon; menu Open Camstead, Pair a phone, Quit Camstead |
| 2 | Settings → Hub, Pair a phone | Use as hub On, Open at login On, Keep awake off; the hub's QR |
| 3 | App B opens the link | asks to join, "Waiting for approval" |
| 4 | App A: the request appears on Pair a phone, approved in People | B in after 3 to 4 s, as a viewer |
| 4 | App A's window closed (its close button) | hidden; the app still runs; its hub answers on 8443 ("Home", 1 camera); `hub.lock` in `$XDG_DATA_HOME/camstead/hub` held by the app's process; `~/.config/autostart/com.mycamstead.app.desktop` with `Exec="…/camstead" --hidden` |
| 4 | A standalone `camstead-hub` started on 8443 meanwhile | refused at once: "another hub on this computer answers on port 8443: stop it first (the Camstead app's "Use as hub", or another camstead-hub), or give this one --port" |
| 5 | App B, with A's window closed | the camera online, live view first frame (sub) in 389 to 611 ms, still live after 5 s |
| 6 | The watcher clicks the tray's Open Camstead | A's window comes back; the hub's devices: "main" desktop owner (A), "main" desktop viewer (B) |

| # | Screen | File |
|---|---|---|
| 1 | A: Welcome on a computer, This computer | [hub/01_welcome.png](linux/run/hub/01_welcome.png) |
| 2 | A: Cameras, the pattern | [hub/02_cameras.png](linux/run/hub/02_cameras.png) |
| 3 | A: Settings → Hub as the hub | [hub/03_hub_settings.png](linux/run/hub/03_hub_settings.png) |
| 4 | A: Pair a phone | [hub/04_pair_a_phone.png](linux/run/hub/04_pair_a_phone.png) |
| 5 | A: Pair a phone, a request waiting | [hub/05_asked.png](linux/run/hub/05_asked.png) |
| 6 | A: approving it | [hub/06_approve.png](linux/run/hub/06_approve.png) |
| 7 | A: back from the tray | [hub/07_back_from_the_tray.png](linux/run/hub/07_back_from_the_tray.png) |
| 8 | B: waiting for approval | [client/01_waiting.png](linux/run/client/01_waiting.png) |
| 9 | B: let in | [client/02_approved.png](linux/run/client/02_approved.png) |
| 10 | B: Cameras through A's hub | [client/03_cameras.png](linux/run/client/03_cameras.png) |
| 11 | B: live view through A's hub | [client/04_live.png](linux/run/client/04_live.png) |

Captured from the Xvfb screen at each `CAMSTEAD_SHOT`, cropped to the
1280×800 window (no window manager: no title bar). Lagoon, debug builds
of this branch. The line under the QR said "Works once, until …" in this
run; it says "Works until …" now (a console code lets up to five phones
ask), as in the goldens.

How the first runs failed, fixed since: FVM looked for its SDKs in the
run's own home (`FVM_CACHE_PATH`); pumping frames while the window is
hidden waits for ever (the journeys wait without frames then); the
watcher clicked a menu item id from before the app set its menu again.

## The Mac (`integration_test/desktop_hub_smoke_test.dart`)

On the Mac, over SSH, with `--dart-define=CLEAN_UP=true
--dart-define=MEMORY_SECRETS=true` (the login keychain is locked to a
process started over SSH: errSecInteractionNotAllowed, -25308, at the
first write):

| Step | Result |
|---|---|
| The hub library | loads; the hub on 127.0.0.1:8443, home mode, home network 192.0.2.20:8443, sealed |
| The login item (`SMAppService.mainApp`, macOS 26.6) | **on** (the debug build in `build/macos/Build/Products/Debug`); the first run read `notFound` for a never-registered app and didn't register it: now it counts as off |
| The menu-bar item | shown (Open, Pair a phone, Quit) |
| A phone asks (`POST /v1/pair` to 192.0.2.20:8443, `requests: 1`) | HTTP 202, the request in People, approved, the phone's own token then HTTP 200 on `/v1/cameras` |
| The window's close | hidden; the hub answers (HTTP 200); the window comes back |
| Clean up | Use as hub off, the login item **off**, the hub erased |
| `All tests passed!` | 18 s |

Also on the Mac: `tool/build_native.sh ios` and `flutter build ios
--no-codesign`: `Runner.app`, 94.5 MB (app_links, media_kit_video and
wakelock_plus from phase 3 included; media_kit_video and webcrypto still
go through CocoaPods).

Not done on the Mac: the iPhone Simulator pairing (its live view needs
the lid open); the real keychain path (the owner's session); a login at
boot (`launchedAsLoginItem`).

## Windows

On the PC over SSH (`windows/hub_tests.ps1`, the hub release folder's
Rust): `camstead-hub --lib instance` 4 passed, `--test one_hub` 1 passed,
`--test shutdown` 1 passed, `camstead-embed` 11 passed (its new refusal
test included). The app built with the DLL beside it (`build_hub.ps1`).
Seeing it, the tray, the Run key, the firewall's UAC prompt and the smoke
journey need someone at the PC.

## Android

`make native` (arm64-v8a, armeabi-v7a, x86_64 with the hub lock) and
`flutter build apk --debug`: built.

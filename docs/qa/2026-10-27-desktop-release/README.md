# The desktop downloads: DMG, installer, AppImage — 2026-10-27

ADR 0109, "Packaging and updates" (the owner's plan, phase 5): the three
downloads built by `app/release/desktop.sh` (`app/release/README.md`),
checked on each system as a user would get them, the "Update available"
check, and the site's `/download`. Demo mode only (root rule 11).

## What was built

Version 0.1.0 (23), with the hub library of the same commit. The Mac and
the PC built from `5ff38eb5`, Linux from `275b1490` (the commit between
them changes only `site/` and `cloud/infra/site`). Not published, not
signed. [`SHA256SUMS`](SHA256SUMS) and [`release.json`](release.json) as
`desktop.sh sums` wrote them.

| File | Size | sha256 | Built on |
|---|---|---|---|
| `camstead-0.1.0-macos-universal.dmg` | 91,424,876 B | `062b570d…7bb01a` | the Mac: macOS 26.6, Xcode 27.1, Flutter 3.47.5 (FVM), the hub release folder's Rust 1.98.1; ad hoc |
| `camstead-0.1.0-windows-x86_64-setup.exe` | 37,710,444 B | `fd1fa13e…aa02479` | the PC: Windows 11, Flutter 3.47.5 and NASM in `camstead-app-release`, Rust 1.98.1 in `camstead-hub-release`, Inno Setup 7.1.0 portable; unsigned |
| `camstead-0.1.0-linux-x86_64.AppImage` | 51,137,016 B | `e91b8cd8…7086681` | here: the hub library in the hub's Debian bookworm builder (GLIBC_2.34, GLIBCXX_3.4), the app in the Ubuntu 22.04 builder with libmpv 0.41.0, FFmpeg 8.1.3, libplacebo 7.387.0; 16 bundled libraries, 128 MB unpacked, needs GLIBC_2.35 and GLIBCXX_3.4.29 at most |

## Linux

| # | Check | Where | Result |
|---|---|---|---|
| 1 | Every ELF file finds every library (`ldd`), and the app, libmpv, the tray's library and libsecret resolve every symbol (`ldd -r`) | Debian 12 and Ubuntu 22.04 containers with only GTK 3, GL, EGL, GL ES, GBM, libpulse and ALSA ([`linux/containers.sh`](linux/containers.sh)) | 34 ELF files, nothing missing, 0 undefined symbols, on both ([`debian-12.txt`](linux/containers/debian-12.txt), [`ubuntu-22.04.txt`](linux/containers/ubuntu-22.04.txt)) |
| 2 | `AppRun` with `LD_BIND_NOW=1` and no display | same | every symbol bound; it stops where GTK asks for a display |
| 3 | First run: the launcher for `$APPIMAGE` (`camstead://` links, the icon); `--remove-desktop-file` | same | written; removed |
| 4 | With a screen: Welcome, Try demo, History, a clip | Debian 12 and Ubuntu 22.04 containers with Xvfb, D-Bus, GNOME Keyring, PulseAudio, Mesa ([`linux/container_demo.sh`](linux/container_demo.sh)) | the clip plays (0:07 of 0:12 after 9 s) on both; media_kit's software output (X11) |
| 5 | Here, as a NixOS user runs it (`appimage-run`, through the binfmt handler) under Xvfb ([`linux/xvfb_session.sh`](linux/xvfb_session.sh)) | NixOS, Xvfb 1440×900 | Welcome offers This computer (the hub library is there); demo; a clip plays (0:06); Settings; `camstead://` registered: the launcher, `mimeinfo.cache`, `mimeapps.list` default ([`registration.txt`](linux/here/registration.txt)) |
| 6 | The update check | 4 and 5 | here: read once, nothing published yet (the site answers 404), silent; Ubuntu's container has no CA certificates: "[updates] no release.json (HandshakeException…)" in the log, nothing on screen |

Before libmpv was built from source, the AppImage carried Ubuntu 22.04's
mpv 0.34 (124 MB, about 140 libraries): its clips stayed on the first
frame at 0:00 in both containers and here, as with Debian 12's 0.35
swapped in; Debian 13's 0.40 played. On Debian bookworm's libraries the
AppImage needed glibc 2.36 (libarchive's `arc4random_buf`), so it couldn't
run on Ubuntu 22.04.

| # | Screen | File |
|---|---|---|
| 1 | Debian 12: Welcome | [`linux/debian12/01_welcome.png`](linux/debian12/01_welcome.png) |
| 2 | Debian 12: Try demo, the cameras | [`linux/debian12/02_demo.png`](linux/debian12/02_demo.png) |
| 3 | Debian 12: History | [`linux/debian12/03_history.png`](linux/debian12/03_history.png) |
| 4 | Debian 12: a clip, just opened | [`linux/debian12/04_clip_start.png`](linux/debian12/04_clip_start.png) |
| 5 | Debian 12: the clip 6 s later | [`linux/debian12/05_clip_later.png`](linux/debian12/05_clip_later.png) |
| 6 | Ubuntu 22.04: Welcome | [`linux/ubuntu2204/01_welcome.png`](linux/ubuntu2204/01_welcome.png) |
| 7 | Ubuntu 22.04: the cameras | [`linux/ubuntu2204/02_demo.png`](linux/ubuntu2204/02_demo.png) |
| 8 | Ubuntu 22.04: History | [`linux/ubuntu2204/03_history.png`](linux/ubuntu2204/03_history.png) |
| 9 | Ubuntu 22.04: a clip, just opened | [`linux/ubuntu2204/04_clip_start.png`](linux/ubuntu2204/04_clip_start.png) |
| 10 | Ubuntu 22.04: the clip 6 s later | [`linux/ubuntu2204/05_clip_later.png`](linux/ubuntu2204/05_clip_later.png) |
| 11 | Here (NixOS): Welcome | [`linux/here/01_welcome.png`](linux/here/01_welcome.png) |
| 12 | Here: the cameras | [`linux/here/02_demo.png`](linux/here/02_demo.png) |
| 13 | Here: a clip playing | [`linux/here/03_clip.png`](linux/here/03_clip.png) |
| 14 | Here: Settings (no update: nothing published) | [`linux/here/04_settings.png`](linux/here/04_settings.png) |

All in the default theme (Lagoon, light), 1440×900 screens, the app's
window at 1280×800; `import -window root` (ImageMagick). Under Xvfb the
software renderer (llvmpipe) draws.

## macOS (the Mac, over SSH, lid closed)

[`mac/check.sh`](mac/check.sh) on the DMG, as a browser download
([`mac/check.txt`](mac/check.txt)):

| Check | Result |
|---|---|
| The DMG | UDZO, `hdiutil verify` ok, unsigned: `spctl` "rejected, no usable signature" |
| On it | `Camstead.app` and `Applications` → `/Applications` |
| The app copied out with ditto, quarantined like a Safari download | Gatekeeper: **rejected** (ad hoc, as expected: only the signed and notarized build opens without a warning) |
| Signature | `codesign --verify --deep --strict` ok; ad hoc, no team, no hardened runtime (see below); entitlements: camera, audio input |
| Architectures | app x86_64 and arm64; `camstead_embed.framework` x86_64 and arm64, install name `@rpath/camstead_embed.framework/camstead_embed`, minos 11.0; app minimum macOS 12.0, 0.1.0 (23) |
| Opened (a copy without the quarantine, `open -n -g`) | running after 12 s with `camstead_embed`, `media_kit_video`, `WebRTC`, `FlutterMacOS`, `App` and the plugins' frameworks loaded from `Contents/Frameworks`; then stopped |

The first DMG was signed ad hoc **with** the hardened runtime: it stopped
at launch ("Library not loaded: @rpath/media_kit_video.framework … mapping
process and mapped file (non-platform) have different Team IDs", in
`~/Library/Logs/DiagnosticReports`). Xcode's own ad hoc Release build,
copied elsewhere, failed the same way; without the runtime it runs, and
so `mac_build.sh` leaves it off when ad hoc. Not run: the signed and
notarized build (the login keychain is locked over SSH: "User interaction
is not allowed"; `notarytool` says `keychainLocked`), the x86_64 slice (no
Rosetta on the Mac), anything on the screen.

## Windows (the PC, over SSH)

[`windows/install_check.ps1`](windows/install_check.ps1) on the installer
([`windows/install_check.txt`](windows/install_check.txt)): 33 checks, all
pass.

| Check | Result |
|---|---|
| Setup's manifest | `requestedExecutionLevel="asInvoker"`; its log: "Administrative install mode: No" |
| Files | `%LOCALAPPDATA%\Programs\Camstead`: `camstead.exe` (Camstead 0.1.0+23, Lightning Studio LLC), `flutter_windows.dll`, `camstead_embed.dll`, `data\`, `LICENSE.txt`, `NOTICE.txt`, `unins000.exe` |
| Start menu shortcut | `…\Start Menu\Programs\Camstead.lnk` → the exe; `System.AppUserModel.ID` = `LightningStudio.Camstead`; `ToastActivatorCLSID` = `{D9F30B07-5A72-4C4C-9904-8B7774912D41}` |
| Registry (HKCU) | `camstead://`: "URL:Camstead", `URL Protocol`, `"…\camstead.exe" "%1"`; the activator's `LocalServer32`; the uninstall entry (Camstead 0.1.0, Lightning Studio LLC); no Run entry |
| Played: what the app writes as the hub | a Run entry `"…\camstead.exe" --hidden`, its Startup apps state, the notification plugin's two keys, the two "Camstead hub" rules (TCP 8443, UDP 8555) for the exe, and a rule of the same name for another program |
| Uninstall (`/VERYSILENT`) | the folder, the shortcut, `camstead://`, the activator, the uninstall entry, the Run and Startup apps entries, the notification keys and the app's two firewall rules gone; the other program's rule kept |

The PC's SSH session is elevated (High Mandatory Level), so the
uninstaller's administrator prompt for the firewall rules passed without a
window; in a user's session Windows asks (UAC). Inno Setup 7.1.0 went
into `C:\Users\<user>\camstead-app-release\innosetup` with `/PORTABLE=1
/CURRENTUSER`: no uninstall entry, no `HKCU\Software\Jordan Russell`, no
Start menu. Not seen: anything on the screen (SSH has no desktop): the
wizard, SmartScreen, a notification, a click on an alert opening the app.

## The site

`make build` and `make shots` in `site/` (Chromium, 1280 and 390 wide,
light and dark); `node redirects.test.mjs` in `cloud/infra/site` (22 cases,
`/download` and `/downloads/app/…` included). Shots of the pages that
changed:

| # | Screen | File |
|---|---|---|
| 1 | Home, desktop, light (the soon line links Downloads; Download in the nav) | [`site/01_index_desktop_light.png`](site/01_index_desktop_light.png) |
| 2 | Home, phone, light (the nav keeps Download and Support) | [`site/02_index_phone_light.png`](site/02_index_phone_light.png) |
| 3 | Home, desktop, dark | [`site/03_index_desktop_dark.png`](site/03_index_desktop_dark.png) |
| 4 | Home, phone, dark | [`site/04_index_phone_dark.png`](site/04_index_phone_dark.png) |
| 5 | /hub, desktop, light (the app as the hub, a link to /download) | [`site/05_hub_desktop_light.png`](site/05_hub_desktop_light.png) |
| 6 | /hub, phone, light | [`site/06_hub_phone_light.png`](site/06_hub_phone_light.png) |
| 7 | /hub, desktop, dark | [`site/07_hub_desktop_dark.png`](site/07_hub_desktop_dark.png) |
| 8 | /hub, phone, dark | [`site/08_hub_phone_dark.png`](site/08_hub_phone_dark.png) |
| 9 | /download, desktop, light | [`site/09_download_desktop_light.png`](site/09_download_desktop_light.png) |
| 10 | /download, phone, light | [`site/10_download_phone_light.png`](site/10_download_phone_light.png) |
| 11 | /download, desktop, dark | [`site/11_download_desktop_dark.png`](site/11_download_desktop_dark.png) |
| 12 | /download, phone, dark | [`site/12_download_phone_dark.png`](site/12_download_phone_dark.png) |

## The app

`make check` in `app/`. "Update available": `test/core/updates/app_updates_test.dart`
(the fixture, `sums.sh`'s own output, versions and builds, once a day,
silent failures, a timeout, no URL, a local HTTP server), the Settings row
(`test/features/settings/update_row_test.dart`) and its golden
(`test/goldens/goldens/linux/desktop_settings_update.png`: Lagoon 1×,
Lagoon Night 2×, Sunrise 1×).

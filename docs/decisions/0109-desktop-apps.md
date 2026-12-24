# Desktop apps: the app as a client on macOS, Windows and Linux

Date: 2026-10-26. Status: accepted 2026-10-27 and built: the desktop clients,
then the desktop hub, packaging and updates (below).

## Context

The goal (2026-10-26) is the Flutter app on computers: macOS,
Windows and Linux, as a direct download (a notarized DMG, a signed
Windows installer; ADR 0110 sells Plus there through Stripe). The app ran
on iOS and Android only. About 36 `Platform.is*` and
`defaultTargetPlatform` checks in 16 files decided what each OS offered,
and several plugins have no desktop side: no FCM, no geofences, no
gallery, `permission_handler` has nothing on macOS and a stub on Windows,
`video_player` has no Windows or Linux, `mobile_scanner` no Windows or
Linux. About 99 English strings said "phone".

## Decision

1. **Runners** (`app/macos`, `app/windows`, `app/linux`, from `flutter
   create`):
   - **IDs:** the bundle ID `com.mycamstead.app` on macOS (the same App
     ID as iOS), the application ID `com.mycamstead.app` on Linux,
     "Camstead" by Lightning Studio LLC in Windows' version resource;
     icons from the app's (`tool/desktop_icon.sh`: the phone icon as a
     rounded square).
   - **The window:** 1280 by 800 the first time, centered, at least 400
     by 600, then where it was left (macOS: the window's own frame
     autosave; Windows and Linux: `window_manager`, `DesktopWindow`).
   - **One app at a time:** a second launch hands its `camstead://` link
     to the running app and brings it forward (`app_links`). macOS
     registers the scheme in Info.plist, Windows for the current user at
     each launch (no administrator), Linux through
     `linux/packaging/com.mycamstead.app.desktop` (the AppImage writes its
     own on first run: "Packaging and updates" below).
   - **macOS:** usage strings for the camera, microphone, Bluetooth and
     local network; the hardened runtime with the camera and audio-input
     entitlements; no App Sandbox (a direct download reaches LAN hubs
     and cameras freely). No Sign in with Apple entitlement: a computer
     signs in to Apple in the browser (ADR 0111, 2026-10-27). No Bonjour
     list: the app browses nothing (hubs come from a QR code or a link,
     ADR 0107).
2. **One place says what each OS can do:** `PlatformCaps`
   (`lib/core/platform/platform_caps.dart`) replaces every platform
   check. It keeps two things apart: what the screens offer (follows the
   OS) and whether the OS's plugins are there (`native`, false in host
   tests, where every plugin-backed service stays off as before). Tests
   say which OS with `PlatformCaps.debugOverride` (or
   `debugDefaultTargetPlatformOverride`, which it follows in host tests).
3. **The gaps, filled or hidden:**

   | | macOS | Windows | Linux |
   |---|---|---|---|
   | Clips (`video_player`) | AVFoundation | Media Foundation (`video_player_win`) | the system's libmpv (`video_player_media_kit`, `media_kit_libs_linux`) |
   | Pairing | the scanner, or paste | paste the link on the page | paste the link on the page |
   | Matter, a camera's sticker, HomeKit | scan or type | type | type |
   | Alerts | while the app runs: local notifications from the hub's live updates | same | same |
   | Google and Apple sign-in | the cloud's page in the browser (ADR 0111) | same | same |
   | App lock | Touch ID or the PIN | Windows Hello or the PIN | the PIN |
   | Secrets | the login keychain | DPAPI | the Secret Service |
   | Save, share | Save as, Copy link | same | same |

   - **No FCM on a computer.** The hub's `event` and `ring` live updates
     now carry `notify` (`contracts/hub-api.md`), decided per device by
     the rule pushes use (`Grant::alert`: Away mode or a ring, the
     cameras it sees, its mutes and quiet hours), without a push
     registration. The app (`SocketAlerts`) shows only what the hub
     marks, so the rules stay on the hub; someone asking to join alerts
     too. Only the active hub is followed while the app runs; a Mac asks
     to show alerts once a real hub is open.
   - **Google and Apple in the browser** (replaced 2026-10-27 by ADR
     0111): Camstead cloud's page, handed back to the app on loopback as
     a one-time code. No Desktop OAuth client, no secret in the app, and
     Apple on Windows and Linux too.
   - **Linux without a Secret Service** (no GNOME Keyring or KWallet)
     can't keep tokens: the app shows "Keyring needed" with Retry instead
     of failing at pairing.
   - **Hidden on a computer:** this device's presence and location in
     Home & Away (a computer stays home; the household's rules and
     schedules stay), alert pictures (a computer's alerts are words),
     Hide in app switcher, UnifiedPush and the Bluetooth Wi-Fi setup
     (Use as hub too, until phase 4: "The desktop hub" below). Plans say
     "Not sold here" until ADR 0110's app part.
   - **permission_handler** is called only on phones; a refused
     microphone opens the privacy pane on macOS and Windows
     (`system_settings.dart`) and offers nothing on Linux.
4. **Look and feel:** a short fade between pages on computers
   (`CsDesktopPageTransitionsBuilder`), scrollbars from the theme's
   tokens, Material's density per platform, the Mac's menu bar (About,
   Settings ⌘, Hide, Quit, Window; `AppMenuBar`). The adaptive layout
   (ADR 0108) does the rest.
5. **Copy:** "device" where a phone and a computer both read it
   ("Paired devices", "This device was removed"); what only a phone does
   keeps "phone" (Phone only, Use as hub). `desktop_copy_test.dart`
   checks the screens a computer shows. People shows a computer's own
   icon (`deviceIcon`).
6. **The app's database** (paired hubs, the camera cache): in the
   app's support folder on a computer (path_provider's
   `getApplicationSupportDirectory`; on Linux
   `~/.local/share/com.mycamstead.app`), not Documents (2026-10-27,
   before the first release; `AppDatabase.open`). Documents is the
   user's own folder there, and a Linux without `xdg-user-dirs` has none:
   the app showed no window. Phones keep it in Documents, where it has
   always been.

## Consequences

- One codebase for five OSes; a platform question is a `PlatformCaps`
  getter, testable without the OS.
- Two video backends: the OS's decoder on Windows (H.265 needs the HEVC
  extension there) and libmpv on Linux (the AppImage carries its own:
  "Packaging and updates").
- A computer hears alerts only while the app runs, and only from the
  active hub; the tray and starting at login come with the desktop hub.
- The macOS app's keychain items are tied to its signature: a rebuilt,
  differently signed app asks for keychain access again.
- The Windows app writes `HKCU\Software\Classes\camstead` at launch; the
  installer will write the same and remove it.

## The desktop hub (phase 4, 2026-10-27)

On a computer the app can **be the hub**, like
Android's Use as hub, so someone with only a computer installs one app.
The standalone hub (`hub/release/`) stays for headless machines, Docker
and servers.

1. **The hub library on computers:** `camstead-embed` as a macOS dylib
   (arm64 and x86_64, macOS 11, install name `@rpath/…`; Flutter wraps it
   in a framework in `Contents/Frameworks` and signs it with the app), a
   Windows DLL (x64, the MSVC runtime linked statically) and a Linux `.so`
   (x86_64, built in the hub's Debian bookworm builder: glibc 2.34 and
   `GLIBCXX_3.4` at most, never a nix build). `tool/build_native.sh macos`
   (on the Mac, the hub release folder's Rust), `windows` (from here, on
   the PC with its Rust) and `linux` (the container). The build hook
   bundles them; a computer build without one adds nothing (the app
   says "This computer can't run the hub"), while a phone without its
   library still stops the build.
2. **Same hub, a computer's ports and folder:** the same `NativePhoneHub`
   as on phones, on **8443 and UDP 8555** (a hub's own, so firewall rules,
   VPN addresses and the standalone hub's docs match), its data in
   `~/Library/Application Support/com.mycamstead.app/hub`,
   `%LOCALAPPDATA%\Camstead App\hub` or `$XDG_DATA_HOME/camstead/hub`:
   never the standalone hub's folder (its database is plain, this one
   sealed).
3. **Its key (ADR 0044) on computers:** the login keychain on macOS (its
   own account, `first_unlock_this_device`, never synchronizable; the
   data protection keychain needs a provisioning profile a direct
   download doesn't have), the Credential Manager's DPAPI-held key on
   Windows (`CRED_PERSIST_LOCAL_MACHINE`), the Secret Service on Linux,
   each under its own item. Linux without a Secret Service: the hub is
   off, and Welcome and Settings say "The hub needs your keyring".
4. **Kept running** (`DesktopHubKeepAlive`, the runners'
   `camstead/desktop_hub` channel, `DesktopShell`): while it's the home's
   hub,
   - closing the window hides it (macOS also leaves the Dock: accessory
     activation policy), and ⌘Q, Quit or a logout stops the hub cleanly
     before the app ends;
   - a menu-bar item (macOS, an SF Symbol) or tray icon (Windows'
     notification area; Linux's StatusNotifierItem through
     libayatana-appindicator, loaded at run time so the app starts
     without it) with **Open Camstead, Pair a phone, Quit Camstead**;
   - it opens **at login, hidden**: macOS `SMAppService.mainApp` (macOS
     13; "Needs approval" opens Login Items), Windows the current user's
     `Run` key with `--hidden` (Startup apps' switch read back), Linux an
     XDG autostart file with `--hidden`. A login launch that finds it no
     longer the hub shows the window;
   - optional **Keep awake**: an IOKit assertion against idle sleep
     (macOS), `SetThreadExecutionState` (Windows), logind's inhibitor
     through `systemd-inhibit` around a `tail --pid` of the app (Linux).
     The display may still sleep. No package: the tray and login-item
     packages on pub.dev (2026-10-26) were either a new rewrite on an
     immature native library (tray_manager 0.8.0) or unmaintained, and a
     dlopened appindicator keeps the Linux app starting without it.
   - GNOME has no tray without the AppIndicator extension: the app then
     says "No tray icon on this desktop", and the window still hides
     (reopen it from the app's launcher: a second launch shows the
     running app's window).
5. **One hub per computer:** the app is one instance (`app_links`), and
   every hub, the app's and the standalone one, takes **`hub.lock`** in
   its data folder (an OS lock that dies with the process) and refuses to
   start while **another hub answers on its API port** (a connection to
   loopback, which a wildcard listener also takes; binding alone isn't
   enough on macOS, where `SO_REUSEADDR` lets a loopback and a wildcard
   listener share a port). The message names the other hub. Before
   starting its own, This computer asks `GET /v1/hub` on 8443 (no token,
   loopback only) and offers "Pair hub" with a hub already running there.
6. **Flows:** Welcome on a computer offers **This computer** in place of
   Phone only: it sets up like Phone only (pairs as owner over loopback),
   then switches to home mode. Set up a hub offers Use this computer
   first and the web page for another computer; the On a computer page
   offers This computer too. Settings → Hub keeps Use as hub (the switch
   to and from this computer only) and adds Open at login, Keep awake,
   Windows' Firewall and **Pair a phone**: the hub's own link as a QR
   (10 minutes), which, once the hub has an owner, makes whoever scans it
   ask to join (ADR 0107); the asks show there and are approved in
   People. "Pair a phone" keeps "phone": the QR is for a phone's camera
   (a computer pastes the link).
7. **Firewalls:** macOS asks by itself the first time the hub listens,
   when its firewall is on. **Windows: the app adds the rules** when it
   becomes the hub (two inbound rules for this program, TCP 8443 and UDP
   8555, private networks; the app runs its own copy as an administrator
   with `--add-firewall-rules`, which adds them through the Firewall API,
   so the one UAC prompt names Camstead (2026-12-05; it was an elevated
   `cmd.exe /c netsh`, which named "Windows Command Processor"); a refusal shows "Firewall: Not allowed" in
   Settings → Hub, tap to ask again). A per-user installer (phase 5) can't
   add them without elevation either. Linux: the docs give
   `sudo ufw allow 8443/tcp` and `sudo ufw allow 8555/udp`.
8. **Not on computers yet:** a new camera's Wi-Fi setup (the QR and
   Bluetooth paths stay phone only); with Use as hub off, some lines still
   say "this phone" (Phone only's copy variants).

## Packaging and updates (phase 5, 2026-10-27)

The desktop app is a direct download from mycamstead.com's `/download` page.
`app/release/desktop.sh` builds the three downloads beside the hub's
(`hub/release/`), from `git archive HEAD`, each with the hub library of the
same commit, and writes `SHA256SUMS` and `release.json`. Signing, notarizing
and uploading are done by hand at a release. Details: `app/release/README.md`.

1. **macOS: one universal DMG** (`camstead-<v>-macos-universal.dmg`,
   macOS 12 or newer): one download for every Mac, no "which chip?" on
   the page; Flutter builds both architectures anyway. Built on a Mac in a folder of its own. With the Developer ID certificate
   (`SIGN_IDENTITY`), every framework (`camstead_embed.framework`
   included), then the app, then the DMG are signed with the hardened
   runtime, a secure timestamp and the entitlements of decision 1 (camera,
   microphone, no App Sandbox); with `NOTARY_PROFILE` the app and then the
   DMG are notarized and stapled. Without them it builds ad hoc **and
   without the hardened runtime**: under it, library validation refuses
   ad hoc frameworks ("different Team IDs") and the app wouldn't start.
   Gatekeeper rejects an ad hoc download, so only the signed and notarized
   DMG is published. Sign in with Apple needs no profile: it goes through
   the browser (ADR 0111).
2. **Windows: an Inno Setup installer, per user** (`…-windows-x86_64-setup.exe`,
   Windows 10 or 11, x64; Inno Setup 7.1.0, kept in a folder of its own on
   the PC). No administrator: `%LOCALAPPDATA%\Programs\Camstead`, a Start
   menu shortcut with the app id `LightningStudio.Camstead` and the toast
   activator the notifications plugin uses (and its COM server, so a click
   on an alert opens the app), `camstead://` in `HKCU`. The runner takes
   the same app id for its process, so the taskbar groups the window with
   the shortcut. The Run key stays the app's (decision 4 of "The desktop
   hub"). The uninstaller removes everything it wrote, the app's Run and
   Startup apps entries, the plugin's notification keys, and this copy's
   two "Camstead hub" firewall rules: deleting them needs an
   administrator, so it runs `camstead.exe --remove-firewall-rules`
   (2026-12-05; it was an elevated `netsh`): Windows asks once (UAC),
   naming Camstead, or not at all when already elevated. It keeps the user's data. Unsigned until there's a code-signing certificate (`SIGN_THUMBPRINT` then signs the exe, the
   DLLs, the installer and the uninstaller); until then SmartScreen warns. (Signed since
   2026-12-24, with Microsoft's Artifact Signing: `hub/release/README.md` "Signing for Windows".)
3. **Linux: an AppImage first** (`…-linux-x86_64.AppImage`; Flatpak
   later), built in an **Ubuntu 22.04** container, not the hub's Debian
   bookworm: what the AppImage carries must run on glibc 2.35, and
   bookworm's libraries need 2.36. It runs on Ubuntu 22.04, Debian 12 and
   newer. No arm64 (Flutter's arm64 Linux build needs an arm64 machine or
   a cross sysroot, and nothing here could run it).
   - **libmpv is built from source** (0.41.0, FFmpeg 8.1.3, libplacebo
     7.387.0; LGPL-2.1+ throughout, decoders only: H.264, H.265, MJPEG,
     AAC, Opus, MP3, G.711, in software). The distributions' are too old:
     with Ubuntu 22.04's mpv 0.34 or Debian 12's 0.35, media_kit's software
     video output (X11 sessions) stays on a clip's first frame; 0.40 plays.
     Theirs also bring FFmpeg's GPL encoders and about 140 libraries (a
     124 MB AppImage, against 51 MB now).
   - **Carried:** libsecret (the plugin links it, so a system without a
     keyring still starts and says "Keyring needed"),
     libayatana-appindicator3 with its libraries (the tray, loaded at run
     time; LGPL, each a separate `.so`: desktops with a tray don't all
     have it), and what those link beyond GTK's own core.
   - **From the system:** GTK 3 and its core (a bundled GLib would load
     the system's GIO and GTK modules), the graphics drivers (GL, EGL, GL
     ES), libpulse and ALSA, udev, glibc and libstdc++.
   - **First run** writes a launcher (`com.mycamstead.app.desktop`, the
     AppImage's path, `x-scheme-handler/camstead`) and its icon into the
     user's applications, so the app is in the list and `camstead://`
     links open it; again only when the AppImage moved;
     `--remove-desktop-file` removes it. Clips play through the bundled
     libmpv (`LIBMPV_LIBRARY_PATH`), never a system one.
4. **Updates, v1: a notice.** On a computer the app reads
   `https://mycamstead.com/downloads/app/latest/release.json` at most once
   a day (`AppUpdates`; `UPDATE_URL`, empty turns it off) and Settings
   shows **Update available** with the version when it names a newer one
   with a download for this OS; the row opens `/download`. It reads
   nothing else and sends nothing but the request; a failed read is
   silent and waits a day (root rule 1). No installer runs. The format:
   `contracts/updates.md`.
5. **The site:** `/download` (no script) lists the three downloads, each
   "not up yet" with its link commented in until it's uploaded,
   the phone stores (coming soon), the computer as the hub, and `/hub` for
   a hub without a screen. Files go under `downloads/app/<version>/`.

## Not done here

- Sparkle and WinSparkle (an update that installs itself), a Flatpak, an
  arm64 AppImage, a signed `.pkg`.
- Sleep on a laptop's lid closing (Keep awake holds idle sleep only).
- A Flatpak's tray and autostart (portals).

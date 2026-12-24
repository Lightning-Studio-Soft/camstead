# The desktop app's downloads

`desktop.sh` builds the downloads the website's `/download` page will link to,
for the app's version at `HEAD` (`app/pubspec.yaml`, `0.1.0+23` → version
`0.1.0`, build `23`). Each one carries the hub library (ADR 0109, the desktop
hub), built from the same commit. Nothing here uploads or publishes: a
maintainer does that. The hub's own downloads are `hub/release/`; this folder
follows it.

```sh
app/release/desktop.sh linux     # the AppImage, x86_64 (in containers)
app/release/desktop.sh macos     # the DMG, universal, on a Mac
app/release/desktop.sh windows   # the installer, x64, on a Windows PC
app/release/desktop.sh sums      # SHA256SUMS and release.json
app/release/desktop.sh all       # linux, macos, windows, sums
```

Several steps in one call run in order (`desktop.sh linux macos sums`). Run it
from any folder, in or outside `nix develop`; it needs `git`, `docker`
(podman's works too), `ssh`/`scp` for the Mac and the Windows PC, and GNU
coreutils. To build without your registry logins, use an empty registry config
(`hub/release/README.md` → "Docker"): `A=$(mktemp -d); echo '{}' >
$A/config.json; echo '{}' > $A/auth.json; DOCKER_CONFIG=$A
REGISTRY_AUTH_FILE=$A/auth.json app/release/desktop.sh linux`.

| Option (environment) | Step | What it does |
|---|---|---|
| `RELEASE_REF=<commit>` | all | builds that commit's sources (`git archive`) with the scripts of this checkout, instead of `HEAD`'s; `release.json` names it. Give every step the same one: `sums` refuses when the last build was another commit |
| `ENV_FILE=<file>` | all | the build's dart-defines; default `app/env/prod.example.json` at that commit (the store builds' prod cloud, no dev menu). Copied in as `app/env/release.json` |
| `SIGN_IDENTITY="Developer ID Application: … (TEAM)"` | macos | signs every framework, then the app (hardened runtime, timestamp, `macos/Runner/Release.entitlements`), then the DMG. The publisher's identity, in the Mac's login keychain |
| `NOTARY_PROFILE=<notarytool profile>` | macos | with `SIGN_IDENTITY`: notarizes and staples the app, then the DMG |
| `SIGN_KEYCHAIN=<path>`, `NOTARY_KEYCHAIN=<path>` | macos | the one keychain codesign (notarytool) uses; both default to the Mac's login keychain |
| `MAC_SESSION=gui` | macos | builds over SSH, then signs, notarizes and makes the DMG in a signed-in session, where the login keychain is unlocked (a Terminal window there; `hub/release/README.md` → "Signing on a Mac"); default `ssh` |
| `SIGN_METADATA=<file>` | windows | signs every exe and DLL of the app, the installer and its uninstaller as Lightning Studio LLC with Microsoft's Artifact Signing (`hub/release/README.md` → "Signing for Windows") |
| `PACK_ONLY=1` | windows | builds nothing: signs and packs what the PC built from that commit already |
| `SIGN_THUMBPRINT=<sha1>` | windows | signs `camstead.exe` and every unsigned DLL beside it, the installer and its uninstaller (signtool, SHA-256, RFC 3161 timestamp). Needs the publisher's certificate |
| `INSTALL_INNO=1` | windows | lets `windows.ps1` install Inno Setup 7.1.0 into `PC_DIR\innosetup` (once) |
| `MAC`, `MAC_DIR` | macos | `<user>@<mac-host>`, `dev/camstead-desktop-release` (never `~/dev/camstead`) |
| `MAC_DEVELOPER_DIR`, `MAC_HUB_RELEASE_DIR` | macos | the Xcode to build with (default `/Applications/Xcode.app/Contents/Developer`; another one while an Xcode update waits for its first launch) and the folder whose `rustup/` and `cargo/` build the hub library (default `~/dev/camstead-hub-release`) |
| `PC`, `PC_DIR`, `HUB_RELEASE_PC_DIR` | windows | `<user>@<windows-host>`, `C:/Users/<user>/camstead-app-release`, `C:/Users/<user>/camstead-hub-release` (its Rust) |
| `RELEASE_OUT`, `RELEASE_WORK` | all | `app/release/out`, `app/release/work` |

## What comes out

`app/release/out/<version>/` (gitignored):

| File | Built | Holds |
|---|---|---|
| `camstead-<v>-macos-universal.dmg` | a Mac (`mac_build.sh`) | `Camstead.app` (arm64 and x86_64, macOS 12 or newer) and an `Applications` link |
| `camstead-<v>-windows-x86_64-setup.exe` | a Windows PC (`windows.ps1`, `camstead.iss`) | the per-user installer: Windows 10 or 11, x64 |
| `camstead-<v>-linux-x86_64.AppImage` | containers (`linux_build.sh`) | the app and the libraries it needs; glibc 2.35 or newer |
| `SHA256SUMS`, `release.json` | `sums.sh` | sha256 of each file; version, build, commit, dates, sizes ([contracts/updates.md](../../contracts/updates.md)) |

- **Sources:** `git archive HEAD` (or `RELEASE_REF`) of `app`, `contracts`,
  `hub`, `LICENSE`, `NOTICE` and `LICENSES` into `app/release/work/src/`.
  Commit first: uncommitted changes are left out (the script says so). `macos`
  and `windows` reuse them when `HEAD` hasn't moved; `linux` takes them again
  and builds in its own copy (`work/linux/src`), so the Mac and the Windows PC
  never get its build output.
- **Universal, one DMG:** one download for every Mac, no "which chip?" on the
  page. Flutter builds both architectures anyway and the hub library is built
  for both; the cost is size (about twice the arm64 alone).
- **Work:** `app/release/work/` (gitignored): the sources, the Linux hub
  library's cargo target and registry, the pub cache, the AppDir. Delete it to
  free the disk (several GB). The Mac keeps its own in
  `~/dev/camstead-desktop-release` (`target/` is the hub library's), the
  Windows PC in `C:\Users\<user>\camstead-app-release\release`
  (`target-embed\`).

## macOS

`desktop.sh macos` copies the sources to `~/dev/camstead-desktop-release/src`,
`mac_build.sh` and `hub/release/mac_signing.sh` beside them, and runs
`mac_build.sh` there in a login shell (Homebrew's CocoaPods): `build` is
steps 1 and 2 (no keychain), `sign` the rest; with `MAC_SESSION=gui` the
`sign` phase runs in a signed-in session. It:

1. builds the hub library for arm64 and x86_64 (macOS 11 minimum, install name
   `@rpath/libcamstead_embed.dylib`) with `~/dev/camstead-hub-release`'s Rust
   (`hub/release/mac_build.sh` installs it; the Mac's own Rust is never used)
   into its own `target/`;
2. `flutter build macos --release` (FVM's 3.47.5), universal, version and
   build from pubspec; Flutter wraps the hub library in
   `Contents/Frameworks/camstead_embed.framework`;
3. signs a copy inside out: code nested in frameworks, each framework, then
   the app with `macos/Runner/Release.entitlements` (camera and microphone; no
   App Sandbox, ADR 0109);
4. with `NOTARY_PROFILE`, notarizes the app (`notarytool --wait`; it stops
   unless Apple says `Accepted`) and staples it;
5. makes the DMG with `hdiutil` (UDZO, volume "Camstead", the app and an
   `Applications` link), signs it, notarizes and staples it;
6. prints the signature, entitlements, architectures, minimum macOS, `hdiutil
   verify` and Gatekeeper's verdict.

**Without `SIGN_IDENTITY`** everything is signed ad hoc and without the
hardened runtime: under the runtime, library validation refuses ad hoc
frameworks ("different Team IDs") and the app stops at launch. Gatekeeper
rejects an ad hoc app downloaded in a browser ("rejected"); it opens only
with right-click → Open or after `xattr -dr com.apple.quarantine`. The
release needs the publisher's signature and notarization:

```sh
KC=/Users/<user>/dev/camstead/private/apple/distribution/camstead.keychain-db
SIGN_IDENTITY="Developer ID Application: Lightning Studio LLC (365XF65394)" \
  NOTARY_PROFILE=camstead-notary SIGN_KEYCHAIN=$KC NOTARY_KEYCHAIN=$KC \
  SIGN_KEYCHAIN_PASSWORD_FILE=$(dirname $KC)/keychain-password \
  app/release/desktop.sh macos sums
```

all over SSH: the identity and the `camstead-notary` profile are in Camstead's
signing keychain (`app/tool/mac_signing_keychain.sh`), which the signing step
unlocks with its password file. Without `SIGN_KEYCHAIN` codesign uses the
login keychain (it searches no other). With `MAC_SESSION=gui` the signing
phase runs in a Terminal window of a signed-in session, where the login
keychain is unlocked. Over SSH (`MAC_SESSION=ssh`) the keychain is locked
until `security unlock-keychain ~/Library/Keychains/login.keychain-db` (the
Mac account's password) in that session. Both, and their traps:
`hub/release/README.md` → "Signing on a Mac". Sign in with Apple needs no
entitlement or profile: computers sign in to Apple and Google in the browser
(ADR 0111).

Check a DMG as a user gets it (quarantined copy: `spctl` on the DMG and
the app, the staples, the signatures of the app and every framework, a
launch with a home of its own): `docs/qa/2026-10-27-mac-signing/check.sh`
(the ad hoc build's: `docs/qa/2026-10-27-desktop-release/mac/check.sh`).

## Windows

`desktop.sh windows` copies the sources to
`C:\Users\<user>\camstead-app-release\release\src` and runs `windows.ps1`
(PowerShell 5.1, sent as a file: Windows' SSH shell is cmd.exe). It:

1. installs Inno Setup 7.1.0 into `…\camstead-app-release\innosetup` the
   first time, with `INSTALL_INNO=1`: jrsoftware's own installer, checked
   by sha256, run with `/PORTABLE=1 /CURRENTUSER` (no uninstaller, no
   Start menu, no registry; its log says "Administrative install mode:
   No"). Without it and without the flag, the script stops and says how;
2. builds the hub library (`camstead_embed.dll`, the MSVC runtime linked
   statically) with `C:\Users\<user>\camstead-hub-release`'s Rust;
3. `flutter build windows --release` with the desktop clients' Flutter,
   pub cache and NASM in `…\camstead-app-release` (`setup.ps1`);
4. with `SIGN_METADATA`, copies the app to `release\out-stage` and signs every
   program in it (with `SIGN_THUMBPRINT`, the exe and the unsigned DLLs in
   place);
5. compiles `camstead.iss` with ISCC into
   `release\out\camstead-<v>-windows-x86_64-setup.exe` (signed, with its
   uninstaller, when step 4 signed). Steps 4 and 5 are `windows_pack.ps1`, which
   the release workflow runs too.

**The installer** (`camstead.iss`), per user, no administrator
(`PrivilegesRequired=lowest`, manifest `asInvoker`):

- the app in `%LOCALAPPDATA%\Programs\Camstead`, `LICENSE.txt` and
  `NOTICE.txt` beside it;
- a Start menu shortcut with the app id `LightningStudio.Camstead` and the
  toast activator `{d9f30b07-…}`, the same as `DesktopAlertSink` and the
  runner's process (`windows/runner/main.cpp`), so alerts are Camstead's
  and the taskbar groups the window with the shortcut;
- `camstead://` links (`HKCU\Software\Classes\camstead`, the keys the app
  also writes at each launch) and the toast activator's COM server;
- not the Run key: the app sets it when it becomes the hub and removes it
  when it stops being one (ADR 0109);
- the uninstaller removes all of the above, the app's Run and Startup
  apps entries, the notification plugin's keys, and the two "Camstead
  hub" firewall rules for this copy of the app. Deleting firewall rules
  needs an administrator, so when they exist it runs the installed
  `camstead.exe --remove-firewall-rules` (the Firewall API, no netsh):
  Windows asks once (UAC) and names Camstead, or doesn't ask when the
  uninstaller is already elevated; declined, it says where to delete them.
  It keeps the user's data.

Signed since 2026-12-24 (1.0.7's installer was signed and replaced that day,
the same build). An unsigned build gets SmartScreen's "Windows protected your
PC" (More info → Run anyway); a signed one may too, until the signature has
built reputation.
Check an installer from the command line (install, files, shortcut and
its app id, registry, uninstall, clean): `docs/qa/2026-10-27-desktop-release/windows/install_check.ps1`.

## Linux

`desktop.sh linux`:

1. builds the hub library (x86_64) in the hub's own builder
   (`hub/release/linux.Containerfile`, Debian bookworm: glibc 2.34 at most,
   `GLIBCXX_3.4`), caches in `work/hub-target`;
2. builds `camstead-app-release-builder:3.47.5` (`linux.Containerfile`:
   Ubuntu 22.04, Flutter 3.47.5, libmpv built from source, appimagetool)
   and runs `linux_build.sh` in it: `flutter build linux --release`, the
   AppDir, the AppImage.

**What the AppImage carries, and what it takes from the system:**

| Library | Where from | Why |
|---|---|---|
| the app, Flutter's engine, the plugins, libwebrtc, the hub library | the build | |
| libmpv 0.41 with FFmpeg 8.1 and libplacebo 7.387 | built in the builder, LGPL-2.1+ | clips (media_kit). The distributions' are too old: with Ubuntu 22.04's mpv 0.34 or Debian 12's 0.35, media_kit's software video output (X11 sessions) stays on a clip's first frame; 0.40 plays. They also carry FFmpeg's GPL encoders and about 140 libraries. This one decodes H.264, H.265, MJPEG, AAC, Opus, MP3 and G.711 in software |
| libsecret | Ubuntu 22.04 | the plugin links it: without it the app wouldn't start at all; with it, a system with no keyring gets "Keyring needed" |
| libayatana-appindicator3 (and libdbusmenu, libayatana-indicator, libayatana-ido) | Ubuntu 22.04, LGPL, each its own `.so` | the tray, loaded at run time (`desktop_hub.cc`): KDE, Xfce and others have a tray but not always the library. Without a tray (GNOME without the AppIndicator extension) the app says so |
| libepoxy, libpng, zstd, libjpeg… | Ubuntu 22.04 | what the bundled libraries link that isn't GTK's own core, or is named differently elsewhere (Debian's gdk-pixbuf has libjpeg.so.62, Ubuntu's libjpeg.so.8) |
| GTK 3 and its core (GLib, Pango, Cairo, ATK, HarfBuzz, fontconfig, X11, Wayland…) | the system | every desktop has them; a bundled GLib would load the system's GIO and GTK modules |
| GL, EGL, GL ES (`libgles2`), GBM, DRM | the system | the graphics driver's; Flutter's engine needs GL ES |
| libpulse, ALSA, udev, glibc, libstdc++ | the system | the sound server's and the system's own |

`linux_build.sh` copies what the app links (`DT_NEEDED`, followed through
each copied library, never into a system one) into `usr/lib/camstead/lib`,
gives each library that needs one of them `RUNPATH=$ORIGIN` (no
`LD_LIBRARY_PATH`, which would reach the browser the app opens), writes
`usr/share/doc/camstead/THIRD-PARTY-LIBRARIES.txt` (each library's package
or source and licence), and stops if anything needs glibc newer than 2.35.

**First run:** `AppRun` writes `~/.local/share/applications/com.mycamstead.app.desktop`
(`Exec=` the AppImage's path, `MimeType=x-scheme-handler/camstead;`) and
its icon, then `update-desktop-database` and `xdg-mime default` when they
exist, so Camstead is in the app list and `camstead://` links open it. It
writes again only when the AppImage moved, and leaves a launcher it didn't
write alone. `--remove-desktop-file` removes it; `CAMSTEAD_NO_DESKTOP_FILE=1`
skips it. The desktop hub's autostart file names the AppImage too
(`$APPIMAGE`, `desktop_shell.dart`).

**Runs on** Ubuntu 22.04, Debian 12 and newer (glibc 2.35), x86_64, with
GTK 3, GL ES, FUSE 3 (`fusermount3`: the type2 runtime needs no libfuse2)
and `xdg-user-dirs` (path_provider finds the app's folders through it).
No arm64 AppImage: Flutter's Linux build for arm64 needs an arm64 machine
or a cross sysroot with every plugin's libraries, and it would be untested.

Check an AppImage: `docs/qa/2026-10-27-desktop-release/linux/containers.sh`
(Debian 12 and Ubuntu 22.04, no display: every library and symbol resolves,
the launcher), `container_demo.sh` (Debian 12 with Xvfb: Try demo, History, a
clip) and `xvfb_session.sh` (on NixOS, through its appimage-run).

## Updates

The app reads `https://mycamstead.com/downloads/app/latest/release.json` at
most once a day on a computer and shows "Update available" in Settings when it
names a newer version with a download for that OS
([contracts/updates.md](../../contracts/updates.md)). A maintainer copies a
version's `release.json` to `downloads/app/latest/` when it goes up. No
installer runs: the row opens `/download`.

## Hosting

The site's bucket, under `downloads/app/<version>/`, served at
`https://mycamstead.com/downloads/app/<version>/<file>`, and
`downloads/app/latest/release.json`. `site/scripts/deploy.sh` keeps
`downloads/`, and the CloudFront function passes it through
(`cloud/infra/site/redirects.test.mjs`). Uploading is a maintainer's.

## Traps

- **`flutter analyze` in `app/` reads everything under it**, this folder's
  `work/` too (the archived app and the pub cache: 120,084 "issues" once).
  `app/analysis_options.yaml` excludes `release/work/**` and `release/out/**`.
- **An AppImage on NixOS (or any host with an AppImage binfmt handler) runs
  through that handler, even inside a container**, where it isn't:
  "./x.AppImage: not found". Unpack AppImages with `unsquashfs -o <offset>`
  (the end of the ELF part: `readelf -h`) instead of running them
  (`linux.Containerfile`, `containers.sh`). On NixOS, running one on the host
  goes through `appimage-run`, which unpacks it into `~/.cache/appimage-run`.
- **mksquashfs refuses `-mkfs-time` when `SOURCE_DATE_EPOCH` is set** ("can't
  be used at the same time"): it reads the variable itself.
- **The Mac's login keychain is locked over SSH**, and another locked keychain
  in the search list makes codesign prompt (sign from `SIGN_KEYCHAIN`, the
  login keychain): `hub/release/README.md` → "Traps".
- **A pipe into `head` under `set -o pipefail`** can end the script with 141
  (SIGPIPE) when the writer has more to write (`ldconfig -p | awk … exit`,
  `flutter --version | head -1`): read from a file, or `sed -n 1p`.
- **The GTK closure isn't the same everywhere**: excluding "whatever GTK links
  on this system" left out libjpeg.so.8 (Ubuntu's gdk-pixbuf), which Debian
  names libjpeg.so.62. The system list in `linux_build.sh` is by name.
- **NixOS's appimage-run has no libepoxy, libpng or zstd** in its FHS root:
  the AppImage bundles them when its own libraries need them.
- **Flutter's engine needs `libGLESv2.so.2`**: a container with only `libgl1`
  and `libegl1` aborts at start ("Couldn't open libGLESv2.so.2"); install
  `libgles2`. Desktops have it.
- **Without `xdg-user-dirs` the app shows no window**:
  `MissingPlatformDirectoryException(Unable to get application documents
  directory)`, from the database (drift_flutter keeps it in the user's
  Documents folder on every computer).
- **A Unix socket path over 108 bytes fails with "Address already in use"**: a
  QA run's `XDG_RUNTIME_DIR` deep in the worktree stopped GNOME Keyring that
  way. Use `mktemp -d`.
- **On a Windows PC, `Get-NetFirewallApplicationFilter -Program` missed a
  rule** that `netsh advfirewall firewall show rule … verbose` lists; count
  rules by name (`Get-NetFirewallRule -DisplayName "Camstead hub"`) or with
  netsh.
- **An administrator's SSH session on Windows is elevated** (High Mandatory
  Level), so a UAC prompt (the uninstaller's firewall step) passes there
  without a window; a user's session shows it.
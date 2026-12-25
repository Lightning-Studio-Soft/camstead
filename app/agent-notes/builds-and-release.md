# Builds, the hub library and store releases
Read before building for a phone or a computer (macOS, Windows, Linux), changing Gradle, Xcode or a pinned package, building the hub library, regenerating the app icon, or making a store build. Uploads and the stores' plans: root `agent-notes/cloud-and-release.md` (uploading is a maintainer's, rule 9).

## Always the FVM Flutter

Run everything inside `nix develop` (root `flake.nix`): it provides `fvm`,
JDK 21 and the Android SDK, and puts FVM's Flutter first on PATH. Use the
`make` targets or `fvm flutter …`. Flutter 3.47.5 (`.fvmrc`; install it
once with `fvm install 3.47.5`). Outside the shell the Makefile falls back
to `~/fvm`, `~/Android/Sdk` and `~/.local/share/jdk-21`.

## The hub library

The hub built into the app: `packages/camstead_hub_native` bundles
`camstead-embed` (build hook) and binds it (dart:ffi). Build it with
`make native` (Android) or `tool/build_native.sh ios` on a Mac, before
phone builds and after any change in `hub/`.

Computers (ADR 0109, the desktop hub), into `native/<os>-<arch>/`:

| Goal | Command |
|---|---|
| Linux x86_64 (`libcamstead_embed.so`; the hub's Debian bookworm builder, caches in `hub/release/work/embed-linux`) | `tool/build_native.sh linux` (Docker, or podman's `docker`) |
| Windows x64 (`camstead_embed.dll`; on a Windows PC with `C:\Users\<user>\camstead-hub-release`'s Rust, then copied back and into `PC_APP`, by default `…\camstead-app-release\src-hub\app`) | `tool/build_native.sh windows` (from a Linux machine) |
| macOS arm64 and x86_64 (`libcamstead_embed.dylib`; `~/dev/camstead-hub-release`'s Rust) | on a Mac in a copy folder: `docs/qa/2026-10-26-desktop-hub/mac/ship.sh`, then `ssh <user>@<mac-host> "zsh -lc 'cd ~/dev/camstead-desktop-hub/app && tool/build_native.sh macos'"` |

A computer build without its library builds and runs: the app says "This
computer can't run the hub". A phone build without its library stops.

## Traps: the hub library

- **Rebuild the hub library after any change in hub/**
  (`tool/build_native.sh android` or `ios`). The build hook only bundles
  the prebuilt file and can't see Rust changes. A stale library fails at
  run time with "Couldn't resolve native function 'camstead_hub_…'".
- **Phone builds need the hub library first** (`make native`, or
  `tool/build_native.sh ios` on a Mac). Without it,
  `camstead_hub_native`'s build hook stops the build and names the script.
  Desktop tests don't need it (`UnavailablePhoneHub`, and Welcome hides
  "Phone only").
- **A bundle can carry Flutter for an ABI with no hub library** (Android
  0.1.0 (12): Flutter for `armeabi-v7a`, the hub only for arm64 and
  x86_64). The build hook skipped ABIs it didn't map, silently. It maps
  arm64, arm and x86_64 now (a missing file stops the build), and
  `build_native.sh android` builds all three. An ABI it doesn't map (32-bit
  x86) still gets none, and the app says the phone can't run the hub. After
  a store build, check that every `base/lib/<abi>/` has
  `libcamstead_embed.so` (`unzip -l <aab> | grep 'base/lib/'`).
- **On a 32-bit phone, test with an API 30 x86_64 emulator image**: its ARM
  translation runs armeabi-v7a apps (API 34–36 images have no 32-bit ABIs).
  Install with `adb install --abi armeabi-v7a`: plugins ship x86_64
  libraries too, and without `--abi` the emulator picks x86_64, where an
  `android-arm` APK has no Flutter. `tester.enterText` types nothing in a
  profile build started outside `flutter test`, so
  `docs/qa/2026-10-18-armv7/armv7_qa.sh` drives the real app through
  uiautomator.
- **After an Xcode update, rebuild the hub library for iOS**: "Traps: the
  Mac and Xcode".
- **The iOS hub library has no Matter** (since 2026-10-25, ADR 0102,
  until it's CSA-certified). Its 13 `camstead_*` functions are the same,
  and Android's three libraries keep Matter. How to check a build:
  `hub/agent-notes/platforms.md` "Traps: the hub inside the app and iOS".

## Traps: Android builds

- **AGP 9.4.1 / Gradle 9.7.1 / compileSdk 37.** flutter_webrtc still applies the Kotlin Gradle plugin: a build warning,
  not an error.
- **The flake's Android SDK is read-only.** A Gradle error "Failed to
  install the following SDK components … not writable" means a plugin
  needs another platform or build-tools version: add it to `flake.nix`, not
  by hand.
- **Gradle's `java` extension shadows the package name in script bodies.**
  Import `java.util.Base64`, then call `Base64.getDecoder()` for
  dart-defines.
- **UnifiedPush's Tink** clashes with flutter_secure_storage's:
  `app/agent-notes/connection-and-push.md` "Traps: push and notifications".

## Packages held back or replaced

- **phosphor_flutter doesn't compile on Flutter 3.47** (IconData is final):
  icons are vendored in `lib/core/design/cs_icons.dart`
  (`tool/gen_icons.dart`).
- **alchemist 0.14 needs equatable 2.x**; `AlchemistConfig` can't be
  `const` (compile error even though the lint suggests it).
- **build_runner 2.16 has no `--delete-conflicting-outputs`.**
- **connectivity_plus is held at 7.3.1 and network_info_plus at 8.2.1**
  (`dbus` 0.8 through `nm`, which geolocator can't share):
  `app/agent-notes/phone-hub.md` "Traps: the phone's network".

## Store builds

Uploading is a maintainer's (root rule 9): only with their OK.

| Goal | Command |
|---|---|
| Signed release bundle (upload key) | `tool/lock.sh gradle fvm flutter build appbundle --release --dart-define-from-file=env/prod.json` |
| App Store `.ipa` (on a Mac; `DESTINATION=upload` only with a maintainer's OK) | `tool/ios_release.sh prod <build number>` (once: `tool/mac_signing_keychain.sh`) |

The App Store privacy manifest is `ios/Runner/PrivacyInfo.xcprivacy`: what
the cloud keeps (same list as the store's privacy label and
`site/privacy.html`) and the required-reason APIs of our own code and
`libcamstead_embed.dylib`. Plugins and the Flutter engine bring their own.
On a Mac, after a build: `plutil -lint build/ios/iphoneos/Runner.app/PrivacyInfo.xcprivacy`,
and `nm -u …/libcamstead_embed.dylib | grep -E 'mach_absolute_time|stat'`
for what the library calls. Xcode's Organizer → Generate Privacy Report
joins them all.

`env/prod.example.json` is the store build's env: the prod cloud for
remote access, push and the account (`CLOUD_URL`), with the dev menu off.

## App icon and signing

- **Icon sources** are in `assets/icon/`:
  - `glyph.png` is the white mark on transparent, drawn with OpenAI's image
    API (`gpt-image-2.5`).
  - `glyph.svg` is its potrace trace (`currentColor`). The website's
    favicon and logo come from it.
  - `background.png` is the Lagoon gradient (`#169E92` to `#0A6A63`).
  - `icon.png` is the glyph at 660 px on that gradient, without alpha (iOS
    and legacy Android).
  - `foreground.png` and `monochrome.png` are the glyph at 640 px on a
    transparent 1024 canvas (adaptive and themed Android icons).
- **Regenerate** with `fvm dart run flutter_launcher_icons`
  (`flutter_launcher_icons.yaml`), then commit the generated iOS AppIcon
  set and the Android `mipmap-*`, `drawable-*dpi` and `mipmap-anydpi-v26`
  files ("Traps: icons").
- **Release signing:** `android/key.properties` (gitignored) points at the
  upload key in `../private/android/upload/` (`docs/SECRETS.md`). Without
  it, release builds use the debug key.
- **iOS signing:**
  - `ios/Runner/Runner.entitlements` has push (`aps-environment`), Sign in
    with Apple and two keychain groups: the app's own first (where its
    items always were), then `com.mycamstead.app.push`, shared with the
    notification extension. The project names team `365XF65394`.
  - The **NotificationService** extension (`ios/NotificationService`,
    bundle id `com.mycamstead.app.NotificationService`) writes iOS alerts
    (contracts/push.md → iOS). `tool/add_notification_service.rb` added it
    to the project; its decryption is tested on a Mac with
    `tool/test_push_extension.sh` against `contracts/fixtures/push/`. It
    also fetches alert pictures (ADR 0019): `PushPicture` lives in
    `PushAlert.swift`, a file already in the target, so the project file
    didn't change. New Swift files would need adding to the target (the
    project file on a Mac carries CocoaPods' changes; edit it there with
    `xcodeproj`).
  - The **Matter extension** (`ios/Matter`, target and module
    `CamsteadMatter`, bundle id `com.mycamstead.app.Matter`, iOS 16.1;
    ADR 0102) hands Apple's MatterSupport onboarding payload to the hub.
    - `tool/add_matter_extension.rb` added it, with Runner's
      `MatterPairing.swift` (the `camstead/matter` channel) and the two
      files both targets build (`MatterHandoff.swift`,
      `MatterPayload.swift`).
    - It also weak-links MatterSupport in Runner (`-weak_framework
      MatterSupport`, since Runner is iOS 15).
    - Runner and the extension share the keychain group
      `$(AppIdentifierPrefix)com.mycamstead.shared`, named in each
      Info.plist as `CamsteadMatterGroup`. The extension has no other
      entitlement and no App Group. The extension's
      `NSAllowsLocalNetworking` lets URLSession reach the hub's IP
      addresses (iOS 17 ATS).
    - Runner's Info.plist lists Matter's `NSBonjourServices`, since an
      extension uses its app's.
    - Its hand-off is tested on a Mac with
      `tool/test_matter_extension.sh`, against
      `contracts/fixtures/matter/` and the hub's Matter add request.
  - Archives use automatic development signing through the App Store
    Connect API key.
  - App Store exports use our Apple Distribution certificate and three
    profiles (`docs/SECRETS.md`), through
    `tool/ios_release.sh` on a Mac:
    - "Camstead App Store" (carries Time Sensitive Notifications since
      2026-12-17: an export with an older copy fails on that entitlement).
      GitHub has its own copy of the three: after making one again, store
      `IOS_PROFILES_TGZ` again (`tools/setup_github_repo.sh`), or the
      release's iOS job fails the same way (2026-12-25);
    - "Camstead Notification Service App Store";
    - "Camstead Matter App Store" (`camstead-matter-app-store.mobileprovision`,
      installed by `tool/mac_signing_keychain.sh`).

    After an export the script checks that the ipa holds those three
    bundles (Runner, NotificationService, CamsteadMatter), each with its
    profile, and fails otherwise.
  - **iOS push** needs `ENABLE_PUSH` and the four `FIREBASE_*` ids in the
    env file (`env/prod.example.json`): Firebase starts from them, as the
    bundle has no `GoogleService-Info.plist`.
  - The Mac's tree is synced with `rsync --files-from` (tracked and new
    files under `app/` and `contracts/`, `app/env/*.json`,
    `GoogleService-Info.plist`); it isn't a git checkout. Leave out what
    CocoaPods edits there ("Traps: the Mac and Xcode").

## Traps: icons

- **flutter_launcher_icons also edits `project.pbxproj`**: it set
  `ASSETCATALOG_COMPILER_GENERATE_SWIFT_ASSET_SYMBOL_EXTENSIONS` to
  `AppIcon` (it should stay `YES`). Check the diff after regenerating.
- **flutter_launcher_icons insets the adaptive foreground by 16%**, so a
  glyph sized for the 66% safe zone ends up small on Android. Draw the
  foreground glyph at about 63% of the canvas (640 of 1024) and check it
  under circle and squircle masks.

## Traps: the Mac and Xcode

- **The Mac's iOS builds add CocoaPods** (`webcrypto` has no Swift
  package): Flutter writes `ios/Podfile` and `pod install` adds Pods to the
  Mac's copy of `project.pbxproj` and the workspace. Those changes stay on
  a Mac; never copy them back. Edit the project in the checkout, or on the Mac with `xcodeproj` (CocoaPods' Ruby:
  `GEM_HOME=/opt/homebrew/Cellar/cocoapods/<v>/libexec /opt/homebrew/opt/ruby/bin/ruby`)
  starting from this tree's file. Over SSH, run `flutter` in a login shell
  (`zsh -lc`), or it doesn't find `pod`.
  - When syncing to the Mac, leave out every file CocoaPods edits there:
    `ios/Podfile*`, `ios/Runner.xcodeproj/project.pbxproj`,
    `ios/Runner.xcworkspace/` and `ios/Flutter/*.xcconfig`. Overwriting
    the workspace and the xcconfigs (2026-10-12) made the archive fail on
    "framework 'webcrypto' not found" while Simulator test runs still
    worked. `pod install` in `ios/` on a Mac puts them back.
- **`ios_release.sh` by hand** builds in `ROOT`,
  `~/dev/camstead` by default: for a release, ship the tree to
  a fresh folder (`docs/qa/2026-10-26-desktop-hub/mac/ship.sh` with
  `DEST=…`; it then has no Pods to clash with), link `private` and
  `hub/target` to the main copy's, copy `app/env/prod.json` and
  `GoogleService-Info.plist`, and pass `ROOT=`. Over SSH the archive's
  development identity is locked in the login keychain
  (`errSecInternalComponent`): pass `DEV_KC` (a folder holding a keychain
  with the development identity, and its `keychain-password`). The export
  needs `camstead.keychain-db` in the search list and the three App Store
  profiles: `tool/mac_signing_keychain.sh` restores both. Pass
  `DEVELOPER_DIR` while `Xcode.app`
  waits for its first launch.
- **Xcode's cloud signing refuses our API key** ("Cloud signing permission
  error" on export, with `-allowProvisioningUpdates`). So App Store exports
  sign manually with our own distribution certificate (`ios_release.sh`).
- **iOS builds need `xcode-select` pointing at Xcode.app**, not the Command
  Line Tools: Dart build hooks drop `DEVELOPER_DIR`, and `objective_c`'s
  hook then gets no iOS SDK path ("Bad state: No element"). Flutter reports
  any failed device build as "requires a selected Development Team"; read
  the `xcodebuild` log. Over SSH the signing keychain is locked
  (`CodeSign failed`): unlock it in that session or build in the desktop
  session.
- **iPhone builds need Xcode 27.1 or newer** (2026-12-13): `SideStrip.swift`
  (the iPhone Duo, ADR 0122) uses `verticalBarEdge` and `UIHingeInteraction`
  from the iOS 27.1 SDK. `build.yml`'s iOS job takes GitHub's `xcode-27`
  Mac (macOS 27, Xcode 27.1 by default) for it: `macos-latest` still has
  Xcode 26 (2026-12-25).
- **The Mac App Store updates Xcode by itself** (2026-10-18, 27.0 → 27.1
  mid-build): SDK headers vanish while it installs (`simd/vector_make.h`
  not found), then `CoreSimulator is out of date` until an administrator
  runs `sudo xcodebuild -runFirstLaunch`. Check `xcodebuild
  -checkFirstLaunchStatus` (exit 0) before a release, and rebuild the hub
  library after an Xcode update (`cargo clean -p camstead-embed --profile
  embed --target <each iOS target>`: without `--profile embed` it cleans
  the dev profile and removes nothing).
- **Another app's iOS release on the same Mac can break our export**
  (2026-10-14) when its script takes every keychain holding an Apple
  Distribution identity, `camstead.keychain-db` included, out of the user
  search list while it exports. A Camstead export then fails with
  `No signing certificate "iOS Distribution" found`. Wait for that script
  to exit, check `security list-keychains -d user`, then export the same
  archive again with `SKIP_ARCHIVE=1`. If no export is running and ours is
  still missing (2026-12-20: the other script had ended hours before without
  putting it back), add it at the end of the list as
  `tool/mac_signing_keychain.sh` does, leaving the other entries as they are.
- `Camstead.storekit` on a Mac: `app/agent-notes/account-and-cloud.md`
  "Traps: plans and store purchases".
- **An extension's module can't be named `Matter`** (2026-10-25): it
  clashes with Apple's Matter framework, which MatterSupport imports
  ("circular dependency between modules 'Matter' and 'MatterSupport'").
  The target, module and product are `CamsteadMatter`, and its principal
  class is `CamsteadMatter.MatterRequestHandler`. The folder stays
  `ios/Matter`.
- **A build with signing off expands `$(AppIdentifierPrefix)` to
  nothing**: `CamsteadMatterGroup` reads `com.mycamstead.shared` there.
  So the keychain hand-off can only work in a signed build: a Simulator
  build that Xcode signs, or a device build.
- **Extensions link the Pods**: `Flutter/Debug.xcconfig` includes
  `Pods-Runner`'s settings, so NotificationService and CamsteadMatter
  both load `@rpath/webcrypto.framework` from the app's Frameworks.
  Harmless, and it shipped that way.

## Desktop builds

ADR 0109: the app as a client on macOS, Windows and Linux (the runners in
`app/macos`, `app/windows`, `app/linux`; what each OS offers is
`PlatformCaps`, `app/agent-notes/layout.md` "Desktop: platforms and
windows"), and as the hub (the hub library: "The hub library" above;
the tray and login item: `app/agent-notes/phone-hub.md` "The desktop
hub").

| Goal | Command |
|---|---|
| Linux release build | `nix develop ..#desktop -c fvm flutter build linux --release --dart-define-from-file=env/local.json` (from `app/`) |
| Run it on Linux, headless, with screenshots of a journey (demo) | `nix develop ..#desktop -c ../docs/qa/2026-10-26-desktop-clients/linux/shots.sh <out> [integration_test/<x>_test.dart]` |
| The Linux app against a real local hub (a request approved by curl, live view of a test pattern) | `nix develop .#rust -c docs/qa/2026-10-26-desktop-clients/linux/real_hub.sh <out>` (from the root) |
| macOS (on a Mac, in its own `~/dev/camstead-desktop`) | `docs/qa/2026-10-26-desktop-clients/mac/ship.sh`, then `ssh <user>@<mac-host> "zsh -lc 'cd ~/dev/camstead-desktop/app && ~/fvm/versions/3.47.5/bin/flutter build macos --release --dart-define-from-file=env/local.json'"` |
| Windows (on a Windows PC, Flutter in `C:\Users\<user>\camstead-app-release`) | `docs/qa/2026-10-26-desktop-clients/windows/ship.sh`, then `ssh <user>@<windows-host> 'powershell -NoProfile -ExecutionPolicy Bypass -File C:\Users\<user>\camstead-app-release\build.ps1'` (`-Test` for `flutter test`; `setup.ps1` installs Flutter and NASM there once) |
| The desktop hub: Linux, headless (this computer becomes the hub, a second app asks and is let in, watches a test pattern live, the window closes, the tray opens it) | `nix develop .#rust -c docs/qa/2026-10-26-desktop-hub/linux/as_hub.sh <out>` (from the root; README there) |
| The desktop hub on a Mac or a Windows PC (the smoke journey: This computer, a phone played over HTTPS asks and is approved, the window hides and comes back; `CLEAN_UP=true` leaves no login item) | a Mac: `docs/qa/2026-10-26-desktop-hub/mac/ship.sh`, then `flutter test integration_test/desktop_hub_smoke_test.dart -d macos --dart-define-from-file=env/local.json --dart-define=CLEAN_UP=true` in `~/dev/camstead-desktop-hub/app`; a Windows PC: `docs/qa/2026-10-26-desktop-hub/windows/ship.sh`, then `build_hub.ps1` there (`-Test`), the journey in a signed-in session |
| The computers' icon (after changing `assets/icon/icon.png`) | `nix develop ..#site -c tool/desktop_icon.sh`, then `fvm dart run flutter_launcher_icons` |
| The downloads: the DMG (on a Mac), the installer (on a Windows PC), the AppImage (in containers on Linux), `SHA256SUMS` and `release.json`; from `git archive HEAD`, nothing uploads | `release/desktop.sh linux`, `macos`, `windows`, `sums` (`release/README.md`: options, signing, what each carries) |
| Check them: the AppImage in Debian 12 and Ubuntu 22.04 (no display; then with Xvfb, a clip playing), the DMG like a browser download on a Mac, the installer installed and removed on a Windows PC | `docs/qa/2026-10-27-desktop-release/` (`linux/containers.sh`, `linux/container_demo.sh`, `mac/check.sh`, `windows/install_check.ps1`; README there) |
| The signed and notarized DMG (and the hub's macOS archives): build, then check like a browser download | `SIGN_IDENTITY=… NOTARY_PROFILE=camstead-notary MAC_SESSION=gui release/desktop.sh macos`, the identity in the login keychain (`SIGN_KEYCHAIN`; `hub/release/README.md` → "Signing on a Mac"); `docs/qa/2026-10-27-mac-signing/check.sh` (README there) |

- **Video:** macOS plays clips with AVFoundation (video_player), Windows
  with Media Foundation (`video_player_win`; H.265 needs Microsoft's
  HEVC extension), Linux with libmpv (`video_player_media_kit`, set up in
  `prepareApp`): a development build uses the system's, the AppImage its
  own libmpv 0.41 (`release/README.md` → "Linux").
- **Update available** (computers, `lib/core/updates/app_updates.dart`):
  the site's `release.json` at most once a day (`UPDATE_URL`; empty turns
  it off), `contracts/updates.md`.
- **Seeing the Windows app:** an SSH session can't show a window; a
  journey runs in a signed-in person's session through a scheduled task,
  with their OK each time ("Traps: desktop builds").

## Traps: desktop builds

- **Linux links fail with "libfontconfig.so.1, needed by
  libflutter_linux_gtk.so, not found"** (also libgbm, libdrm for
  flutter_webrtc's libwebrtc.so): ld finds a prebuilt library's own
  dependencies only through `-rpath-link`, not `-L`. The desktop shell
  sets `LDFLAGS=-Wl,-rpath-link,…`; after changing it, delete
  `build/linux` (CMake keeps the old flags).
- **The Linux app needs `LD_LIBRARY_PATH=$APP_LD_LIBRARY_PATH`** to run
  on NixOS (the desktop shell exports it; `headless.sh` sets it):
  libflutter's GTK, libmpv and GL aren't on its RUNPATH.
- **Under Xvfb the first frame never came** while the session bus
  started the desktop's portal (xdg-desktop-portal): the
  Flutter engine reads the portal's Settings at start. `headless.sh`
  runs a bus with no service files and `GTK_USE_PORTAL=0`.
- **A Linux keyring for headless runs:** `gnome-keyring-daemon
  --foreground --unlock --components=secrets` with an empty password on
  stdin, in that bus, and a fresh `XDG_RUNTIME_DIR` each run (a stale
  control socket says "Address already in use").
- **A Linux with no sound server: libwebrtc aborts at the first peer
  connection** (`adm_helpers.cc:39` "Failed to initialize the ADM", exit
  134, no Dart error), whatever the connection negotiates, and its
  prebuilt library can't be given another audio module. So `prepareApp`
  checks for a server first (`lib/core/platform/linux_sound.dart`); with
  none it serves a PulseAudio stand-in with no speakers
  (`pulse_stand_in.dart`) and sets `PULSE_SERVER`, and live view plays
  video only ("No sound on this computer"). Anything new that calls
  flutter_webrtc must come after that check. `headless.sh` starts a
  PulseAudio null sink; `NO_SOUND=1` leaves it out
  (`docs/qa/2026-12-05-v1-final/linux-audio`).
- **No PipeWire server: opening a clip could freeze the Linux app for good**
  (2026-12-16, `history-open-clip` hung about 1 run in 30): mpv 0.41's
  PipeWire output fails, `pw_thread_loop_stop` never returns and media_kit
  waits for mpv on the UI thread; `LinuxSound.prepare` sets
  `SPA_PLUGIN_DIR=/dev/null` when no PipeWire socket answers, and
  `headless.sh` always (journeys run the app as a phone, so skip that).
- **Anything awaited at launch that reads a secret** stops the app on a
  Linux without a keyring (App lock did: "Unhandled Exception:
  PlatformException(Libsecret error …)"). `prepareApp` loads App lock,
  the hubs and the waiting request only once `KeyringStatus.ok`, and
  again in `onKeyringBack`.
- **Clips under Xvfb (llvmpipe) look washed out:** media_kit played the
  demo clip (0:04 of 0:12) with its light greys white, where ffmpeg's
  frame of the same file is grey. Check on a real Linux desktop before
  calling it a bug (2026-10-26, not seen elsewhere).
- **Windows: "No CMAKE_ASM_NASM_COMPILER could be found"** (webcrypto's
  BoringSSL): NASM goes in the app's folder on a Windows PC (`setup.ps1`),
  and `build.ps1` and `flutter.cmd` put it on PATH.
- **Goldens render on Linux only:** alchemist's config has no variant
  for Windows or macOS, and its testWidgets asserted while loading ("There
  must be at least one value to test in the testing variant"), so 38
  golden files failed on a Windows PC. `screenGolden`, `wideGolden` and
  `desktopGolden` (`test/helpers/themed.dart`) register one skipped test
  each off Linux; a golden written without them fails there again.
- **A test that starts a Unix tool** (`sleep`, `false`) fails or tests
  nothing on Windows: pick one per host (`ping -n 31 127.0.0.1` runs 30 s).
- **The Windows app in a signed-in person's session** (with their OK):
  `docs/qa/2026-12-04-v1/windows/walk.ps1` through a one-off scheduled task
  with `/IT`. Git there calls the SDK that SSH made "dubious ownership"
  (an administrator's token owns it) and `flutter.bat` dies reading its
  engine version: the script trusts it for its own process
  (`GIT_CONFIG_COUNT`, `safe.directory`). Its shots are the app's window
  only (PrintWindow, DPI-aware: on a scaled screen a plain one keeps only
  the top left). A debug run writes the camstead:// keys, the app's
  settings and the notification keys like a real install: remove them.
- **The Mac's screen over SSH:** `screencapture` says "could not create
  image from display" with the lid closed (and needs Screen Recording
  for `sshd-keygen-wrapper` when open). Journeys still run there (`flutter
  test integration_test/desktop_shots_test.dart -d macos
  --dart-define=SHOT_SKIP_PAIR=true`); the scanner would ask for the
  camera on the Mac's screen, hence SHOT_SKIP_PAIR.
- **macOS keychain:** `SecureSecretStore` uses the login keychain
  (`usesDataProtectionKeychain: false`); the data protection keychain
  needs a provisioning profile an ad-hoc or Developer ID build doesn't
  have (errSecMissingEntitlement). A rebuilt, differently signed app is
  asked for keychain access again.
- **`PlatformProvidedMenuItem` throws off macOS** ("Platform android has
  no platform provided menu"): `AppMenuBar` builds only when
  `PlatformCaps.menuBar`; a test of it sets
  `debugDefaultTargetPlatformOverride = TargetPlatform.macOS` and resets
  it before the test ends.
- **The macOS runner's CocoaPods files stay on a Mac** (as iOS's:
  "Traps: the Mac and Xcode"): `mac/ship.sh` sends `macos/Podfile*`, the
  workspace, the xcconfigs and the project file only the first time.
- **An ad hoc Mac app under the hardened runtime stops at launch** once
  copied anywhere ("Library not loaded: @rpath/media_kit_video.framework
  … mapping process and mapped file (non-platform) have different Team
  IDs", in `~/Library/Logs/DiagnosticReports/Camstead-*.ips`): library
  validation refuses ad hoc frameworks. Xcode's own Release build does
  the same. `release/mac_build.sh` leaves the runtime off when ad hoc and
  on with the Developer ID (one team).
- **Old libmpv leaves Linux clips on their first frame** (media_kit's
  software video output, which X11 sessions get: "VideoOutput: S/W
  rendering"): Ubuntu 22.04's 0.34 and Debian 12's 0.35 did, Debian 13's
  0.40 and the AppImage's own 0.41 play. A development build uses the
  system's.
- **Nothing on a computer may use the Documents folder**
  (`getApplicationDocumentsDirectory`, drift_flutter's default):
  without `xdg-user-dirs` (a bare container, a minimal Linux) it throws
  `MissingPlatformDirectoryException` and the Linux app showed no window
  until 2026-10-27. Use the app's support folder, as `AppDatabase.open`
  does on desktop.
- **The AppImage's traps** (binfmt handlers, mksquashfs and
  `SOURCE_DATE_EPOCH`, libraries named differently per distribution, GL
  ES in containers, long socket paths): `release/README.md` → "Traps".

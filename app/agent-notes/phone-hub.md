# The hub inside the app
Read before working on Phone only, Use as hub, the desktop hub (a computer as the hub: tray, login item, Pair a phone), the phone hub's key, or how the app follows the phone's network. Building the hub library: `app/agent-notes/builds-and-release.md` "The hub library"; Phone only QA: root `agent-notes/qa.md` "Phone only".

## The hub inside the app

- `core/hub/phone_hub.dart`, ADR 0018: "Phone only" runs it on
  `127.0.0.1`; **Use as hub** (Settings → Hub, Android) restarts the same
  hub in home mode, on the home network with away access and alerts.
- `HubKeepAlive` (`camstead/hub_keep_alive` channel) drives the Kotlin
  `hub/HubService` foreground service, which starts the hub through JNI
  (`hub/HubNative`) from the same config JSON, also after a reboot or an
  update (`HubBootReceiver`). The service never stops the hub; the app
  restarts it as this phone's only.
- `HubLibrary` (`core/hub/hub_library.dart`) asks once whether the library
  loads (`PhoneHubNative.load`, a call that does nothing); where it
  doesn't, `PhoneHub.available` is false and `unsupported` true: Welcome's
  Phone only is off with "This phone can't run the hub", Settings → Hub
  says the same, no call reaches the library, and the new camera's Wi-Fi
  setup is hidden.
- **The phone hub uses 127.0.0.1:47443 and UDP 47555.** These are fixed so
  the app's pairing holds between launches. "Remove" in Settings → Hub
  erases it (cameras, passwords, clips).
- **It can run beside a paired hub** (ADR 0018 §5): `addHome`
  (`features/pairing/presentation/widgets/add_home.dart`), from Settings and
  Switch home, offers Phone only on a phone that doesn't run one yet.
  `HubSetupPaths.addsAnother` says whether a pairing adds a home. The phone
  hub runs while the app is open whichever home shows, so ask
  `phoneOnlyActive()` (the one showing), never `phone.hubId != null`.
- In Phone only (`phoneOnlyActive()`) the hub is this phone: copy that
  names the hub gets a `…Phone` variant (`app/AGENTS.md` "Design system
  rules").

## The desktop hub

ADR 0109 ("The desktop hub"): on macOS, Windows and Linux the same
`NativePhoneHub` runs inside the app and becomes the home's hub.

- **What differs from a phone** (`core/di/core_module.dart` picks it by
  `PlatformCaps`): ports 8443 and UDP 8555 (`PhoneHubPorts.computer`);
  data in `desktopHubDir` (`~/Library/Application Support/com.mycamstead.app/hub`,
  `%LOCALAPPDATA%\Camstead App\hub`, `$XDG_DATA_HOME/camstead/hub`);
  the key in the login keychain, the Credential Manager or the Secret
  Service (`PhoneHubKey.platformVault`); `needsKeyring` on Linux without
  one.
- **Kept running:** `DesktopHubKeepAlive` (`core/hub/hub_keep_alive.dart`)
  over `DesktopShell` (`core/desktop/desktop_shell.dart`, channel
  `camstead/desktop_hub`): `macos/Runner/AppDelegate.swift`
  (`DesktopHub`, also `MainFlutterWindow.close`),
  `windows/runner/desktop_hub.cpp`, `linux/runner/desktop_hub.cc`; Linux's
  autostart file and `systemd-inhibit` are Dart (`LinuxAutostart`,
  `LinuxKeepAwake`). Every start in home mode sets the window to hide on
  close, the tray, the login item (unless turned off:
  `LocalPrefs.kHubOpenAtLogin`) and Keep awake (`kHubKeepAwake`);
  `stop` undoes them.
- **The tray's menu** (`core/desktop/desktop_hub_tray.dart`): Open, Pair a
  phone (its hub the active one, then `SettingsPaths.pairPhone`), Quit
  (`PhoneHub.stop`, then the runner quits).
- **Hidden at login:** `--hidden` (Windows' Run key, Linux's autostart) or
  macOS's login-item Apple event; the runner never shows the window, and
  `prepareApp` shows it if the app isn't the hub any more.
- **Flows:** `thisDeviceSetup()` (`phone_setup_cubit.dart`): on a computer
  it first asks `LocalHubProbe` for another hub on 8443 ("A hub runs
  here", Pair hub), then sets up like Phone only, then `setHome(true)` and
  the firewall (`HubKeepAlive.allowIncoming`, Windows). Welcome's
  `welcome.start` (Get started) runs it, or opens Set up a hub where this
  device can't be the hub, and `welcome.pair` is "I have a hub"; Set up a
  hub and On a computer offer it too; Settings → Hub has Open at login, Keep awake, Firewall
  (Windows) and Pair a phone (`PairPhoneScreen`, `PairPhoneCubit`: the
  hub's `pairLink()` as a QR, requests as they come).
- **QA:** `docs/qa/2026-10-26-desktop-hub` (`linux/as_hub.sh`, the smoke
  journey on any computer: `integration_test/desktop_hub_smoke_test.dart`).

## Traps: the desktop hub

- **A Mac's window isn't visible at launch** (`MainMenu.xib`,
  `visibleAtLaunch="NO"`): `applicationDidFinishLaunching` shows it, unless
  macOS opened the app as a login item. Calling `super` there or in
  `applicationShouldTerminate` is guarded: FlutterAppDelegate's header doesn't
  say which delegate methods it implements, and calling one it lacks crashes.
- **Linux's close button:** the runner connects its `delete-event` handler
  before the Flutter view exists, so it runs before the view's own (which
  turns a close into an exit request): connected later, the window would close
  and the app quit.
- **Windows maximises by showing:** `DesktopWindow.setUp(hidden: true)` skips
  the restored maximise at a login launch, or the window would appear.
- **GNOME shows no tray** without the AppIndicator extension, and a headless
  session has no StatusNotifierWatcher at all: `setTray` says false, Settings
  → Hub says "No tray icon on this desktop", the window still hides. QA runs
  its own watcher (`docs/qa/2026-10-26-desktop-hub/linux/sni_watcher.dart`).
- **Linux's tray library is loaded at run time**
  (`libayatana-appindicator3.so.1`, else `libappindicator3.so.1`): the desktop
  dev shell has it on `APP_LD_LIBRARY_PATH`; a package must carry or require
  it (phase 5).
- **Keep awake on Linux holds the real machine's sleep** (logind on the system
  bus, even in a headless session): QA leaves it off; its tests start `sleep`
  instead of `systemd-inhibit`.
- **No revive while Use as hub switches modes** (2026-10-27, on a Mac): the
  restart leaves the port empty for a moment, a request's failure called
  `revive`, and it started the hub again in the mode being left (the pref
  changes after the restart). `NativePhoneHub._switching` keeps `revive` out
  meanwhile.
- **macOS answers `notFound` for an app never registered as a login item**
  (macOS 26, a debug build): it counts as off, so the hub's start registers
  it; a refused register comes back as `error:<why>` (logged).
- **A Mac's login keychain is locked to a process started over SSH**
  (errSecInteractionNotAllowed, -25308, at the first write): journeys there
  run with `--dart-define=MEMORY_SECRETS=true` (`desktop_hub_smoke_test.dart`;
  `CoreOverrides.secrets` and `hubKeyVault`). The real keychain path needs a
  signed-in session.
- **Pumping frames while the window is hidden waits for ever** (no frame
  comes): a journey that closes the window waits with `Future.delayed` until
  it's back.

## The phone hub's key

`core/hub/phone_hub_key.dart`, ADR 0044. `PhoneHubKey` makes 32 random
bytes once and gives them to every phone hub start (`secretKey`), which
seals its camera passwords.

- iOS: `KeychainHubKeyVault` (this device only, never synced).
- Android: `AndroidHubKeyVault` → `camstead/hub_key` → Kotlin
  `hub/HubKey.kt` (Keystore-wrapped, `no_backup/phone-hub.key`), which
  `HubService` also reads at boot; the config it keeps never has the key.
- A read error is never a new key. A lost key: cameras come back
  `needsPassword`, and the grid's "Passwords needed" opens
  `CameraPasswordsList`, one line a camera (`PUT …/password`, also for
  "Password changed").

## The phone's network

`core/network/`, ADR 0048.

- `NetworkWatch` (connectivity_plus, settled 700 ms, at most 3 s while it
  flaps, the app back in front too) feeds `NetworkReconnect`: the hub
  inside the app gets `PhoneHub.networkChanged` (it tries every camera that
  isn't online now, showing them as connecting) and the active hub
  `networkChanged` (at home a 3 s look at its address, a fresh link if
  it's gone; away, `nudge`).
- `CamerasState.away` (Phone only, no camera answers; off Wi-Fi, cameras
  still trying count) shows "Away from home?" with Hub setup (Set up a
  hub with `?away=1`, ADR 0103) and `HubOnly.awayViewing`'s sheet, and
  "Out of reach" on tiles; live view follows a camera back, and its Out of
  reach has Hub setup too.
- Tests use `StaticNetworkSource` (desktop) or a fake `NetworkSource`.

## Traps: the hub inside the app

- **iOS can close the phone hub's port while the app is in the background**
  (2026-10-13: "Can't reach your hub" in Phone only on an iPhone). `start()`
  answers for a running hub without binding again, so `PhoneHub.revive` checks
  the port and stops and starts it. The repository calls it when a request or
  the live link can't connect, and bootstrap calls it when the app resumes.
- **The hub inside the app must stay on loopback** (2026-10-13). In home mode
  ("Use as hub") it reports home-network addresses and a helper like any hub,
  and the app used to follow them to its own process: LAN addresses, even a
  WebRTC session through the helper. After Turn off, the hub only listens on
  loopback, and the link stalled for over 30 s. `RealHubRepository(onDevice:
  true)` never relocates or goes remote; keep it that way
  (`docs/qa/2026-10-13-use-as-hub-off`).
- **Two things start the hub on Android: the app (dart:ffi) and its service
  (JNI, on its own thread).** A late start from the service could undo what
  the app just did (an erase, a mode change). So the service's start
  (`start_for_service`) acts only when nothing started a hub in that process
  (boot, update, a restarted process); otherwise the app owns it.
- **Reboot test phones with `adb shell svc power reboot`, not `adb reboot`.**
  `adb reboot` skips Android's shutdown, so an app opened seconds before can
  come back still "stopped" (the state is saved a little later), and a stopped
  app gets no boot broadcast: "Use as hub" then looked broken.
- **The hub inside the app keeps UTC unless told** (2026-10-17). A hub's day,
  recording schedules and mail quiet hours follow `ModeAutomation.timeZone`,
  which is UTC until Home & Away saves one, and Home & Away needs a hub at
  home. In the evening, west of UTC, that day's 24/7 video wasn't under Today.
  `PhoneHubZone` gives the hub inside the app the phone's zone when it starts
  or becomes the active hub. A real hub nobody set Home & Away on still keeps
  UTC.
- **Clip keys** reach the hub inside the app through `PhoneHubKeys`:
  `app/agent-notes/account-and-cloud.md` "Traps: cloud recording".

## Traps: the phone's network

- **connectivity_plus is held at 7.3.1** (2026-10-18): 7.3.2 needs `nm`
  0.6 and `dbus` 0.8, which geolocator_linux 0.2.6 can't share (as
  network_info_plus below). Its stream is `distinct`: Wi-Fi to another
  Wi-Fi with no gap between reports nothing; the app coming back to the
  front covers it.
- **The phone's Wi-Fi name** (network_info_plus, 2026-10-13) is null on
  emulators. Android quotes it, and answers `<unknown ssid>` without fine
  location or with location services off (`cleanSsid`). iOS answers null
  unless the signing profile carries
  `com.apple.developer.networking.wifi-info`. It's pinned to 8.2.1: 8.2.2
  needs `dbus` 0.8 through `nm`, which geolocator 14.1.1 can't share.
- **An emulator's mobile data reaches the host like its Wi-Fi** (both NAT
  to 10.0.2.2), so Wi-Fi off isn't "away from home" there. The network QA
  drops the camera's port on the cellular link with iptables (`adb root`,
  `network_qa.sh away on`): connections then hang until their timeout, as
  on a phone away from home.
- **No SIM does not mean mobile data is usable.** Android's `mobile_data=1`
  only records a setting. Don't turn off Wi-Fi for a WAN test without an
  actual alternate internet connection; restore Wi-Fi after network tests.

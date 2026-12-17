# QA scripts: hub features and app journeys
Read before running or writing QA for the hub's features (recording, automations, permissions, remote access, push) or the app's journeys on an emulator, the iPhone or the iOS Simulator. Brand drivers: `agent-notes/brands.md`; probes on the test camera: `agent-notes/owners-camera.md`.

## Whole-app journeys (the release gate)

`cd app && make journeys` (inside `nix develop .#desktop`, or from outside:
it enters the shells it needs). It builds the hub, the local cloud, the
fake ONVIF camera and one Linux debug build of
`integration_test/journeys/main.dart`, starts DynamoDB Local, a local S3
(rclone), mediamtx with a test pattern and the cloud on free ports, then
runs each journey as its own app process under its own Xvfb, D-Bus,
keyring and HOME, with a hub process of its own: in parallel, isolated,
about 15 minutes with `JOBS=10`. Only the outside is faked: StoreKit at the
plugin's edge (`FakeStore`: twice, pending, cancelled, failed, another
account's), iOS's alert permission, the share sheet and web pages.

| Goal | Command |
|---|---|
| Every journey | `make journeys` (`JOBS=<n>`, default 6) |
| Some, by glob | `make journeys ONLY='plus-* setup-guide-*'` |
| Again without building | `make journeys BUILD=no ONLY=…` |
| Rust builds outside the checkout | `make journeys JOURNEYS_TARGET=<folder>` |

Each journey leaves `app/build/journeys/<id>/`: `result.txt` (`ok`,
`known`, `FAIL`, `FIXED`), `app.log`, `hub.log`, the camera's log and
`failure.png`. A failure names the step, the page, the last toast (and
whether it had a button) and the words on screen. Must pass before any
TestFlight, Play or download build (`docs/RELEASING.md` "Before any build
goes out"). A new flow gets a journey in the file of its area and a row in
`docs/qa/USER_FLOWS.md`; a bug found and not fixed yet gets a `KnownBug`
mark with the words its failure must contain.

## Traps: whole-app journeys

- The sweeps (`sweep-routes`, `sweep-taps-N`) read the router: a new page
  is swept the day it's added. A page or a tap they must skip goes in
  `_skipRoutes` / `_skipTaps` in `sweep.dart`, with the reason.
- A journey on the hub inside the app (`hubInside: true`) runs alone: its
  ports are fixed (47443, 47555).
- `xvfb-run -a` races when started together: the runner gives each journey
  its own display range (`DISPLAY_FROM`, headless.sh).
- The fake camera's serial is unique per journey (`FAKE_ONVIF_SERIAL`):
  with the same serial, the second account's hub is told the camera
  belongs to another home.
- `/_local/clock` moves the cloud's clock for every journey at once: don't
  use it from a journey; `/_local/store/notify` and `/_local/recording/usage`
  are per account.
- The hub asks the cloud about cloud recording on its own schedule; a
  journey that needs the answer now pulls to refresh, as a person would.

## The hub on macOS and Windows

| Goal | Command |
|---|---|
| The hub on macOS or Windows: build, tests, a real run on a Mac or a PC (pair, the camera, a snapshot, live video, a recording; under the camera lock) | `cd hub && cargo build --release -p camstead-hub` there (hub/README.md "Mac and Windows"; Windows has no make: hub/agent-notes/platforms.md "macOS and Windows"); from a Linux machine `docs/qa/2026-10-18-hub-macos-windows/run.sh mac\|windows <out>` (README there) |
| The macOS download itself on a Mac, as a user gets it (checksum, Gatekeeper and README.txt's step, pair, the fake ONVIF camera with a test pattern, live view in headless Chrome, events, a recording, Ctrl+C; no real camera) | `hub/release/release.sh macos sums`, then `docs/qa/2026-10-25-hub-downloads-mac/run.sh <out> [seconds]` (README there) |

## Recording

A run on the test camera holds the camera lock with the `test` login
(`agent-notes/owners-camera.md` "Owner's camera").

| Goal | Command |
|---|---|
| Recording to the hub: 24/7, a camera pause and drop, a schedule's boundaries, the timeline (fresh hub, test-pattern camera with the E1 Pro's keyframe intervals) | `nix develop .#rust -c docs/qa/2026-10-17-hub-recording/hub_recording_qa.sh <out> [seconds of 24/7]`; on the test camera, holding the camera lock: `nix develop .#rust -c app/tool/lock.sh camera docs/qa/2026-10-17-hub-recording/real_camera_qa.sh <out> <host> [minutes]` (README there) |
| Cloud recording (fresh hub, test-pattern camera, rclone's S3 server, the local cloud and fake store; no device) | `nix develop .#rust -c docs/qa/2026-10-12-cloud-recording/cloud_recording_qa.sh <out> [seconds per phase]` (README there) |
| Manual recording: when capture begins and what it keeps (fresh hub, test-pattern camera with the E1 Pro's keyframe intervals, a camera pause) | `nix develop .#rust -c docs/qa/2026-10-13-manual-recording/manual_recording_qa.sh <out> [seconds]` ; on the test camera, still and panning: `CAM_USER=… CAM_PASS=… …/real_camera_qa.sh <out> <host> [seconds]` (empty `CAM_PASS`: a reset camera's factory login; README there) |
| Sound in the hub's video, a 30-minute manual recording that stops by itself, exports of 24/7 video (fresh hub, a test-pattern camera with beeps and flashes; ~35 min with the long recording) | `nix develop .#rust -c docs/qa/2026-10-17-clip-audio-export/pattern_qa.sh <out> [seconds of 24/7] [long: 1\|0]`; on the test camera (the card's week round trip, HD card files, sound, an export): `CAM_USER=… CAM_PASS=… [AUDIO_OFF=1] app/tool/lock.sh camera docs/qa/2026-10-17-clip-audio-export/real_camera_qa.sh <out> <host> [minutes]` (README there) |
| FTPS ingest on its own (hubless cameras) | `cd hub && cargo run -p camstead-ftps --example ftps_ingest -- <bind> <cert.pem> <key.pem> <cameras.json> <folder>` |

## Automations, sharing and permissions on the hub

A run on the test camera holds the camera lock with the `test` login
(`agent-notes/owners-camera.md` "Owner's camera").

| Goal | Command |
|---|---|
| Automations and time lapse (ADR 0038, 0039): a fresh hub, two test-pattern cameras, a webhook receiver (a simulated person → a webhook and a clip on the other camera; a time lapse checked with ffprobe) / the test camera (QA presets, the day and night stimulus, a 10-minute time lapse; never a sound) | `nix develop .#rust -c docs/qa/2026-10-17-automations/automations_qa.sh <out> [minutes] [interval s]` / `CAM_USER=… CAM_PASS=… nix develop .#rust -c app/tool/lock.sh camera docs/qa/2026-10-17-automations/real_camera_qa.sh <out> [host] [minutes] [interval s]`; tests: `cd hub && cargo test -p camstead-hub --test automations` (README there) |
| Automations v2 and Share device (ADR 0042): all of / any of within a window, a condition on another camera, a guest for 24 h with live view only (fresh hub, two test-pattern cameras, simulated people) / the camera's own rules, read-only unless `toggle <id>` (the test camera, under the camera lock) | `nix develop .#rust -c docs/qa/2026-10-17-sharing-automations/sharing_automations_qa.sh <out>` / `CAM_USER=… CAM_PASS=… app/tool/lock.sh camera hub/target/debug/examples/rules_probe <host> docs/qa/2026-10-17-sharing-automations/private/camera-rules [toggle <id>]` (build: `cd hub && cargo build -p camstead-reolink --example rules_probe`); tests: `cargo test -p camstead-core --lib automation`, `-p camstead-hub --test automations`, `--test api -- live_only revoking a_guest_for_a_day pushes_follow` (README there) |
| Per-camera permissions (ADR 0046): a viewer with both on one camera and history only on the other, a member with live only on one, a live session closed on one camera alone, an older app's patch, a camera added later (fresh hub, three test-pattern cameras, simulated people, HTTPS) | `CARGO_INCREMENTAL=0 nix develop .#rust -c docs/qa/2026-10-18-per-camera-permissions/per_camera_qa.sh <out>`; tests: `cd hub && cargo test -p camstead-hub --test api -- cameras_session_only cameras_history_only older_apps_still_work`, `cd app && fvm flutter test test/features/sharing/per_camera_test.dart` (README there) |

## Phone only

A journey on the test camera costs one failed `admin` login: one at a
time, never in a loop (`agent-notes/owners-camera.md` "Traps: the owner's
camera").

| Goal | Command |
|---|---|
| "Phone only" journey (no hub) | `cd app && tool/capture_shots.sh <device> <out> integration_test/phone_only_test.dart --dart-define=RTSP_URL=…` (or the test camera: `--dart-define-from-file=$HOME/.config/camstead/cam.env`, its `CAM_USER` and `CAM_PASS`; `docs/qa/2026-10-11-phone-only`) |
| "Phone only" as a 32-bit ARM app (an API 30 emulator's ARM translation, test camera) | `docs/qa/2026-10-18-armv7/armv7_qa.sh sdk`, then `emulator`, `camera start`, `build`, `install`, `journey <out>`, `inspect` (README there) |
| The live grid (ADR 0047; Phone only, four test-pattern cameras, its own emulator on 5590): all four live, a tile's live view and back, background and front, the picker, then the grid opened and closed in a loop counting crashes and each tile's decoded frames | `nix develop -c docs/qa/2026-10-18-live-grid/live_grid_qa.sh camera start`, then `emulator`, `install <profile apk>`, `setup`; `app/tool/lock.sh emulator …/live_grid_qa.sh journey <out>`, `… loop <out> 30`, `frames <out>`; `emulator-stop` (README there) |
| Live view opened and closed in a loop, counting app crashes (plain, HD switch, leaving mid-connect; test camera with both streams, Phone only) | `docs/qa/2026-10-18-webrtc-race/race_qa.sh camera start`, then on the device (`DEV=…`; `emulator64` boots an API 36 one): `install <apk> [abi]`, `setup`, `loop <out> <cycles>` (README there) |
| Phone only when the phone's network goes and comes back (ADR 0048; emulator-5596, a test-pattern camera, airplane mode or Wi-Fi off with mobile data that can't reach the camera; times "Connecting", online and live video) | `docs/qa/2026-10-18-network-changes/network_qa.sh camera start`, `emulator`, `install <apk>`, `setup`, `away on`, then `app/tool/lock.sh emulator …/network_qa.sh cycle <out> airplane\|wifi <runs> [hold s]` (README there) |
| Phone only's camera passwords sealed with the Keystore key (ADR 0044; emulator, a test-pattern camera with a login; reads the hub's database with `run-as`) | `nix develop -c docs/qa/2026-10-17-phone-keystore/keystore_qa.sh camera start`, then `… <emulator> <out> add` (`reopen`, `forget-key`, `lost`); the store's side: `cargo test -p camstead-store` (README there) |

## Use as hub

| Goal | Command |
|---|---|
| "Use as hub" (an old Android phone as the hub; emulator, test camera, self-hosted helper, reboot) | `docs/qa/2026-10-11-use-as-hub/use_as_hub_qa.sh <emulator> <out>` (README there) |
| "Use as hub" on and off, timing the reconnect (emulator, test camera, self-hosted helper) | `docs/qa/2026-10-13-use-as-hub-off/off_qa.sh <emulator> <out> [cycles]` (README there) |

## Accounts, roles, sharing and restore

| Goal | Command |
|---|---|
| Cloud-by-default QA (emulator, deployed cloud) | `docs/qa/2026-10-09-cloud-default/cloud_qa.sh` (README there) |
| Sharing and app lock QA (emulator, fresh hub) | `docs/qa/2026-10-09-sharing/sharing_qa.sh` and `integration_test/app_lock_test.dart` (README there) |
| Role and feature journeys (demo mode, every role) | `cd app && tool/lock.sh emulator tool/capture_shots.sh <device> <out> integration_test/roles_test.dart` (and `features_test.dart`; `docs/qa/2026-10-11-roles-features`) |
| Account journey (emulator, deployed dev cloud) | `cd app && tool/capture_shots.sh <device> <out> integration_test/account_test.dart --dart-define=CLOUD_URL=<dev ApiUrl> --dart-define=E2E_EMAIL_CODE=<SSM>` (`docs/qa/2026-10-11-accounts`) |
| Restore after a reinstall and camera claims (emulator, local cloud on DynamoDB Local, two fresh hubs, sample-driver test camera) | `docs/qa/2026-10-12-restore/restore_qa.sh <emulator> <out>` (README there) |

## Remote access, push and alerts

| Goal | Command |
|---|---|
| Away-access and UnifiedPush QA (emulator) | `docs/qa/2026-10-09-away-access/` (`away_qa.sh`, `unifiedpush_qa.sh`) |
| Relay allowance QA (emulator, local cloud + coturn) | `docs/qa/2026-10-09-relay/relay_qa.sh <device> <out>` (README there) |
| App remote transport e2e | `cd app && make e2e-remote DEVICE=emulator-5580 ENV=remote-qa` (see `docs/qa/2026-10-05-remote/README.md`) |
| Android FCM e2e | `cd app && make e2e-push DEVICE=<device> ENV=push-qa` (isolated setup in `docs/qa/2026-10-05-camera-recovery/README.md`) |
| iOS push e2e (a Mac, its Simulator, a cloud relay) | `docs/qa/2026-10-11-ios-push/push_ios_qa.sh <simulator udid> <out> <cloud URL>`; the extension's decryption alone: `app/tool/test_push_extension.sh` (README there) |
| Away alerts (camera webhook → cloud → FCM; emulator, the test camera, a cloud) | `docs/qa/2026-10-11-away-alerts/away_alerts_qa.sh <emulator> <out> <cloud URL>`; the camera's slots: `cargo run -p camstead-reolink --example webhook_probe -- <host> list` (README there) |
| Notification controls and alert pictures (emulator, fresh hub, test camera, self-hosted helper with real FCM) | `docs/qa/2026-10-12-alert-pictures/alert_pictures_qa.sh <emulator> <out>` (README there) |
| Doorbell rings: ring sheet, Answer, rate limit, quiet hours, muted (emulator, demo + fresh hub, test camera, self-hosted helper with real FCM) | `docs/qa/2026-10-12-doorbell/doorbell_qa.sh <emulator> <out>` (README there) |
| A real Reolink doorbell (and the Tapo) through a fresh hub, step by step; the Linux desktop app on it (looks only; `CHANGE_TUNE=true` sets the chime's visitor tune and back, after asking) | `docs/qa/2026-12-05-v1/reolink-doorbell/doorbell_hub_qa.sh <step>` and `desktop.sh` under `app/tool/lock.sh doorbell` (README there) |

## The iPhone and the iOS Simulator

Runs on the test camera hold the camera lock, and a journey there
costs one failed `admin` login: one at a time (`agent-notes/owners-camera.md`). Live
view on the Simulator needs the MacBook's lid open ("Traps: the Mac and
the iOS Simulator").

| Goal | Command |
|---|---|
| Live video and PTZ reliability (a real iPhone on a Mac, the test camera) | `cd hub && KC=<keychain folder on the Mac> ../docs/qa/2026-10-10-live-reliability/live_qa.sh <out> [soak s]` (`WIRELESS=1` without USB); HD pans: `hd_pans.sh` there (README there) |
| Journeys on a real iPhone (on USB to a Mac; debug builds, the test camera, a hub on the Mac for manual recording) | `docs/qa/2026-10-17-iphone/harness/` (`journey.sh`, `run_journey.sh`, `locked_run.sh`; `UDID=…` from `xcrun devicectl list devices`): a warm-up run grants Local Network first, `devicectl` takes the screenshots (README there) |
| Matter through Apple's MatterSupport (ADR 0102), no camera and no Matter device: Phone only's "Matter needs a hub on iPhone", a real `perform()` for a paired hub at a TEST-NET address, then demo mode's add; the extension's hand-off alone | in a copy of the app on a Mac, on a Simulator of its own: `tool/capture_shots.sh <simulator> <out> integration_test/matter_apple_test.dart`; `tool/test_matter_extension.sh` (`docs/qa/2026-10-25-ios-matter`, README there) |
| Doorbell ring timings on a Mac's iOS Simulator (ring → alert through the dev helper, FCM and APNs; tap → first frame; home and away, warm and cold; fake doorbell, no camera) | the rig on a Linux machine (`docs/qa/2026-12-17-doorbell/rig.sh`, `ios/tunnels.sh`), then `ios/ring_ios.py warm\|cold` on the Mac and `ios/left_home.sh` (README there, "Rerun (iOS)") |
| Camera settings, recording and automations on a Mac's iOS Simulator against the test camera (Phone only: settings, detection, masks and reads; a preset, an automation's Test, a time lapse; 24/7, Day, an export, Download to Photos) | `docs/qa/2026-10-17-ios-sim/harness/locked_sim.sh <name> integration_test/<journey>_real_test.dart --dart-define=CAM_HOST=…` from a Linux machine: it holds the camera lock and runs `sim_journey.sh` on the Mac, which reads the camera before and after (README there) |

## The desktop app

ADR 0109: the app as a client on Linux (headless, screenshots), macOS and
Windows, and against a fresh local hub with the fake ONVIF camera (ports
18631/18731/8233/8664/18135, `PORT`… to move them):
`app/agent-notes/builds-and-release.md` "Desktop builds" and
`docs/qa/2026-10-26-desktop-clients/README.md`. Stripe Checkout in the desktop
app against a local cloud's fake Stripe (ADR 0110):
`app/agent-notes/testing.md` "Journeys" and
`docs/qa/2026-10-26-stripe-app/README.md`.

The desktop app as the hub (ADR 0109, the desktop hub):

| Goal | Command |
|---|---|
| Linux, headless: This computer becomes the hub (8443, UDP 8555: nothing else may hold them), adds the fake ONVIF camera (18145, RTSP 8674), a second app (a copy of `app/`, its own session) asks and is approved in People, the window closes (the hub keeps running, a standalone hub on 8443 is refused), the second app watches live, a StatusNotifierWatcher clicks the tray's Open | `nix develop .#rust -c docs/qa/2026-10-26-desktop-hub/linux/as_hub.sh <out>` (README there) |
| A Mac (and a PC in a signed-in session): This computer, a phone played over HTTPS asks and is approved, the window hides and comes back, the login item's state; `CLEAN_UP=true` leaves no login item or hub | `integration_test/desktop_hub_smoke_test.dart` (`app/agent-notes/builds-and-release.md` "Desktop builds") |

## Traps: the desktop hub's QA

- **headless.sh gives each app a home of its own, so FVM looks for its
  SDKs there** and starts installing Flutter: the scripts export
  `FVM_CACHE_PATH=$HOME/fvm` first.
- **Two `flutter test -d linux` runs can't share a project folder** (one
  build folder): the second app builds in a copy of `app/` under the QA
  folder's `private/`.
- **On a person's own Mac, the smoke journey registers a real login
  item** for the test build: run it with `--dart-define=CLEAN_UP=true`.

## Traps: QA hubs and test cameras

- **QA hubs share ports.** `onvif_qa.sh` and `doorbell_qa.sh` both default
  to 18451/18561/8183; a second one fails with "Address already in use".
  `onvif_qa.sh` takes `PORT`, `UDP` and `DEV_PORT`.
- **mediamtx writes `auto.crt` and `auto.key` where it runs.** QA test
  cameras run it inside a `docs/qa/**/private/` folder. Until 2026-10-11 the
  privacy check missed multi-line PEM keys like that one (it read files a
  line at a time); it now reads each file whole.
- **`pkill -f "mediamtx mediamtx.yml"` kills the shell that runs it**
  (2026-10-21): the calling `sh -c` command line holds the pattern,
  so the first RTSPS QA stop killed its caller (exit 144), and it would
  kill any other QA run's mediamtx started the same way. Stop what you
  started by its pid (`rtsps_qa.sh` keeps `mediamtx.pid`; `nix shell -c`
  execs, so that pid is mediamtx).
- **Restarting mediamtx ends its ffmpeg publishers**: their RTSP session
  closes and ffmpeg exits, so the paths answer 404 afterwards. QA scripts
  that restart it (a new certificate, a reboot) start the test patterns
  again (`rtsps_qa.sh camera_restart`).
- **ffmpeg 9 checks TLS certificates by default**: an `rtsps://` ffprobe
  of a self-signed camera fails ("Peer certificate failed verification").
  Give the certificate a SAN for the address and pass `-ca_file`, or
  `-tls_verify 0`.
- **mediamtx logs a refused login twice**: a `WAR … failed to
  authenticate` line, then an `INF … closed: failed to authenticate`
  one. Count the `WAR` lines only.
- **`pattern_rtsp` (camstead-media's example) never answers a keepalive
  once it plays**: the hub's RTSP session drops after 30 s ("Server failed
  to respond to keepalive") and starts again. Fine for short runs; use
  mediamtx with ffmpeg where a session must last.
- **The fake ONVIF camera has no snapshot address** (`GetSnapshotUri` is
  refused on purpose). Since ADR 0106 its snapshot and event pictures are
  the hub's own, from an H.264 keyframe of its test pattern (until then
  they answered 409). Test a camera's own pictures with another fake
  (Dahua, Hikvision `--snapshot`).

## Traps: the Mac and the iOS Simulator

- **A freshly erased iOS 27 Simulator gives apps no APNs token**
  (2026-12-15, Xcode 27.1, iOS 27.0; `docs/qa/2026-12-15-ios-push`).
  - What you see: after Allow, the app logs "[push] push setup unavailable"
    every 40 s and Firebase logs `I-FCM002022` (no APNs token). Neither
    `didRegisterForRemoteNotifications` nor `didFail…` is ever called.
  - Why: SpringBoard logs "Request per-app token" for the app, but the
    request never reaches the Simulator's `apsd`. Build 31 fails the same
    way, so it isn't the app.
  - Fix: after boot, wait for `apsd` (about 30 s), then
    `xcrun simctl spawn <udid> launchctl kickstart -k system/com.apple.SpringBoard`,
    and start the app after that. The token then comes about 0.1 s after
    the app registers. An app that registered too early only gets its token
    once SpringBoard has restarted and the app has been started again.
- **The app "crashed" on a real iPhone with no crash report**
  (2026-12-09, 1.0.2 from TestFlight): it was ended by another Xcode tool.
  - What happened: a UI-test loop for another Flutter app on the same phone sends SIGTERM to the phone's process named `Runner`. Every Flutter
    app's process has that name, so it hit Camstead too.
  - The proof is in the phone's log: `exited due to SIGTERM | sent by
    dtappserviced`. A real crash leaves a `Runner-*.ips` (`xcrun devicectl
    device info files --device <udid> --domain-type systemCrashLogs`).
  - Reading the phone's log needs root on the Mac:
    `sudo log collect --device-udid <udid> --last 3h --output
    ~/simpair/phone.logarchive && sudo chown -R $USER
    ~/simpair/phone.logarchive`. Then use `/usr/bin/log show <archive>`,
    not zsh's `log` builtin. `devicectl device sysdiagnose` stops at
    Apple's consent notice.
  - Don't launch the app on someone's phone to find out: use the
    Simulator and these logs.
- **The Mac's lid must be open for live view on the iOS Simulator**
  (2026-10-22, build 20): with the MacBook's lid closed, the app aborted as
  live view started, in WebRTC's audio thread
  (`AUVoiceIO::GetVoiceProperty` → `_ReportRPCTimeout`, SIGABRT; crash
  reports in the Mac's `~/Library/Logs/DiagnosticReports/Runner-*.ips`).
  It failed three runs in a row, while the demo journeys (no WebRTC sound)
  passed. With the lid open it passed at once. Before a camera journey,
  check `ioreg -r -k AppleClamshellState -d 4 | grep '"AppleClamshellState"'`
  on the Mac (`No` = open).
- **Apple's Matter sheet doesn't start on the Simulator** (2026-10-25,
  Xcode 27.1, iOS 27.0).
  - What does work there:
    - `MatterAddDeviceRequest.isSupported` is true;
    - `perform()` reaches `homed` through `com.apple.matter.support.xpc`;
    - Flutter's Simulator build signs the keychain group, so the hand-off
      items are written and deleted.
  - What fails: SpringBoard's remote alert for HomeUIService ends with
    "invalidated due to view service initialization failure". `homed`
    logs `HMErrorDomain` 23, and `perform()` throws
    `com.apple.MatterSupport` 1, which the app shows as "Apple's setup
    stopped".
  - The Matter extension never launches there. Its hand-off is tested
    with `tool/test_matter_extension.sh` instead, and the whole flow
    needs a real iPhone.
- **XCTest's tap waits about 1.9 s before it touches** (2026-12-17, Xcode
  27.1): `tap()` on a SpringBoard banner first waits for SpringBoard to
  settle, then logs "Synthesize event". Timing from the call adds those
  seconds: time a tap from "Synthesize event"
  (`docs/qa/2026-12-17-doorbell/ios/ring_ios.py`).
- **`simctl create` with "iPhone 17" needs the iOS 27.0 runtime**: with
  27.1 it says "Incompatible device".

## Screenshots for visible changes (definition of done)

A visible change shows itself in its pull request: **before and after
pictures in the description's "Screenshots" section**, from demo mode or
the goldens, never a real home (rule 11). `tools/pr_screenshots.sh <n>
--goldens` adds every golden the branch changed (`app/test/goldens/`,
committed), before and after side by side; demo-mode captures (the
`docs/media/` scripts below, the desktop shots) go as extra arguments.
GitHub's CLI can't attach pictures: the script keeps them on the
`pr-assets` branch of `origin`.

A full QA round also keeps its frames in `docs/qa/YYYY-MM-DD-<feature>/`:
numbered files (`01_welcome.png` …) plus a `README.md` with a table
(`# | Screen | File`) that says the device, build, theme and how the
frames were captured.

## The README's pictures and video

`docs/media/` holds the README's demo-mode GIF, MP4, five phone pictures
and one desktop picture (rule 11: demo mode only). Remake them after a
visible change to those screens:

| Goal | Command |
|---|---|
| Phone pictures, GIF and MP4 (Android emulator; real touches from the host, Android's touch dots on, a clean status bar) | `nix develop -c app/tool/lock.sh emulator docs/media/make_media.sh <emulator>` (needs `app/packages/camstead_hub_native/native/android-x64/libcamstead_embed.so`: `make native` or a copy) |
| The desktop picture (Linux, headless) | from `app/`, in `nix develop ..#desktop`: `../docs/qa/2026-10-26-desktop-clients/linux/shots.sh <out> integration_test/readme_desktop_test.dart`, then crop `<out>/desktop.png` to the window (`ffmpeg -i … -vf crop=1280:800:0:0 docs/media/desktop.png`) |

Keep the GIF under 15 s and 5 MB (GitHub shows it inline and loops it).
The journey's own taps (`tester.tap`) leave the test binding's crosshairs
in the picture: the phone journey prints `CAMSTEAD_TAP x y` and the script
taps with `adb shell input tap` instead.

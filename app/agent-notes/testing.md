# Tests, goldens and journeys
Read before writing or fixing widget, golden, cubit or integration tests, or running a journey on an emulator, an iPhone or the iOS Simulator. The DoD's test rules: root `AGENTS.md` "Definition of done"; QA scripts across hub and app: root `agent-notes/qa.md`.

## Journeys

Run from `app/`. A run on the test camera holds the camera lock with the
`test` login (root `AGENTS.md` "Owner's camera"); never send `siren on:true`
there (the real-hub journey only pans right and back).

| Goal | Command |
|---|---|
| Whole-app journeys, the release gate (real wiring, a real hub, the local cloud, headless on Linux; root `agent-notes/qa.md` "Whole-app journeys") | `make journeys` (`ONLY='<glob> …'`, `JOBS=<n>`, `BUILD=no`) |
| Native remote transport journey | `make e2e-remote DEVICE=emulator-5580 ENV=remote-qa` (config and limits: `docs/qa/2026-10-05-remote/README.md`) |
| Real FCM journey (Android) | `make e2e-push DEVICE=<device> ENV=push-qa` (isolated hub; see `docs/qa/2026-10-05-camera-recovery/README.md`) |
| QA screenshots of History | `make screenshots SHOT_TARGET=integration_test/history_shots_test.dart SHOT_OUT=…` |
| Real hub e2e | `tool/capture_shots.sh <device> <out> integration_test/real_hub_test.dart --dart-define=PAIR_URI='…'` (link from `cd hub && make pair` on a hub with no device yet; with an owner, an invite: ADR 0107) |
| Access requests (a hub of its own; the owner denies, then approves, with curl) | `../docs/qa/2026-10-26-pair-requests/pair_request_qa.sh <device> <out>` (after `cargo build -p camstead-hub` in `hub/`) |
| Privacy mode against a real hub (switches the camera, leaves it off, unpairs itself) | `tool/capture_shots.sh <device> <out> integration_test/privacy_real_hub_test.dart --dart-define=PAIR_URI='…'` |
| Privacy mode QA screenshots (demo) | `make screenshots SHOT_TARGET=integration_test/privacy_shots_test.dart SHOT_OUT=…` |
| Home & Away QA screenshots (demo) | `make screenshots SHOT_TARGET=integration_test/home_away_shots_test.dart SHOT_OUT=…` |
| Background geofencing against a real hub | `../docs/qa/2026-10-08-home-away/geofence_qa.sh emulator-5584 env/geofence-qa.json` (setup in that folder's README) |
| Restore journey (homes.md: link, reinstall, rejoin from home; a local cloud and a fresh hub) | `tool/capture_shots.sh <device> <out> integration_test/restore_link_test.dart --dart-define=CLOUD_URL=http://<host LAN IP>:<port> --dart-define=ACCOUNT_EMAIL=<n>@e2e.camstead.test --dart-define=E2E_EMAIL_CODE=424242 --dart-define=PAIR_URI='…' [--dart-define=CAMERA_HOST=… CAMERA_USER=… CAMERA_PASS=… CAMERA_NAME=…]`, then (fresh install: `flutter test` uninstalled it) `integration_test/restore_rejoin_test.dart` with the same CLOUD_URL, ACCOUNT_EMAIL, E2E_EMAIL_CODE (and CAMERA_NAME) |
| A claimed camera refused for a second account (homes.md §3) | `tool/capture_shots.sh <device> <out> integration_test/claim_test.dart` with CLOUD_URL, E2E_EMAIL_CODE, a second `ACCOUNT_EMAIL`, the second hub's `PAIR_URI` and the claimed camera's `CAMERA_HOST`/`CAMERA_USER`/`CAMERA_PASS` (or `CAMERA_MAIN_URL`) |
| Account journey against a deployed cloud (email code, phones, delete) | `tool/lock.sh emulator tool/capture_shots.sh <device> <out> integration_test/account_test.dart --dart-define=CLOUD_URL=<dev ApiUrl> --dart-define=E2E_EMAIL_CODE=<SSM /camstead/dev/e2e/email_code>` (`docs/qa/2026-10-11-accounts`) |
| Stripe Checkout on the Linux desktop app against the fake Stripe (ADR 0110: sign in by email code, Plus by the done page's link, a top-up by focus, Manage, a refused second Plus, the cancel page; the journey plays the browser) | `cd cloud && TABLE_SUFFIX=<name> make local LOCAL_PORT=<port>`, then from `app/`: `../docs/qa/2026-10-26-desktop-clients/linux/shots.sh <out> integration_test/stripe_desktop_test.dart --dart-define=CLOUD_URL=http://127.0.0.1:<port> --dart-define=E2E_EMAIL_CODE=424242` (`docs/qa/2026-10-26-stripe-app`) |
| Google and Apple sign-in on the Linux desktop app against a local cloud (ADR 0111: the cloud's page, the app's loopback listener and code swap, Cancel, Apple's own cancel; the journey plays the browser and the providers) | `PORT=<port> TABLE_SUFFIX=<name> DYNAMODB_ENDPOINT=http://localhost:8000 CAMSTEAD_DEV=1 cloud/target/debug/camstead-cloud` (or `make local`), then from `app/`: `../docs/qa/2026-10-26-desktop-clients/linux/shots.sh <out> integration_test/browser_sign_in_desktop_test.dart --dart-define=CLOUD_URL=http://127.0.0.1:<port>` (`docs/qa/2026-10-27-browser-sign-in`) |
| Set up a hub (ADR 0103; no hub, no cloud: Email me signed in with a faked cloud, signed out through the phone's mail draft or share sheet, then Pair hub) | `tool/capture_shots.sh emulator-5668 <out> integration_test/hub_setup_shots_test.dart` (`docs/qa/2026-10-25-hub-setup`; a `CAMSTEAD_KEY 4` line makes the script press BACK over the mail app and the share sheet) |
| Adaptive layout QA screenshots (demo; tablet, foldable, iPad: two panes, live in a pane, full screen, the live grid, a clip, Settings) | `tool/capture_shots.sh <device> <out> integration_test/adaptive_shots_test.dart --dart-define=SHOT_PREFIX=<device> --dart-define=SHOT_ORIENTATIONS=as_is --dart-define-from-file=env/local.json`, turned from outside ("Traps: integration journeys"; `docs/qa/2026-10-26-adaptive-layout`) |
| Journeys and screenshots on the iOS Simulator (Mac) | `tool/capture_shots.sh <simulator-udid> <out> integration_test/<test>.dart --dart-define-from-file=env/local.json` (uses `xcrun simctl`; use a dedicated simulator) |
| Camera settings, controls and recording on the iOS Simulator against the test camera (Phone only; camera lock, the camera read before and after) | `docs/qa/2026-10-17-ios-sim/harness/locked_sim.sh <name> integration_test/camera_settings_real_test.dart --dart-define=CAM_HOST=…` (also `controls_automation_real_test.dart`, `hub_recording_real_test.dart`; README there) |

## Traps: widget and golden tests

- **A screen with a spinner never settles**: a golden of the pair
  screen's waiting stage timed out in alchemist's `pumpAndSettle`. Pass
  `pump: precacheThenPump(8)` (`test/goldens/pair_requests_golden_test.dart`).
- **Whole-app tests build inside `tester.runAsync`** (`pumpTestApp`), and
  the demo hub reads pictures from disk (`DiskBundle`): `rootBundle` and
  drift never complete inside the fake-async zone. The test app swaps the
  camera cache for `MemoryCameraCache` for the same reason.
- **Screens with endless motion** (connecting shimmer, live dot, demo video
  drift, scanner sweep) never `pumpAndSettle`: pump fixed frames
  (`precacheThenPump` in goldens, `settle()` in whole-app tests).
- **Golden scenarios set their own MediaQuery size** (`phone()`), else
  layouts read the much wider golden canvas.
- **A screen widget test needs a phone-sized view**
  (`tester.view.physicalSize`): in the default 800×600 window lazily built
  lists don't build what's below a square viewfinder.
- **Long settings forms build lazily**: a widget test that needs a row far
  down sizes the view tall (`phoneSized` in `delivery_screens_test.dart`)
  rather than scrolling to it.
- **A `BlocProvider(create:)` at the same place keeps its first cubit**:
  pump something else in between when a test shows two cameras in a row;
  routes key screens by id (`ValueKey(id)`).
- **Widget tests and goldens with video** install `FakeVideoPlatform`
  (`test/helpers/fake_video.dart`): videos open at once, record calls, and
  draw nothing (the poster shows through).
- **Goldens show local clock times.** `make test`/`make goldens` pin
  `TZ=America/New_York` (in the Makefile). Running `fvm flutter test`
  directly on a machine in another zone changes every golden with a time on
  it.
- **`--total-shards` breaks three goldens** (`history_timeline`,
  `cameras_settings`, `wide_cameras`; 2026-12-26): it splits the tests inside
  a file, and these need what an earlier test of their file loaded. To run the
  suite in parts, give each part whole files, in a checkout of its own: two
  `flutter test` at once in one checkout share `build/unit_test_assets`.
- **"ink_sparkle.frag does not contain appropriate runtime stage data …
  Found stages: Vulkan"** in tests that tap: `build/unit_test_assets` is stale
  after the app was built there (2026-12-26). Remove that folder and run again.
- **`--update-goldens` on `test/store/store_shots_test.dart` rewrites every
  store screenshot** in `docs/qa/2026-10-13-store-listing/`, also the ones
  that didn't change (they come back with other bytes). Those are the store
  listing's images: restore the unchanged ones with `git checkout --` and
  keep only the screens that really changed.
- **Welcome must show "Try demo" at 1× on a 6.3-inch iPhone**
  (`welcome phone only short phone`, 402 × 802). A new button there needs
  room from the art (`_artShare`, 0.17 at 1× since Hub setup, 2026-10-25),
  but not at large text: there the page scrolls anyway, and a smaller art
  makes its LIVE and Person badges run into the shield. Check both scales.
- **Another app over the journey's app hangs `tester.pump`** (2026-10-25:
  a `mailto:` opened Gmail's first-run screen on emulator-5668, which has
  Gmail and no account). A backgrounded app draws no frames, so `pump`,
  `tapOn` and `pumpFor` wait forever. Tap with `tester.tap` alone, then
  wait with `Future.delayed`, shoot and press BACK through the host
  (`CAMSTEAD_KEY 4`, `coveredShot` in `hub_setup_shots_test.dart`), and
  pump again only after. The journey can't press BACK itself.
- **A new Settings or Camera settings row far down isn't in their
  goldens**: `app/agent-notes/cameras-and-settings.md` "Traps: camera
  settings pages".
- `test/fixtures/tls/` holds a throwaway self-signed certificate and key
  for the pinning test (not a secret; regenerate with
  `nix shell nixpkgs#openssl`).
- **A mouse or a key in a widget test** (ADR 0108):
  `tester.createGesture(kind: PointerDeviceKind.mouse)` then `addPointer`
  hovers; `sendKeyEvent(LogicalKeyboardKey.tab)` moves the focus and turns
  Flutter's highlight mode to "traditional", which `FocusableActionDetector`
  needs before it reports focus (and hover: `CsPressable` uses its own
  `MouseRegion` for the tint so a trackpad over a just-touched tablet shows
  it). Keys reach a page only while its focus node has the focus: pump a
  frame after it opens (`CsPageKeys` and `LiveKeys` ask for it after their
  first frame).

## Traps: cubit tests

- **PairingCubit's clock defaults to real time** (2026-10-26): a test's
  `pendingPair()` expires a day after `testNow`, so without `clock:
  testClock` the waiting stage reads it as expired at once and shows
  "Request expired". Its `delay` must yield to the event loop
  (`Future.delayed(Duration.zero)` after recording): a delay that
  returns at once spins the polling loop on microtasks.
- **Live view's effects are one-shot**: the next `copyWith` clears
  `effect`. A test of an effect (`answerNoTalk`, `talkFailed`) listens to
  the stream; reading `state.effect` at the end misses it.
- **A one-shot effect can be overwritten at once** (2026-10-17, masks): an
  emit right after the effect's (the picture taken again) cleared
  `state.effect` through `copyWith`. Listeners still get it, but a test
  reading `state.effect` doesn't: `copyWith(keepEffect: true)` keeps it,
  under the same `effectId`.
- **An effect that `load()` emits is lost without its listener.** The
  screens create a cubit in `BlocProvider(create:)` and load it there, so
  the `BlocListener` is mounted before any answer comes back. A test that
  loads first and pumps the screen afterwards never sees the sheet
  (2026-10-14: the clip keys' recovery code prompt). Pump, then load.
- **A blocTest's `verify` runs after the cubit is closed**: anything that
  edits the cubit belongs in `act`.
- **Closing an `AccountCubit` inside a `testWidgets` body hangs** (its
  revoked-stream subscription never finishes cancelling in fake async; the
  test times out after 10 minutes). Close cubits with `addTearDown`.
- **Don't await a cubit's `close()` in a widget test body** (2026-10-17,
  `day_bar_test.dart`): it never returned there, even after the tree was
  gone, and the test timed out. End the test with no timer pending (a
  retry's wait) and let `addTearDown(c.close)` close it.
- **`LocalTimeZone()` without a name hangs a widget test** (2026-10-17): it
  asks flutter_timezone's platform channel, which never answers there, and
  the test times out after 10 minutes. Pass
  `LocalTimeZone('America/New_York')` to cubits under test.

## Traps: integration journeys

- **Pasting a link right after Scan again misses the sheet's button**
  (2026-10-26): Scan again cross-fades the pair screen and the paste sheet
  slides in, so `tester.tap(pair.submit)` warned "would not hit test" and
  nothing was sent. Pump a second before each tap (`pasteLink` in
  `integration_test/pair_request_test.dart`).
- **`launchApp(tester)` ignores the `--dart-define`s.** Its default `Env`
  has push off and no `RENDEZVOUS_URL`, and a phone hub with no URL uses
  the hosted cloud (prod). A journey that needs push or a QA cloud passes
  `env: Env.fromDefines()`. Without it the "Use as hub" probe met a hub
  connected to prod, got `hub_offline` from the QA helper, and the script
  counted that as a pass (it now requires the data channel).
- **An integration test's `Env(...)` has no Google ids.** Only
  `Env.fromDefines()` has defaults. `account_test.dart` copies them, or
  "Continue with Google" is hidden.
- **`launchApp` registers new instances.** A journey that relaunches (a
  clean start) must read `GetIt.I<…>()` again afterwards; held references
  are the old, emptied ones ("no active hub").
- **A second `launchApp` in one test reuses the old widget tree** unless it
  is torn down first (`launchApp` now pumps an empty widget before).
  Without that, the app lock gate kept its closed cubit and never locked.
- **Demo journeys can play any role** (`launchApp(demoRole: …, demoScope:
  …)`): `roles_test.dart` and `features_test.dart`
  (docs/qa/2026-10-11-roles-features). The demo hub doesn't check scope for
  snapshots and PTZ, and lets every role read Home/Away, so it checks what
  the screens show, not what a real hub refuses
  (`hub/crates/camstead-hub/tests/api.rs` covers that).
- **`flutter test` force-stops and uninstalls the app when a journey
  ends** (Android and iOS), and with it anything the journey set up. Pass
  `--no-uninstall` to keep it. Opening that build again runs the journey
  again (its entry point is the test): install the normal build over it
  (`adb install -r`, data kept) to use what it set up
  (`docs/qa/2026-10-11-use-as-hub/use_as_hub_qa.sh`).
- **`flutter test` on a device builds into `build/.../app-debug.apk`**,
  replacing a real build there; its entry point is the test's `main`. Copy
  the real APK aside first when a QA step needs the app's own `main` (the
  UnifiedPush background entry `--unifiedpush-bg`). Use `--no-uninstall`
  to keep the app and its data after the test.
- **Integration test markers go to `flutter test` stdout, not logcat**:
  `tool/capture_shots.sh` watches the test's output (and runs `adb` with
  stdin from `/dev/null`, or it eats the stream).
- **The pair screen asks for the camera** (QR scanning).
  `tool/capture_shots.sh` grants it right after install, or the system
  prompt covers every frame.
- **App lock on means black screenshots.** "Hide in app switcher" sets
  `FLAG_SECURE`, so `adb screencap` and `tool/capture_shots.sh` capture
  black frames; QA turns it off first. Whole-app tests go through
  `AppLockGate`; tests can register their own `Biometrics`,
  `ScreenPrivacy` and `LockHasher` before `prepareApp`.
- **`await router.push(…)` hangs an integration test.** It completes only
  when the page is popped. Use `unawaited(router.push(…))`, then wait for
  the page's widgets.
- **Leaving the tab shell and coming straight back breaks a journey.** A
  `router.go` to a route outside the shell (camera controls), then straight
  back to a tab, throws "Duplicate GlobalKey …
  StatefulNavigationShellState" while the old shell page is still leaving.
  Wait about a second first.
- **A journey that passes on the Pixel 8 can miss on an iPhone's height**
  (2026-10-18, the iOS Simulator at 402 × 874 pt): "Try demo" is below the
  fold on Welcome, and `tester.tap` only warns, then the wait times out.
  Tap with `tapOn` (it scrolls first). Scrolling down the live view to its
  controls also unbuilds the video's buttons (talk, sound): check those
  after `scrollToTop`.
- **Live view's back button scrolls away with the page.** Scroll to the
  top before tapping `live.back` (`scrollToTop` in
  `integration_test/support.dart`).
- **A toast action can exist before it is tappable.** Physical-device
  tests wait for `.hitTestable()` on `clip.openTrimmed`; otherwise the tap
  can land above the viewport during the entrance animation.
- **After typing in a sheet over the cameras list, an integration test's
  touches on the list do nothing** (2026-10-14, emulator, Phone only): the
  hit test lands on the tile and `onLongPress` called directly opens its
  sheet, but `tester.tap`, a held `startGesture` and a fresh pointer id all
  fail, while real touches (`adb shell input`) work. Touch the list before
  entering text, and do the typing on root routes (the camera's settings
  page), as `integration_test/organize_phone_only_test.dart` does.
- **Pump between taps that edit one draft** (2026-10-17): the access
  editor and the camera-condition sheet build their callbacks from the
  draft they last built, so two taps without a `pump()` between them make
  the second overwrite the first, and a Done button tapped before its
  rebuild is still the disabled one. Journeys pump after each tap
  (`share_device_test.dart`, `smart_linking_test.dart`).
- **A `Slider`'s semantics are on its leaf render object** (integration
  tests): `tester.getSemantics(find.byType(Slider))` walks up to a parent
  node without the increase action. Take the `LeafRenderObjectWidget` under
  it, then `performAction(increase)`: one step, saved like a finger's
  release (`camera_settings_real_test.dart`).
- **A painter's semantics nodes aren't widgets** (2026-10-17, History →
  Day): `find.bySemanticsLabel` finds nothing in a `CustomPainter`'s
  `semanticsBuilder`. Use `find.semantics.byLabel` (with `findsOne`) and
  `tester.semantics.tap`, after `tester.ensureSemantics()`.
- **Android 16 ignores an app's orientation on screens 600 wide or more**
  (2026-10-26, the Pixel Tablet and foldable emulators):
  `SystemChrome.setPreferredOrientations` does nothing there, so the
  adaptive journey runs `SHOT_ORIENTATIONS=as_is` and the device is turned
  from outside: `adb shell settings put system accelerometer_rotation 0`,
  then `user_rotation 0` or `1` (and `font_scale 2.0` for 2× text). Folding
  an emulated foldable: `adb -s <serial> emu fold` / `emu unfold`.
- **Android's "Viewing full screen" prompt takes the taps** the first time
  an app hides the system bars: `adb shell settings put secure
  immersive_mode_confirmations confirmed` before a journey with full screen.
- **`tapOn` scrolls the page to its target**: on live view the top bar
  (Back, Close) can leave the viewport and its sliver isn't built, so a
  later `find.byKey('live.back')` finds nothing. Jump the page's
  `Scrollable` back to 0 first (`adaptive_shots_test.dart`).

## Traps: the iOS Simulator and iPhones

- **A stuck system alert can cover every iOS Simulator screenshot.** On
  2026-10-11 a QA simulator showed "Allow Camstead to access your camera?"
  over every shot (gray behind it), even in journeys that never open the
  camera, and `simctl privacy … grant` didn't clear it. The journeys still
  passed, because taps reach Flutter under the alert. `xcrun simctl shutdown`
  then `boot` cleared it. Look at the screenshots before trusting an iOS run.
- **The iOS Simulator stays landscape after fullscreen**: forcing landscape
  also turns the simulated device, and iOS follows it once the lock lifts (a
  phone held upright turns back). Journeys hold portrait after fullscreen. Run
  journeys on a dedicated simulator: another app's prompts on a shared one
  cover the screen.
- **Physical iPhones must be on USB for `flutter test`** ("Cannot start app on
  wirelessly tethered iOS device": it turns port publishing off). On Wi-Fi
  only, use `flutter drive --driver=test_driver/integration_test.dart
  --target=<test> --publish-port` with the phone unlocked; Xcode attaches the
  debugger, which is slow.
- **`flutter test` on a simulator can run a stale app and pass.** After a
  device build, "Build succeeded but the expected app at
  build/ios/iphoneos/Runner.app not found" was printed, then the old
  `build/ios/iphonesimulator/Runner.app` was launched with another journey
  inside, and the run "passed". Delete `build/ios` when this shows up.
  `live_qa.sh` fails a run that printed no result lines.
- **Real-camera journeys on the iOS Simulator** (2026-10-17,
  `docs/qa/2026-10-17-ios-sim`): `capture_shots.sh` grants Photos (add only)
  as well, so Download needs no prompt; the Simulator's Photos are files in
  `…/CoreSimulator/Devices/<udid>/data/Media/DCIM/`, which the QA script
  counts before and after. The Simulator shows no Local Network prompt, so no
  warm-up is needed (the iPhone needs one).
- iOS push QA: `app/agent-notes/connection-and-push.md` "Traps: push and
  notifications"; a MacBook's lid and live view: root `agent-notes/qa.md`
  "Traps: the Mac and the iOS Simulator".
- **An iPad app that supports multitasking can't turn itself**: iPadOS ignores
  `setPreferredOrientations` unless `UIRequiresFullScreen` is set. The
  adaptive journey's landscape iPad shots set it in the Mac's QA copy only
  (`PlistBuddy`), never in the repo: it would turn Split View off. Turning the
  Simulator or entering Split View from SSH needs UI scripting, and
  `osascript` over SSH hangs on a Mac (no Automation permission): only a
  person at the Mac can do those.

## Traps: emulators, logs and /tmp

- **A `/tmp` on tmpfs fills up** (emulators, several runs at once). Flutter
  and Gradle fail with "No space left on device"; run them with
  `TMPDIR=$PWD/build/tmp`.
- **Store builds log too:** `Log.i/w/e` print in every build since 2026-10-13,
  `Log.d` only in debug ones. Read a phone's with `adb logcat -s flutter`; the
  phone hub's own log is `files/phone-hub.log` in the app's data (`run-as
  com.mycamstead.app`).
- **Hearing what the emulator plays, without speakers** (2026-10-18,
  `docs/qa/2026-10-18-g711/device_qa.sh`): `-no-window` runs the headless
  qemu, which has no PulseAudio ("Could not init `pa' audio driver"); its gRPC
  `streamAudio` thins to about 12 samples a packet when the machine is busy.
  What works: a PulseAudio server of our own with only a null sink (its own
  socket, `XDG_RUNTIME_DIR`, `autospawn = no`; never the desktop's, whose
  speakers would play it), the windowed emulator with `-qt-hide-window` on
  `QT_QPA_PLATFORM=offscreen`, `-audio pa`, libpulse's store path on
  `LD_LIBRARY_PATH`, and `parec` on the sink's monitor. Under a load of 30+
  the emulator still loses its sound for whole spans (System UI stops
  answering): read silence as that.
- Emulator geofences: `app/agent-notes/connection-and-push.md` "Traps:
  presence and geofences"; the network on an emulator:
  `app/agent-notes/phone-hub.md` "Traps: the phone's network"; a 32-bit phone:
  `app/agent-notes/builds-and-release.md` "Traps: the hub library".
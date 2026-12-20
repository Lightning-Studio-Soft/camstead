# Reaching the hub, presence and alerts
Read before working on how the app reaches a hub (home addresses, the helper, the remote session, the socket), Wi-Fi presence and geofences for Home & Away, or alerts and push (UnifiedPush, FCM, iOS notifications). QA scripts: root `agent-notes/qa.md` "Remote access, push and alerts".

## The helper and remote access

- The helper (rendezvous) comes from the hub: `GET /v1/hub` names it
  (`helperUrl`, the hub's `--cloud-url`), along with its VPN addresses, and
  the app keeps both per hub (ADR 0013).
- `RENDEZVOUS_URL` is only a default for hubs that name none (e.g.
  `http://10.0.2.2:8787` on the emulator). Without either, the app is home
  network and VPN only.
- TURN credentials come from the hub (`GET /v1/ice`) and are cached in secure
  storage. No account is needed.
- Never replay a mutation after a lost response: `app/AGENTS.md` "Patterns",
  Network.

## Alerts: UnifiedPush and FCM

- Android alerts: with a UnifiedPush distributor installed (ntfy…), the
  app registers with it and the hub sends Web Push straight there. No
  Google, no relay.
- Otherwise FCM, which is opt-in at build time: `ENABLE_PUSH=true`. Put
  the private project config in `android/app/google-services.json`
  (gitignored). Only push-enabled builds apply the Google Services
  plugin/project resources; ordinary builds still work without Firebase
  configuration.
- After pairing, push builds register an X25519 key/token with every paired hub, and retry registration after
  network failures or token rotation. Foreground and background messages
  decrypt locally and taps open the event.
- **Nothing asks for notification permission at start** (2026-12-04). The app says why first: the setup guide's alerts sheet,
  the home's "Turn on" and Settings → Alerts all open
  `showAlertsSheet` (onboarding), which asks through `AlertPermission`
  (`PushService.askPermission` where push runs), switches to Away only
  when no camera alerts at Home (a doorbell does), and
  sends a test alert (`POST /v1/devices/current/push/test`, phones only:
  a computer's alerts come over its socket). Tests: `FakeAlertPermission`.
- **An alert that starts the closed app shows its page first**
  (`core/push/alert_launch.dart`): `AlertLaunch.ask` reads which alert it was
  before Firebase is up, and `openFromLaunch` keeps the launch screen until
  the page is built, 1.5 s at most, never when the app is locked. The plugins
  report the same tap later; `PushService.tapped` (iOS) and
  `PushDelivery.initialize` (Android) drop it. On iOS 27 a
  button (Answer) is not in the scene's `notificationResponse`, a plain tap
  is: `AppDelegate` passes buttons on. One may come after Dart first asks, so
  Swift keeps it and Dart asks three times: at the start, before drawing, and
  a last time in `PushService.listenForTaps` (Firebase drops what it reports
  before that). `docs/qa/2026-12-15-answer-flash/`.
- **An alert's picture on the page its tap opens** (ADR 0023, 2026-12-20):
  `PushDelivery.payloadOf` puts `picture` (and `cameraName`) in the tap payload
  of every event, `openAlert` fetches it with `alertPicture`
  (`core/push/alert_picture.dart`, `PictureFetcher.tapWaits`: first try at
  once) and hands it to `RingPictures` (a ring's camera page) or
  `EventThumbs.preview` (an event's page; `EventDetailCubit` shows it, the
  hub's snapshot replaces it, never the other way round). Memory only, a few
  at a time; `HubSessions.forget` drops a hub's (`EventThumbs.clearHub`). A
  second tap whose fetch failed keeps what the first brought. QA times a tap
  by `[live] alert picture in N ms` and `[event] first picture in N ms, from
  the alert|hub` (from the page's build).
- The server credential stays in `cloud/private/`, never the app.
- iOS: the NotificationService extension and `ENABLE_PUSH` with the
  `FIREBASE_*` ids (`app/agent-notes/builds-and-release.md` "App icon and
  signing"; contracts/push.md → iOS).

## What alerts this phone

- Settings → Alerts (`features/alerts`, `AlertsPaths`): what would alert
  right now, then a card per camera. A camera's page is one `CsTickGrid`
  (its kinds, a Home and an Away column), Snooze and "Use on all cameras".
  Ways in: the bell in live view, the camera's settings, the Cameras tab's
  What's on, an event's "Alert settings", an alert's button, iOS Settings.
- The rules live in `core/alerts/camera_alerts.dart`, over
  `NotificationSettings`. The rows come from the kinds the hub lists for
  the camera (its own detections and what the hub's AI looks for), never
  from `capabilities.detections`.
- **A save names only the cameras it changed** (`AlertsCubit`): the hub
  keeps the others, so a page opened before a snooze doesn't undo it.
  `quietHours` and `pictures` go with every save: the hub replaces both.
- An older hub answers without `cameras` (`perMode` false): the same page
  reads and writes its four lists. Home is all of Away's kinds or rings
  alone, a mute for every camera is split into each camera's own on the
  first tick, and there is no snooze. Tests: `FakeHubRepository.legacyAlerts`.
- Phone only: the Away column alone, no snooze.
- The Cameras tab's Home and Away cards say what this phone picked for that
  mode ("Front Door only", "3 cameras": `CamerasState.alertsIn`), snoozed or
  not; "Alerts off" and "Alerts on" with an older hub or before the answer.
  A save anywhere in the app reaches them as `AlertsChanged` (the hub sends
  no message for it); a snooze from a notification, at the next refresh.

### The buttons under an alert

`core/push/alert_actions.dart` (`EventAlerts`): "Snooze 1 hour" and "Alert
settings". A ring keeps Answer and Dismiss.

- **Snooze doesn't open the app.** Android: `alertActionInBackground`, in
  the plugin's background engine. iOS: `ios/Runner/AlertActions.swift` asks
  the running app over `camstead/alert_actions`, or with the app closed runs
  `alertActionsHeadless` in an engine without a screen (25 s at most, iOS
  gives about 30). `AlertSnoozer` reaches the hub like the app does (home,
  VPN, then a remote session) and a notification says until when, or that it
  didn't work. A tap on it opens the camera's alerts.
- No Snooze where the hub is inside this phone (`EventAlerts.snoozes`: a
  loopback address). iOS learns it from the share's `noSnooze`, and the
  extension picks `camstead.event` or `camstead.event.settings`.
- iOS Settings → Notifications → Camstead has a link into the app
  (`providesAppNotificationSettings`, asked with the permission and again
  silently at start when it's missing): `AppDelegate` →
  `PushService.openAlertSettings`.
- Computers' alerts have no buttons.
- Tests: `test/core/push/alert_actions_test.dart`, `tool/test_push_extension.sh`.

## The ring sound (ADR 0119)

- Each phone picks the sound its doorbell rings play: Settings →
  Alerts → "Ring sound" (`RingSoundRow`, shown on phones when the
  hub has a doorbell). `RingSounds` (`lib/core/push/ring_sound.dart`)
  keeps it in secure storage (`push.ringSound`), so background deliveries
  read it.
- The phone makes the file (`camstead/ring_sound`): iOS
  `ios/Runner/RingSound.swift` (CAF in `Library/Sounds`), Android
  `com.mycamstead.app.ring` (WAV in `files/ring_sounds`, served by
  `RingSoundProvider`). First 29 s, 16-bit PCM; refused when nothing
  decodes.
- iOS: the share's `ringSound` (`PushShare`), set as the ring's
  `UNNotificationSound` by the extension. Android: a channel per sound
  (`doorbell.<id>`), the old one deleted on a change; Default stays
  `doorbell`.
- Tests: `test/core/push/ring_sound_test.dart`, the cubit in
  `test/features/settings/ring_sound_test.dart`, Kotlin
  `src/test/…/RingPcmTest.kt` (`./gradlew :app:testDebugUnitTest`), Swift
  `tool/test_ring_sound.sh` on a Mac, and on a device
  `integration_test/ring_sound_test.dart`
  (`docs/qa/2026-12-05-v1/ring-sound/android.sh` on the emulator).

## Alerts on a computer

ADR 0109: no push on macOS, Windows or Linux. While the app runs,
`SocketAlerts` (`lib/core/push/socket_alerts.dart`, started in
`prepareApp` when `PlatformCaps.socketAlerts`) follows the active hub's
live updates and shows, as local notifications (`DesktopAlertSink`,
flutter_local_notifications):
- an `EventArrived` or `RingArrived` whose `notify` is true: the hub
  decides it per device with the rule pushes use (`Grant::alert`:
  contracts/hub-api.md → `notify`), so mutes, quiet hours, Away mode and
  the cameras a device sees are never redone in the app;
- a `PairRequestArrived` (owners and admins only get it).

A tap goes through `openAlert` (bootstrap.dart, shared with push). Only
the active hub is followed; a Mac asks permission only from the alerts
sheet (above), never on its own. The demo hub marks `notify` as a hub would
(Away, a ring). Tests: `RecordingAlertSink`.

## Traps: connecting to the hub

- **Reads screens open often go through `_read` (ADR 0120), others not.** A
  new read that a screen shows on open goes through `_read` unless its answer
  can carry a secret (`HubReadCache.refuses`); a cubit that only shows it
  mixes in `ReloadsKeptReads`. Don't await an uncached read before emitting
  the kept ones (Settings → Hub's pair requests held the whole screen until
  the 8 s timeouts). Tests that build `RealHubRepository` without `cache:`
  get the old behaviour (no cache, no 5 s give-up, LAN first).
- **A session through the helper can be dead and look online** (ADR 0125):
  the hub ends it 10 s after the phone sleeps. Nothing may use `_remote`
  directly: go through `_remoteConnection()`, which waits for a check under
  way (`_checkRemote`: one tiny read beside a new session, the first up is
  kept). Its trigger is `NetworkWatch.returns`, at once; `changes` comes
  700 ms later, after the live view has already asked.
- **Put the app really to sleep to test a tap away from home** (ADR 0125):
  `kill -STOP` on its process, as `ASLEEP` in `docs/qa/2026-12-17-doorbell/
  time_ring.py` does. `am freeze` lets it run again within seconds, with
  `--sticky` too, and then everything looks fast. A try begun before the
  sleep or in the background (Android cuts the network there) is lost when
  it wakes, so whoever waits starts one of their own.
- **The session is the repository's, not the socket's.** `HubSocket` gets a
  `_RemoteLink` whose `close()` does nothing: closing the session there cut
  off a live request in flight. Going home is `_takeHome` / `_leaveRemote`
  (it closes once idle). An opening that ends after home answered doesn't
  take the route back (`_homeEpoch`).
- **`hurry()` races home and the helper**; `helperAfter` is home's head start
  (none for an alert, `homeHeadStart` for a launch or return). Reads go home
  at once meanwhile, actions wait. After a race use `_address`, not one read
  before it (the race may have found the VPN).
- **`nudge()` away from home must not drop the working session.** It runs
  each time the camera grid comes back. It used to restart the socket,
  which closed the remote session and stalled every request (a PTZ stop
  too) for about a second. Now it probes the home addresses and switches
  only when one answers.
- **Stop/start can overlap a pending socket open.** `HubSocket` generations
  discard connections from before a stop (including a foreground LAN
  retry).
- **The demo hub connects once.** `FakeHubRepository.connect()` emits
  `LinkChanged(online)` only the first time (demo mode already called it).
  To simulate the link coming back (e.g. for `PresenceReporter`), use
  `hub.push(const LinkChanged(HubLink.online))`.

## Traps: presence and geofences

- **Presence has two sources.** Wi-Fi presence (Home when the hub answers
  on the LAN, Away through the rendezvous) only while the app runs; a phone
  at home on cellular reads as away. The geofence (opt-in, drawn at home)
  fires with the app closed, in native_geofence's own background engine:
  it reads `HomeFence` from prefs and the token and Ed25519 seed from
  secure storage, never the drift database.
- **Emulator geofences need setup.** Turn on Google Location Accuracy
  (`am start -a com.google.android.gms.location.settings.LOCATION_ACCURACY`,
  then the switch), or Play services refuses geofences with error 1000.
  Feed positions with `adb emu geo fix <lon> <lat>` every few seconds; see
  `docs/qa/2026-10-08-home-away/geofence_qa.sh`.

## Traps: push and notifications

- **X25519 ignores the low 3 bits of a key's first byte** (clamping), so a
  "wrong key" test that flips bit 0 of the seed still decrypts. Flip
  another byte. `package:cryptography` also hands back the clamped bytes
  from `extractPrivateKeyBytes()`: share the stored seed instead
  (`PushCipher.seed`).
- **UnifiedPush needs a distributor that has been opened.** A fresh or
  force-stopped ntfy (`dumpsys package io.heckel.ntfy` → `stopped=true`)
  never receives the REGISTER broadcast, so no endpoint ever arrives and
  nothing is logged. Open it once (and grant its notifications).
- **UnifiedPush's connector brings Tink for the JVM**, which duplicates
  `tink-android` from flutter_secure_storage (`checkDebugDuplicateClasses`).
  `android/app/build.gradle.kts` excludes `com.google.crypto.tink:tink`.
- **A notification action that doesn't open the app needs two things**
  (flutter_local_notifications on Android):
  - its `ActionBroadcastReceiver` declared in our `AndroidManifest.xml`
    (the plugin's manifest doesn't). Without it, a ring's Dismiss in the
    shade did nothing at all (2026-10-12 doorbell QA);
  - a background handler (`onDidReceiveBackgroundNotificationResponse`).
    Without one, the receiver starts a whole Flutter engine with nothing
    to run, and keeps it. `alertActionInBackground` is ours.
- **A button's engine must listen for UnifiedPush too** (Android QA
  2026-12-13). The engine `alertActionInBackground` runs in registers every
  plugin, so the process has a UnifiedPush `Plugin`, and the plugin's
  service only starts its own `--unifiedpush-bg` engine when it has none
  (`Plugin.count == 0`). Later messages go into the plugin's shared flow
  and nobody collects them: every alert is dropped, with `onMessage` in
  logcat and nothing after, until the process dies.
  `listenForUnifiedPushHere` (first thing in `alertActionInBackground`)
  is the fix; another background entry point that stays alive needs the
  same.
- **One tap on an alert is told twice when it starts the app** (2026-12-20).
  - Android, the process gone but its task kept: the alert comes in
    `onNewIntent`. flutter_local_notifications makes it the activity's intent
    (so `getNotificationAppLaunchDetails` names it) and also sends
    `didReceiveNotificationResponse`, which the engine keeps until
    `initialize` listens. `PushDelivery.initialize(launch:)` drops that one.
    Never read the launch details after `AlertLaunch.ask`: a tap while the app
    runs is in them too, so each new try at push setup opened it again.
  - iOS: the scene and the notification delegate both call
    `AlertActions.launched`, so the last ask can give the launch's alert
    again. `PushService.listenForTaps` drops it.
- **Android gives a remade activity its task's first intent** (2026-12-20):
  the pairing link or the alert that first opened the app, days later, when an
  alert, a link or the app's icon starts it after its process ended. Only a
  start from Recents is marked (`FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY`), the
  one mark app_links and flutter_local_notifications look at.
  `MainActivity.onCreate` replaces the intent when there is saved state,
  before the plugins read it; what starts the app now comes in `onNewIntent`.
  Don't refuse a link for being the last one: the same QR code scanned again
  must work. iOS has no such replay: a link comes only from the scene's
  `urlContexts` for that open. Check on an emulator:
  `docs/qa/2026-12-17-doorbell/cold_tap.py`.
- **An alert's picture arrives after the alert** (ADR 0019). Showing the
  same id again after the person dismissed it brings it back, ringing:
  `PushDelivery` checks the alert is still active first.
- **On iOS, flutter_local_notifications only registers the categories** (a
  ring's, an alert's; `initialize` with every `request…Permission` false: it
  asks for nothing). `AppDelegate` is the notification delegate, set before
  launch ends because a button can start the app with no screen and no
  plugin yet. It keeps Snooze and what a snooze said, and passes the rest to
  the plugins: Firebase's tap or Answer arrives as `onMessageOpenedApp` with
  `RemoteMessage.actionIdentifier`; `PushOpen.parse` turns payload and
  action into what opens (Dismiss: nothing).
- **An engine without the app has no locale data**: `DateFormat` throws
  until `initializeDateFormatting` ran (a widget app gets it from its
  localizations). `snoozeFromAlert` calls it.
- **Don't run a second engine beside the running app on iOS**: registering
  the plugins again points Firebase's channel at the new engine, and taps
  stop reaching the app. `AlertActions` only starts one with no app.
- **Opening the shade stops a ring's sound** (Android clears an alerting
  notification's sound when the panel opens): `RingtonePlayer: stopAsync`
  right after `cmd statusbar expand-notifications` is that, not the app.
- **iOS can't decode Ogg Vorbis** (iOS 27 Simulator, 2026-12-05): a picked
  `.ogg` is refused there ("Can't play this file"); Android plays it.
- **iOS push QA needs system UI and real APNs** (2026-10-11,
  `docs/qa/2026-10-11-ios-push`):
  - A Flutter test can't tap iOS's "Allow notifications" prompt without idb or applesimutils. A small UI test with no app of its
    own (`allow/` there) taps it, and the alert later. `flutter test`
    uninstalls the app at the end, so the prompt comes back on every run.
  - `xcrun simctl push` never runs the notification extension: it delivers
    straight to Notification Center and shows the generic "Camstead". Use
    real APNs (FCM, or `apns_send.swift` with the APNs key).
  - FCM's "Invalid APNs credential" (`THIRD_PARTY_AUTH_ERROR`) is
    Firebase's APNs key setting, not the app: check the key with Apple
    directly (`BadDeviceToken` means it's accepted) before suspecting the
    code.

# Code layout
Read before looking for where something lives in `lib/`, `test/` or `integration_test/`, or adding a feature, a screen or a core service.

## Top level and core/

- `lib/main.dart` → `bootstrap(Env.fromDefines())`; `bootstrap.dart`: `prepareApp()`.
- `lib/app.dart`: `MaterialApp.router` in `BlocBuilder<ThemeCubit>`, toast
  host, text-size and reduce-motion MediaQuery overrides.
- `lib/app/{router,modules}.dart`: the only place routes and feature
  modules are assembled.
- `lib/core/`:
  - `api/`: HubClient (dio, pinned cert, `Result<T>`), HubSocket (WS +
    backoff), cert_pinning.dart, api_errors.dart, dto/hub_dto.dart (every
    contract type).
  - `remote/`: SignedEnvelope (pinned Ed25519), RemoteSession (rendezvous +
    WebRTC), RendezvousMemory (where each helper's rendezvous was last),
    ApiTunnel (bounded multipart responses + updates),
    RemoteAdapter (same typed API client over the data channel).
  - `push/`: PushCipher (separate X25519 key, bounded/fresh payloads),
    PushService (registration/retry/token rotation), PushDelivery
    (foreground/background native notifications; paired hubs only),
    alert_actions (the buttons under an alert).
  - `alerts/`: camera_alerts (what alerts for each camera, Home and Away,
    on new and older hubs; snooze lengths), used by `features/alerts` and
    the Cameras tab ("What alerts this phone" in connection-and-push.md).
  - `presence/`: PresenceReporter (Wi-Fi presence for automatic Home/Away:
    Home when the open hub answers on the LAN, Away through the rendezvous;
    opt-in per hub).
  - `hub/`: HubRepository (interface) · RealHubRepository (HTTPS+WS) ·
    FakeHubRepository + DemoHub (demo mode, tests) · HubSessions (active
    hub, demo flag; router gate) · HubStore (drift + secrets) ·
    DeviceIdentity (Ed25519) · hub_probe (all addresses in parallel) ·
    EventThumbs. The hub inside the app: `phone_hub.dart`,
    `phone_hub_key.dart`, `hub_library.dart` (`app/agent-notes/phone-hub.md`).
  - `db/`: drift: paired_hubs, cached_cameras (`AppDatabase.memory()` for
    tests).
  - `theme/`: ThemeSpec, contrast_math (pure Dart, shared with the tool),
    contrast (fixer, accent), CsTokens, motion (CsMotion, SpringCurve,
    CsSprings, CsSpace), ThemeEngine, Appearance, ThemeCubit,
    builtin_palettes (generated).
  - `design/`: Cs* components, cs_icons.dart (vendored Phosphor), gallery/.
  - `links/`: SiteLinks (privacy, terms, support on mycamstead.com),
    Links.open.
  - `network/` (the phone's network, ADR 0048), `gallery/` (GallerySaver,
    Download to Photos).
  - `platform/` (PlatformCaps, system settings), `desktop/` (the window,
    the Mac's menu bar, the keyring page; "Desktop: platforms and
    windows").
  - `router/ dev/ di/ env/ errors/ haptics/ storage/ clock/ logging/
    legal/ i18n/ share/ app_info/ widgets/`.
- `lib/features/<f>/{<f>_module,<f>_routes,data,domain,presentation/{cubit,screens,widgets}}`:
  one folder a feature (the "Features: …" sections below).
- `lib/l10n/fragments/<feature>_en.arb`: merged by `tool/merge_arb.dart`
  into `app_en.arb`.
- `assets/themes/` (generated), `assets/demo/` (generated), `assets/fonts/`
  (OFL + Phosphor MIT). The root `.gitignore` ignores `*.mp4`:
  `app/.gitignore` re-includes `assets/demo/*.mp4` (the demo clips). New
  video assets need the same.
- `test/` mirrors lib; goldens in `test/goldens/goldens/linux` (committed).
- `integration_test/`: on-device journeys; `support.dart` prints
  `CAMSTEAD_SHOT` markers.

## Features: pairing, cameras, live, history and settings

Each is a folder in `lib/features/` ("Top level and core/").

- **pairing** (welcome, scan/paste, pair; access requests, ADR 0107:
  `PairingRepository` implements `PairFlow`: `start` asks with `requests: 1`
  and its own token's hash, `pair` pairs at once only (Phone only, invites,
  journeys); `PendingPair` kept in the SecretStore (`pairing.pending`);
  PairingCubit's `waiting` stage polls (long poll at home, `remotePairStatus`
  away, 10 s apart); `PendingPairWatcher` checks once a minute while the
  screen is closed and opens the pair screen at launch with no hub).
  Test fake: `test/features/pairing/pair_flow_fake.dart`.
- **hub_setup** (ADR 0103, contracts/homes.md §8): Set up a hub
  (`/hub-setup`, open with no hub like Welcome; `?away=1` from Phone only
  away from home, where this phone isn't offered), On a computer
  (`/hub-setup/computer`: `SiteLinks.hub`, Email me, Copy, Share).
  HubSetupCubit: signed in, `HubSetupMail` (CloudHubSetupMail over
  `CloudApi`) asks the cloud to mail the account's own address; signed out,
  `409 no_email` or `404`, a `mailto:` draft (`HubSetupMessage.mailto`),
  the share sheet when no mail app opens. `HubSetupAccount` says who is
  signed in (journeys register their own). Entry points: Welcome's Hub
  setup, Cameras' away card, live view's Out of reach, the needs-a-hub
  sheet's "A computer at home".
- **cameras** (grid, Home/Away, add camera; an NVR's or Home Hub's channel
  picker on `choose_channel`; Other camera, ADR 0052: the hub's brands, a
  brand's lines and its form in widgets/brand_steps.dart, AddCameraCubit's
  `brands`/`lines`/`preset` steps, catalog_dto.dart, Paste link with
  splitLink (domain/stream_link.dart); the demo hub's catalog is
  core/hub/demo_catalog.dart, written by tool/demo_catalog.sh; the brand
  list's Popular section and the "Get it ready" sheet a brand opens first,
  widgets/brand_ready.dart, from the catalog's `popular` and `ready`).
- **live** (camera view: WebRTC, HD swap, PTZ, snapshot, siren; the live
  grid, ADR 0047: Cameras → Live grid, `/live-grid`, LiveGridCubit with one
  video-only sub-stream session per tile, two starting at a time, one away;
  LiveTile states; the pick per hub in LiveGridStore; paused off screen;
  the metered relay's "Play all").
- **history** (History tab: clips + video-less events, All · Saved,
  storage; clip player: save, rename, trim, share, delete).
- **events** (event detail, EventTile).
- **settings** (appearance, themes, hub + Activity log, Home & Away:
  presence, geofence + schedule rules, Clip storage: hub / NAS folder / S3
  bucket, cameras, about).
- **recordings** (a camera's SD card: days, 24 h DayTimeline, list, player;
  live video pauses meanwhile).
- **lock** (app lock: PIN, pattern, biometrics; AppLockGate over the
  router).
- **doorbell** (ADR 0023: RingCubit follows the active hub's `ring`
  updates; RingHost puts the ring sheet over every route, under App lock
  and the toasts; Answer opens `AppRoutes.camera(id, answer: true)`, and
  live view starts talk with the first frame once unlocked).

## Features: sharing, permissions and automations

Each is a folder in `lib/features/` ("Top level and core/").

- **sharing** (access requests, ADR 0107: Settings → Hub → Requests,
  `SharingPaths.requests`, PairRequestsCubit following `PairRequestArrived`
  and `PairRequestClosed`, the approve sheet `PairApproveForm` over the
  invite's AccessEditor; People's Requests row from HubSettingsCubit's
  `requests`; the `pairRequest` notice opens the list, `OpenPairRequests`;
  people: role, cameras, guest hours, make owner; invites
  with a QR; camera groups; ADR 0009).
- **automations and timelapse** (ADR 0038, 0039; contracts/hub-api.md →
  Automations, Time lapse): Settings → Automations (owners, admins;
  AutomationsCubit: each rule's switch saved at once, its last run; Add →
  templates) and the "When / If / Then" builder (AutomationEditCubit:
  edits wait for Save, Test saves first and shows each step's outcome, the
  siren step is marked loud and tests skip it, webhook secrets are
  write-only); Camera settings → Time lapse (TimelapseCubit: Start / Stop,
  interval, span, rate, stream, daily start; each change saved at once).
  History labels a `timelapse` clip; an `automation` notice is titled with
  the rule's name. Phone only says both run only while the app is open.
  Demo data: core/hub/demo_automations.dart.
- **share device and automations v2** (2026-10-17, ADR 0042): sharing's
  AccessDraft carries `DevicePermissions` (AccessEditor's Can see: Live
  view, History; guest access 24 hours / a week / a date); People rows say
  Live only / History only and Watching now; the phone's own permissions
  come from `/v1/devices/current` and `access` messages
  (`HubRepository.permissions`): live view and History show they're off.
  The builder's combined triggers (Any of / All of, Within, In order;
  trigger_sheets.dart) and camera conditions; camera_rules (Camera
  settings → Camera's own rules, CameraRulesCubit: a switch pending until
  the hub answers, a failure reloads, owners switch, admins read).
- **per-camera permissions** (2026-10-18, ADR 0046): AccessDraft's
  `cameraPermissions` (a camera's own over the default; one equal to the
  default isn't kept; `cameraPermissionsIn` sends only the cameras picked),
  AccessEditor's By camera (CameraAccessRow: Live and History chips,
  CsRow's `below` slot), `accessLabel` ("By camera"); the phone's own come
  with its permissions (`HubRepository.cameraPermissions`,
  `CameraAccess.permissionsOn`, `historyAnywhere`): live view per camera,
  History's "No history from …" line, the camera page's "No history from
  this camera". PersonCubit sends `cameraPermissions` whenever the default
  changes while a camera has its own (the default alone is for every
  camera). Demo: Mum's iPad, history only on Backyard.

## Features: account, plans, homes and cloud recording

Each is a folder in `lib/features/` ("Top level and core/").

- **account** (the optional Camstead account: Apple, Google, email code;
  phones; sign out; delete. CloudAccountRepository + AccountTokens over the
  cloud's auth API, contracts/accounts.md; AccountCloud is the signed-in
  Dio, shared with plans. On a computer Apple and Google go through
  `data/browser_sign_in.dart`, the cloud's page and a loopback listener:
  `account-and-cloud.md` "Signing in on a computer").
- **plans** (ADR 0016, contracts/purchases.md: Settings → Plus, the "Get
  more" sheet from live view and Settings → Hub, the Plan rows.
  PlanPurchases is the store behind an interface, for any product id
  (recording tiers too): StorePlanPurchases over in_app_purchase; PlansCubit,
  started at launch on phones, sends every store purchase to the cloud and
  finishes it only once the cloud has it; it never grants anything itself.
  Computers buy through Stripe Checkout in the browser instead:
  StripePlanPurchases, a BrowserCheckout; `account-and-cloud.md` "Stripe
  Checkout on a computer").
- **homes** (contracts/homes.md: the account's homes and Rejoin from the
  home network (Welcome → Sign in, Settings → Account), linking a hub
  (Settings → Hub → Account), "Belongs to another home" in Add camera (Ask
  owner, Take over after a reset), join requests, encrypted Backup with the
  account's recovery code and Restore on a fresh hub, Alert history,
  settings sync. CloudHomesRepository over `CloudApi` (the account's dio,
  shared with the account feature), RejoinRepository, HubAccountSync (each
  hub hears whose phone this is, so anyone of the home can rejoin, ADR
  0126), FirstSignInScreen (the first run's "Want to sign in?"),
  AskHomeCubit and AskHomeSection (asking the owner of a home on this Wi-Fi
  to join, ADR 0127; `core/hub/nearby_hubs.dart` finds it),
  RecoveryCodes,
  homes_crypto.dart; PlusGate is the one seam for "Needs Plus").
- **cloud_recording** (ADR 0029, contracts/recording.md: Settings → Cloud
  recording (owner, with `CLOUD_URL`): the overview, the plan builder
  (streams, events/24/7/schedule, retention; the live price from the hub's
  measured usage, `recordingQuote`, the same vectors as the cloud's), the
  schedule sheet, cloud clips (days, list, player through the hub).
  CloudRecordingRepository over `CloudApi`; tiers are bought through
  PlansRecordingPurchases → PlansCubit like every plan; demo mode uses
  DemoRecording (FakeRecordingCloud + FakeRecordingPurchases); Your key,
  ADR 0035, Phone only: ClipKeysCubit, the keyring per account in
  ClipKeyStore (the keychain, as its key file), its copy in the cloud
  sealed with the recovery code's key (ClipKeysSeal), and PhoneHubKeys,
  which gives the hub inside the app the keys whenever it starts).

## Features: camera settings

Each is a folder in `lib/features/` ("Top level and core/"). Its rules and
traps: `app/agent-notes/cameras-and-settings.md`.

- **email and ftp** (ADR 0037, contracts/hub-api.md: Camera settings →
  Email alerts, the camera's own (CameraEmailCubit) or, for a camera that
  can't mail, the hub's for it (HubEmailCubit, HubCameraEmailView); Camera
  settings → FTP upload (CameraFtpCubit: only a notice while cloud
  recording holds it); Settings → Email (HubEmailView); the week editor
  (WeekEditorCubit, tap or drag hours, Monday first over the camera's
  Sunday-first week). Changes wait for Save, the test checks what's saved,
  a failed save reloads and keeps the edits; the plan builder asks before
  replacing the owner's FTP (PlanBuilderState.ownFtp)).
- **detection** (contracts/hub-api.md: Camera settings → Detection and
  Privacy masks. DetectionCubit shows a write as pending until the camera
  answers and reloads after a failed one; the zone editor (ZoneEditorCubit,
  cells painted with an EagerPan) and the masks editor (PrivacyMasksCubit:
  add, move, resize by corners) draw over the latest picture, taken again
  after a save (`pictureAfterSave`: 2.5 s, then 4 s more; the hub keeps a
  snapshot 2 s); admins read, only the owner writes. "Tune this camera",
  the guide over them (ADR 0123): cameras-and-settings.md).
- **hub_recording** (ADR 0036, contracts/hub-api.md → Recording to the hub:
  Camera settings → Recording → "Record to the hub" (owners, admins;
  "Record to this phone" in Phone only, which says it records only while
  the app is open): HubRecordingCubit saves each change at once; the cloud
  plans' ScheduleSheet for schedules; Standard only on a single-stream
  camera. History → Day: TimelineCubit asks the hub for hub+cloud, then the
  card on its own (one that doesn't answer is read again after
  `cardRetries`, "Card busy, retrying…", then Retry); DayBar draws one lane
  per source (hub solid, card grey, cloud outlined, gaps red). A tap
  reaches the video under it on its row, or the nearest within 24 px
  (`DayBar.hitAt`); that moment, like a drag's, plays the hub's video first
  (segments in TimelinePlayer, the next minute at the end), then cloud,
  then card. Each video is a semantics button (the painter's
  `semanticsBuilder`) and a row in Show list (DayListBody), which play that
  one (`playItem`). Demo data: core/hub/demo_timeline.dart).
- **ptz, siren, light** (contracts/hub-api.md → PTZ presets, guard and
  patrol; Siren settings; Light settings; 2026-10-17): Camera settings →
  Pan and tilt (PtzSettingsCubit: presets renamed and deleted, the guard,
  the patrol's stops, auto tracking through the `tracking` section,
  calibration), → Siren (SirenSettingsCubit; WeekGrid paints a detection's
  168 hours; never a sound), → Floodlight (LightSettingsCubit). Live view:
  PresetStrip under the joystick (PresetsCubit; one tap goes there through
  LiveCubit's PTZ queue, owners and admins save the current view, and Edit
  opens Pan and tilt). Owners and admins change them; what a camera hasn't
  got is left out, and one line says so. Demo data: core/hub/demo_ptz.dart.
- **admin** (2026-10-17, ADR 0041, contracts/hub-api.md → Camera
  administration, Advanced network): Camera settings → Advanced → Users,
  Time, Firmware, Network, Restart and reset (admin_routes.dart). One
  AdminCubit pattern (admin_cubit.dart: load, a write shown busy, a failed
  one reloads and is never repeated) for CameraUsersCubit, CameraTimeCubit
  (the phone's zone from LocalTimeZone), FirmwareCubit (files from
  FirmwareFilePicker, faked in tests), NetworkCubit and RestartCubit;
  SecureCameraCubit for "Secure this camera" on Add camera's done step
  (AddCameraState.factoryLogin; in Phone only it says deleting the app
  means a reset, then "Only this phone knows its password"). Owners
  change, admins read (adminGate locks the rest). Demo data:
  core/hub/demo_admin.dart (the demo accepts a reset camera's factory
  login).
- **camera time from the hub and Reolink's cloud** (2026-10-17, ADR 0043):
  Settings → Hub → Camera time (`/settings/hub/time`, HubTimeScreen,
  HubTimeCubit: the switch, the hub's zone from this phone, each camera's
  state); the camera's Time page shows "Follows your hub's time zone"
  (`CameraTime.follows`) and locks its zone rows; HubZoneSeeder sends the
  owner's phone zone to a hub without one, and the phone's to the hub
  inside the app on every start (never a fallback `UTC`); Network →
  "Reolink cloud connection" (NetworkCubit.setP2p, turning it on asks
  first); "Secure this camera" offers turning it off too (CloudOfferCubit,
  after the password). Strings in `time_p2p_en.arb` (`timeP2p…`).
- **clip sound, exports, the card's week** (ADR 0040, 2026-10-17):
  core/gallery (GallerySaver over `gal`: Download to Photos / the gallery
  next to every Share, asks first, a refusal's toast opens Settings;
  UnavailableGallerySaver on desktop), core/api/download_parts (files over
  48 MiB in 32 MiB `Range` parts, the tunnel frame's `range`), Record to
  the hub → Record audio, live view's "With sound · Up to 30 min" and the
  `recordingStopped` toast, History → Day → Export (ExportCubit: From/To
  within a 24/7 run, at most an hour; preparing, downloading, Download /
  Share; the hub's copy deleted when the sheet closes), the card's week on
  the SD card page (sd_card: SdScheduleCubit over email's week editor,
  SdScheduleWeeks; its own page SdScheduleScreen stays), Recordings →
  Standard / HD. "Download", not "Save": Save already means keep a clip.
- **card, sounds, display** (media and storage, 2026-10-17,
  contracts/hub-api.md → The camera's card, Sounds, the `display` section):
  Camera settings → Recording → SD card, one row and one page (CardPage,
  2026-10-17 polish): the card (CardCubit: state, space, overwrite; Format
  is the owner's, last, and asks twice, a confirm then CsHoldButton, and is
  sent once whatever the answer), the camera's own `recording` section
  (CameraControlsCubit through CameraSettingTile, its overwrite left to the
  card's) and the week (SdScheduleCubit). Read one after another, the card
  first (`loadCardPage`); a card that can't record shows only what it is; a
  camera without a card page shows its recording and week only if its week
  answers; → Controls → Sounds (SoundsCubit: volumes saved when the finger
  lifts, a Home Hub's tunes, chimes; an offline chime is read-only; nothing
  plays, no test button); → Controls → Picture and video (the generic
  `display` section, grouped by display_groups.dart; a new resolution asks
  first). Demo data: core/hub/demo_media.dart.
- **camera_wifi** (2026-10-18, ADR 0045, contracts/hub-api.md → The
  camera's Wi-Fi): Camera settings → Network → Wi-Fi (the Network page's row
  when Camera settings passes `AdminCapabilities` with `wifi`; a row of its
  own in Camera settings for a camera with Wi-Fi and no Network page).
  CameraWifiCubit: the network and signal (SignalBars), Change network
  (WifiNetworkList from a scan, or a typed name; WifiJoinForm checks as the
  hub does, `WifiChange.problem`; a confirm), then `trying` until the hub
  answers and reads every `pollEvery` while the switch is going; Find it on
  a lost camera. The password is passed through, never kept in state.
  Owners switch, admins read. Strings in `camera_wifi_en.arb` (Phone only
  variants: "this phone"). Demo data: core/hub/demo_wifi.dart.

## Features: maker clouds, HomeKit and Matter

Each lives in the cameras feature's Add camera steps (`lib/features/cameras/`)
and live view. The rules for maker clouds: root
`agent-notes/brands.md` "Maker clouds: exceptions to rules 2 and 3".

- **Ring through its cloud** (2026-10-21, ADR 0061, contracts/hub-api.md →
  `cloudVideo`, `code_needed`): Add camera → Other camera → Ring
  (`CatalogPreset.signIn`) → AddCameraCubit's `signIn` and `code` steps
  (widgets/cloud_sign_in.dart; the password stays in the cubit, the request
  goes again with `code`) → the account's cameras as `channels` (kind
  `account`), each added with brand `ring` and no code. A camera with
  `cloudVideo` other than `on` never asks for live video: LiveCubit's
  `_cloudOff` (the first time an owner or admin opens it, `askCloudVideo` →
  `showCloudVideoSheet`, Turn on / Not now; otherwise `CloudVideoOffPanel`),
  the live grid's tile says so; Camera settings has the switch
  (`CameraSettingsCubit.setCloudVideo`) and, when Ring revoked the sign-in,
  "Sign in to Ring again" (`CloudSignInCubit`, `PUT …/password` with
  `code`). Strings in `cloud_video_en.arb` (the maker's name a placeholder,
  `cloudMakerName`). Demo: the Ring preset signs in with any six digits but
  `000000`, and adds `DemoHub.ringAccount`'s cameras
  (`FakeHubRepository.addRingCamera`, `revokeRing` for tests).
- **Arlo through its cloud** (2026-10-22, ADR 0065): the same steps and
  sheet (`cloudMakerName` `arlo`); Arlo's brand has two lines, the sign-in
  and the base station by HomeKit. The sign-in form shows one line per
  maker (`cloudSignInNote`: Arlo's "Works without Arlo's cloud through
  HomeKit") and, for makers whose password the hub keeps
  (`cloudMakersKeepingPassword`: Arlo, no refresh token), the password
  field's helper (`cloudPasswordHelper`, "this phone" in Phone only). Demo:
  `DemoHub.cloudAccount(maker)` (`arloAccount`: two cameras on a base
  station and a doorbell), added by `FakeHubRepository._addCloudAccountCamera`
  with Ring's demo codes.
- **Blink through its cloud** (2026-10-22, ADR 0066): the same, one line in
  its brand; the first-view sheet adds one line per maker (`cloudVideoNote`:
  Blink's "No Blink plan needed; 5 minutes a view"). Demo:
  `DemoHub.blinkAccount` (a Sync Module's two cameras, a Mini, a doorbell).
  The journey for both: `integration_test/arlo_blink_test.dart`
  (`docs/qa/2026-10-22-arlo-blink`).
- **Tuya through its cloud** (2026-10-22, ADR 0067): Tuya's lines are its
  ONVIF cameras and `tuya-cloud` (`signIn`, driver `tuya`); its sign-in
  step is widgets/tuya_sign_in.dart (`TuyaSignInForm`: the owner's own
  cloud project's Access ID and Access Secret through `submitSignIn`,
  `cloudMakerProjectKeys`, `tuyaSignInError` with `not_in_account`: no
  Smart Life account linked), never a code; the sign-in again sheet
  (`CloudSignInBody`) asks for the new Access Secret; the first-view
  sheet's `cloudVideoNote` names the project's video service. Strings in
  `tuya_en.arb`. Demo: core/hub/demo_tuya.dart (`DemoTuya`: a camera and a
  battery doorbell; secret `wrong` refused, Access ID `unlinked` has none;
  `revokeTuya` for tests). The journey: `integration_test/tuya_test.dart`
  (`docs/qa/2026-10-22-tuya`).
- **SimpliSafe through its cloud** (2026-10-22, ADR 0068): Other camera →
  SimpliSafe (`CatalogPreset.consent`) → the `signIn` step with the email
  alone (`CloudSignInForm`'s `pageSignIn`: no password field, "Your
  password goes only to SimpliSafe") → `maker_consent_needed` → the
  `consent` step in SimpliSafe's words (`ConsentFields` with `maker`:
  Share link and Copy link, since the page must be opened on a computer;
  Paste, Verify) → the account's cameras as `channels`. The first-view
  sheet's line: "No SimpliSafe plan needed for live view". "Sign in to
  SimpliSafe again" is the consent sheet (`cloudMakerConsent`). Strings in
  `simplisafe_en.arb`. Demo: core/hub/demo_simplisafe.dart
  (`DemoSimplisafe`: a SimpliCam, an Outdoor Camera, a Video Doorbell Pro;
  `FakeHubRepository.revokeSimplisafe` for tests). The journey:
  `integration_test/simplisafe_test.dart`
  (`docs/qa/2026-10-22-simplisafe-canary`).
- **Wyze at home** (2026-10-23, ADR 0082): a camera with
  `CameraCapabilities.localVideo` plays from home first: `Camera.cloudVideoOff`
  is never true for it (no first-view question, no `CloudVideoOffPanel`),
  and its settings switch reads `cloudVideoAway` ("When it doesn't answer
  at home"). Tests: `FakeHubRepository.addWyzeHomeCamera`
  (`DemoHub.wyzeHomeId`, `…de02`; `test/features/live/tutk_home_test.dart`,
  `test/goldens/tutk_golden_test.dart`).
- **Wyze through its cloud** (2026-10-23, ADR 0070): Other camera → Wyze →
  its lines (`wyze-cloud` first, then the RTSP firmware's `wyze` and
  `wyze-legacy`) → `wyze-cloud` (`CatalogPreset.signIn` and `makerKey`) →
  the `signIn` step with the email, the password and `CloudKeyFields` (the
  key ID and API key, "Sent only to Wyze, never kept"; the note "RTSP
  firmware works without Wyze's cloud") → `submitSignIn(key:)` sends
  `makerKey` (`no_key` when one is empty, nothing sent) → the `code` step
  (an authenticator app's when `sentTo` is empty: `cloudCodeHelper`) → the
  account's cameras as `channels`, each with the key (`forChannel` keeps
  `makerKey`). The first-view sheet's line: "Wyze's plans may limit this".
  "Sign in to Wyze again" is the password sheet with the key's fields
  (`cloudMakerNeedsKey`, `CloudSignInCubit.submitPassword(key:,
  needsKey:)`); the key stays in the cubit, never in its state. Strings in
  `wyze_en.arb`. Demo: `DemoHub.wyzeAccount` (a Battery Cam Pro, a Video
  Doorbell v2, a Cam v3; ids `…dcd1`–`…dcd3`) through the cloud accounts'
  path (`_addCloudAccountCamera`, `wyze-cloud` → `wyze`; no `makerKey`:
  refused). The journey: `integration_test/wyze_test.dart`
  (`docs/qa/2026-10-23-wyze-furbo`).
- **Vivint, video on the LAN** (2026-10-23, ADR 0072): Other camera →
  Vivint (`CatalogPreset.signIn` with `makerCloud`) → the `signIn` step
  (`CloudSignInForm`: the line "Video stays on your home network"
  (`cloudSignInNote`), email, password and ADR 0060's switch
  `add.makerCloud`, off; `submitSignIn(makerCloud:)` refuses with
  `maker_cloud_off` before anything is sent) → Vivint's code (the `code`
  step; an authenticator's when `sentTo` is empty, `vivintCodeApp`) → the
  account's cameras as `channels`, each added with `makerCloud`
  (`AddCameraRequest.forChannel` carries it). No `cloudVideo`, so no
  first-view question. "Sign in to Vivint again" is Ring's sheet, through
  `Camera.signInMaker` (its cloud video's maker, or `vivint`), which also
  keeps Vivint's cameras out of the passwords sheet. Strings in
  `vivint_en.arb`. Demo: core/hub/demo_vivint.dart (`DemoVivint`: a
  doorbell and two cameras, ids …dcf1 to …dcf3; any six digits but
  `000000`; `FakeHubRepository.revokeVivint` for tests). The
  journey (with Verkada's): `integration_test/vivint_verkada_test.dart`
  (`docs/qa/2026-10-23-vivint-verkada`).
- **Verkada through its cloud** (2026-10-23, ADR 0073): Other camera →
  Verkada (`CatalogPreset.signIn`, driver `verkada`; the LAN RTSP line
  `verkada-rtsp` is unlisted) → the `signIn` step as
  `VerkadaSignInForm` (`verkada_sign_in.dart`, picked by
  `cloudMakerApiKey`: the Organization ID as `username`, the API key as
  `password`, "Kept on your hub, sent only to Verkada") → the
  organization's cameras as `channels` (no code). Video through Verkada's
  cloud: the first-view sheet (`cloudVideoNote`: "Needs the key's
  Streaming access"). "Sign in to Verkada again" is the password sheet
  with the key's label, helper and errors (`verkadaSignInError`). Strings
  in `verkada_en.arb`. Demo: core/hub/demo_verkada.dart (`DemoVerkada`:
  three cameras, ids …dd01 to …dd03; the key `wrong` refused, the
  organization `empty` with none; `FakeHubRepository.revokeVerkada` for
  tests). The journey: `integration_test/vivint_verkada_test.dart`
  (`docs/qa/2026-10-23-vivint-verkada`).
- **Bridges and LAN protocols** (2026-10-23, ADR 0074 to 0081): Other
  camera → Home Assistant, Synology, Frigate, Blue Iris, TP-Link Kasa,
  DoorBird or ESeeCloud → the brand's form (`PresetForm`: every driver
  preset but Reolink's keeps it, so its setup line shows). Its own words
  (brand_steps.dart `_addressLabel`, `_userLabel`): "Server address" and
  "Server user" for the servers, Home Assistant's "Access token" (no user;
  `CatalogPreset.token` beside `apiKey`, `_keyError` says "Paste a token",
  "Token refused"), "TP-Link email" and "TP-Link password" for Kasa,
  "DoorBird user"; ESeeCloud prefills `admin` (`defaultUser`). A server or
  recorder answers `choose_channel`: the `channels` step, each added with
  the driver as brand (`forChannel`). Strings in `bridges_en.arb`. Demo:
  core/hub/demo_bridges.dart (`DemoBridges`: each server's two cameras,
  the recorder's four inputs, a Kasa camera and a DoorBird added at once;
  ids from …dd51 in the order added). The journey:
  `integration_test/bridges_test.dart` (`docs/qa/2026-10-23-bridges`).
- **GoPro, Creality, Flussonic and Roborock** (2026-10-23, ADR 0091 to
  0094): Other camera → GoPro or Creality → `PresetForm` with
  `CatalogPreset.noLogin`: no user or password, the line "No login
  needed" (`add.presetNoLogin`), and `submitPreset` sends an empty login.
  Flussonic is one of `_servers` ("Server address", "Server user"); its
  streams come as `channels`. Roborock is a `signIn` preset with
  `makerCloud`, as Vivint's (its `cloudSignInNote` line), but code only
  (`cloudMakersCodeOnly` in add_camera_cubit.dart): the password field is
  "Camera pattern", optional, digits on a number keyboard, then
  Roborock's emailed code and the vacuums as `channels`. Strings in
  `more_sources_en.arb`. Demo: core/hub/demo_more_sources.dart
  (`DemoMoreSources`: ids from …de51 in the order added; Flussonic's
  password `wrong` refused, its third stream offline; the pattern `9876`
  refused; any six digits but `000000`). Goldens:
  `test/goldens/more_sources_golden_test.dart`. The journey:
  `integration_test/more_sources_test.dart`
  (`docs/qa/2026-10-23-more-sources`).
- **Milestone XProtect** (2026-10-23, ADR 0098): Other camera → Milestone
  → `PresetForm`, one of `_servers` ("Server address"), its user field
  "XProtect user" with the helper "A Windows user as DOMAIN\name"
  (`xprotectUser`, `xprotectUserHelper` in `xprotect_en.arb`); the user
  goes as typed (the hub tells a Windows user by its backslash). Its
  cameras come as `channels`. Demo: core/hub/demo_xprotect.dart
  (`DemoXprotect`: Back yard off, Driveway, Front door; the password
  `wrong` refused; ids from …dea1 in the order added). Tests:
  `test/features/cameras/xprotect_test.dart`,
  `test/goldens/xprotect_golden_test.dart`. The journey:
  `integration_test/xprotect_test.dart` (`docs/qa/2026-10-23-xprotect`).
- **Ivideon through its cloud** (2026-10-23, ADR 0101): Other camera →
  Ivideon, a `signIn` preset as Arlo's but with no code: the email and
  password, the note "Cameras with RTSP on work without Ivideon"
  (`cloudSignInNote`, `ivideon_en.arb`), then its cameras as `channels`;
  the sign-in again is the password sheet. Demo: core/hub/demo_ivideon.dart
  (`DemoIvideon`: any password but `wrong`; Shop floor …def4 with sound,
  Back room …def5). Tests: `test/features/cameras/ivideon_test.dart`;
  goldens: `test/goldens/ivideon_golden_test.dart`. The journey:
  `integration_test/ivideon_test.dart` (`docs/qa/2026-10-23-ivideon/app`).
- **HomeKit cameras** (2026-10-22, ADR 0062): a discovered `homekit` device
  (`DiscoveredDevice.deviceId`, `paired`: "It's still in Apple Home" on its
  row) or Other camera → HomeKit (`CatalogPreset.setupCode` with driver
  `homekit`; Matter's below) → AddCameraCubit's `homekitCode` step
  (widgets/homekit_setup.dart, `HomekitCodeStep`: the registered
  `ScannerBuilder` reads the label's `X-HM://` QR, or the 8 digits are
  typed; `submitHomekitCode`, `scanHomekitCode`; the address field only
  without a discovered host); domain/homekit_setup.dart reads codes and
  payloads as the hub does (`contracts/fixtures/setup/homekit_setup_codes.json`);
  the request is brand `homekit`, user name the device id. `already_paired`
  and a wrong code have their own words (`homekit_en.arb`). Demo: code
  `DemoHub.homekitCode`, `DemoHub.homekitInAppleHomeHost` answers
  `already_paired`.
- **Matter cameras** (2026-10-22, ADR 0063, contracts/hub-api.md →
  `matter`): Add camera → Other camera → Matter (`CatalogPreset.setupCode`)
  → AddCameraCubit's `setupCode` step (widgets/matter_code.dart: the code
  typed, or scanned with the pairing `ScannerBuilder` shown on "Scan code";
  the address optional) → `submitSetupCode` sends `matterCode` (never kept
  in state or printed; `setupCodeText` takes 11 or 21 digits or `MT:`
  text). Errors in the step's words (`matterError`). Strings in
  `matter_en.arb`. Demo: `DemoHub.matterCode` (the spec's test code) or any
  `MT:` text joins a Matter doorbell.
- **Matter on iOS** (2026-10-25, ADR 0102; App Store guideline 2.5.17):
  - **The step:** `AddCameraCubit.apple` (`AppleMatter`, registered on
    iOS only in `cameras_module.dart`) makes the `setupCode` step
    widgets/matter_apple.dart, "Pair with Apple". The cubit asks
    `support()` when the step opens (`appleMatter`: supported, or one
    line below iOS 16.1 or where it's unavailable).
  - **`pairWithApple`** runs Apple's sheet through
    data/apple_matter.dart (`PlatformAppleMatter`, channel
    `camstead/matter`). `matterTargetFor` gives the extension the paired
    hub's addresses, pin and token, or loopback for Phone only.
  - **Its outcomes:**
    - `ApplePaired`: the hub took it; renamed to the sheet's name.
    - `ApplePending`: no address answered the extension; added here
      with `submitSetupCode`.
    - `AppleFailed`: shown in `matterError`'s words.
    - `AppleCancelled`.
    - `AppleUnknown` (`noAnswer`): sent, unanswered, never sent again.
  - **Phone only on iPhone** (`AddCameraCubit.phoneHub`: the active hub
    is the one inside the app; `cameras_module.dart`):
    - The iOS hub library has no Matter until it's CSA-certified, so the
      hub's catalog leaves Matter out.
    - `_withMatterOnPhone` adds the Matter brand back from `demoCatalog()`.
    - Its step says "Matter needs a hub on iPhone" (`needsHub`), with no
      button, and asks Apple nothing.
  - **The native side** is `ios/Runner/MatterPairing.swift` and the
    extension `ios/Matter` (`app/agent-notes/builds-and-release.md` "App
    icon and signing").
  - **Demo:** no sheet; `ApplePending(DemoHub.matterCode)`.
  - **Tests:** test/features/cameras/apple_matter_test.dart (the
    `contracts/fixtures/matter/` hand-off, the channel mocked, the
    cubit, the widget); goldens `matter_apple*`.

## Adaptive layout: breakpoints, panes and keys

ADR 0108. Phones, tablets, foldables and desktop windows run the same
screens.

- **Breakpoints** (`CsWindow`, `core/design/cs_layout.dart`): compact
  under 600, medium 600 to 839, expanded 840 to 1199, large from 1200;
  compact height under 480. `CsLayout.window(context)` is the whole
  window's class (`CsWindowScope`), `MediaQuery.sizeOf` is the area a
  widget is laid out in.
- **Tabs** (`CsTabsScaffold`, `core/router/shell_scaffold.dart`): the
  bottom bar on compact, the rail from medium, labels beside the icons
  from large. The body beside the rail is narrowed (`CsLayout.area`).
- **Use `CsListDetail`** (`core/design/cs_list_detail.dart`) for a tab
  that opens one item of a list: two panes from expanded (from large at 2×
  text), never under 480 high.
  - The pick lives in a cubit (`CsSelection<T>`, `HistoryPick`) provided
    by the tab's screen, not in a route. A tap asks
    `CsListDetail.twoPanes(context)`: two panes → `select`; one pane →
    `clear` the pick and `context.push` today's route.
  - Mark the picked item in the list (`CsRow(selected:)`, the tiles' and
    cards' `selected`).
  - Inside a pane: never read the `View`'s or the window's size for
    layout (`CsLayout.area` narrows `MediaQuery`); close with
    `closePage(context, result)`, not `context.pop`; show Close
    (`CsIcons.x`) where a page has its own Back (`CsPane.maybeOf`).
  - A page that plays something stops while `TickerMode` is off (another
    tab, a pushed page) when it's in a pane (`CameraView`).
  - Today: Cameras (`CamerasPanes`, live view), History (`HistoryPanes`,
    the clip player and an event), Settings (`SettingsPanes`, the
    first-level pages in `features/settings/settings_panes.dart`; add a
    row's page there for it to open beside the list).
- **Hover and focus** come with `CsPressable`: give a new tappable
  `borderRadius` (its shape) and `focusRing: CsFocusRing.inside` when a
  parent clips it. The colors are the theme's `hover` and `focusRing`.
- **Keys:** `AppShortcuts` (`core/router/app_shortcuts.dart`, in
  `app.dart`'s builder) has ⌘ or Ctrl with 1, 2, 3 and "," for the tabs
  and Esc (back, else the pane). A page's own keys: `CsPageKeys(bindings:)`
  (the clip player: Space, ← and →), or a `Focus(onKeyEvent:)` when it
  needs key-up (`LiveKeys`: F, Esc in full screen, the arrows for PTZ).
- **Wide goldens:** `wideGolden('<screen>', (w) => wide(…, size: w.size,
  tab: <tab or null>))` in `test/helpers/themed.dart`, one per key screen
  (`wide_*.png`).

## The iPhone Duo

ADR 0122. Closed, and open on its side, the phone has its camera, clock and
signal in a strip at the side. The app's Back, page buttons and tabs go there
as iOS's own buttons.

| Held | Window | Strip | Bottom | |
|---|---|---|---|---|
| Closed, upright | 466×678 | 84, right | 34 | measured |
| Closed, on its side | 678×466 | 84, right (left when turned the other way) | 34 | measured |
| Open, upright | 669×951 | none | 34 | worked out (top 24) |
| Open, on its side | 951×669 | 84, right | 34 | worked out |

Measured on the iOS 27.1 simulator (2026-12-13). Nothing opens the simulated
phone from a script, so the open rows need the real phone, or a hand on the
Simulator. The sizes are in `test/helpers/duo.dart`.

- **`core/design/side_strip/`:**
  - `SideStrip.instance`: the side, `unfolded` (the hinge) and what is sent to
    iOS. Read once a frame, sent when it changed.
  - `SideStripFrame` (in `app.dart`): the app beside the strip.
    `SideStripScope.isActive(context)` says there is one.
  - `SideStripObserver`: on every navigator in `app/router.dart`. A new
    navigator needs one, or its pages aren't in the strip.
  - `SideStripWash`: a header's background that isn't one colour. It is built
    twice, so no keys or state in `background`.
  - `SideStripImmersive`: a video on the whole display.
  - `SideStripCover`: what is over the whole app (App lock).
- **A new page:** `CsAppBar`, never `AppBar`. With a header of its own:
  `SideStripButtons`. A new icon in a bar: its SF Symbol in
  `side_strip_symbols.dart`.
- **Full screen:** `CsFullScreen` (the system's bars and the orientation) with
  `SideStripImmersive`. Live view and `ClipFullscreen` use them.
- **A phone on its side** (any iPhone, `CsLayout.compactHeight`):
  `LiveLayout.shortColumn` gives the column beside the picture, or null. Wrap
  the column in `CsLayout.area`, as rows size their value by `MediaQuery`.
  `showCsSheet(scrollable: true)` leaves room above a long sheet there, to tap
  it away: iOS takes a pull from the top edge for its notifications.
- **A case over the left edge** (iOS's "Shift Left Edge", Settings → Display &
  Brightness, the closed phone only; turning it on restarts the phone). The
  screen is 461×678 instead of 466×678, upright, and nothing else is said: no
  inset at the left, no occluded region (the owner's phone, iOS 27.4). The case
  still covers about 8 points of it. What stands nearer the screen's left edge
  than `CsSpace.screen` takes `SideStripScope.leftMargin(context, <its margin>)`:
  20 on that screen, its own margin everywhere else. A page padded with
  `CsSpace.screen` needs nothing. On its side it isn't measured.
- **The camera at the side of other iPhones:** `CsLayout.inset` keeps clear of
  it. A `SafeArea` around a page padded with it takes `left: false, right:
  false`, or the side is counted twice. A `ListView` inside a page that
  scrolls sideways takes `padding: EdgeInsets.zero`, for the same reason. A
  row that runs to the screen's edge goes in `CsEdgeRow`.
- **Tests:** `holdDuo(tester, Duo.closedOnSide)`, then `strip`, `tapStrip` and
  `tapTab` (`test/helpers/duo.dart`). A case: `Duo.closedShifted`. Goldens:
  `duo_*.png`, one sheet a screen
  in six postures, from `test/goldens/duo_golden_test.dart` (what iOS draws is a sketch there).
- **Real pictures:** `app/tool/duo_strip/run.sh` on a Mac with Xcode 27.1.
  `XCUIDevice.orientation` alone doesn't turn the app, so its `main.dart` asks
  iOS for landscape.
  `CASE_EDGE=5` makes the screen narrower, as "Shift Left Edge" does.

## Desktop: platforms and windows

ADR 0109. The app runs as a client on macOS, Windows and Linux; builds:
`app/agent-notes/builds-and-release.md` "Desktop builds".

- **Never ask the OS directly:** `PlatformCaps.current`
  (`lib/core/platform/platform_caps.dart`) has the answer: `mobile`,
  `desktop`, `isMacOS`…, and one getter per capability (`gallery`,
  `qrScanner`, `shareSheet`, `homeAway`, `socketAlerts`…). A new check is
  a getter there. Its `native` is false in host tests: services backed
  by a plugin stay off, what the screens offer follows the OS, which is
  Android unless a test says otherwise.
- **Tests on a computer:** `PlatformCaps.debugOverride(PlatformCaps(
  AppOs.linux, native: false))` with its reset in `addTearDown`, or
  `debugDefaultTargetPlatformOverride` (reset before the test ends).
  Goldens: `desktopGolden('<screen>', (w) => wide(…), os: …)` in
  `test/helpers/themed.dart` (`desktop_*.png`), only where a computer
  differs. `test/features/desktop_copy_test.dart` checks a computer's
  screens never say "phone": a string a computer shows says "device" or
  nothing.
- **What a computer adds** (`lib/core/desktop/`, `lib/core/links/`):
  `DesktopWindow` (Windows and Linux: the window's place in LocalPrefs
  `window.place`, `focus()` for a tapped alert), `AppMenuBar` (the Mac's
  menus, in `app.dart`'s builder), `KeyringStatus` and `KeyringScreen`
  (`/keyring`, Linux without a Secret Service; the router's redirect),
  `IncomingLinks` (camstead:// links from `app_links` → `/pair?link=`,
  `camstead://plans` → Settings → Plus; each also on its `taken` stream),
  `system_settings.dart` (a refused permission's page per OS), and for
  the desktop hub `DesktopShell` (the runners' `camstead/desktop_hub`
  channel: tray, login item, the window that hides, keep awake, the
  firewall) and `DesktopHubTray` (the tray menu's actions;
  `app/agent-notes/phone-hub.md` "The desktop hub"). `PlatformCaps.
  desktopHub` says a computer can be the hub; `phoneHub` (the hub inside
  the app) is true wherever the app runs natively.
- **Saving and sharing:** `FileGallerySaver` (Save as, `SaveOutcome.
  cancelled` says nothing) and `DesktopSharer` (text to the clipboard,
  files through Save as). Screens show Share only when
  `PlatformCaps.shareSheet`, a link's Share becomes Copy link.
- **Scanner:** `ScannerBuilder` is registered only where
  `PlatformCaps.qrScanner` (phones, macOS); the pair screen pastes the
  link on the page (`pair.linkCard`) elsewhere, Matter and a sticker are
  typed, HomeKit takes the typed code.
- **The page transition** on computers is `CsDesktopPageTransitionsBuilder`
  (`theme_engine.dart`), the scrollbar the theme's (`scrollbarTheme`).

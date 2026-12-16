# Wyze through its cloud, and Furbo (ADR 0070, 0071)

Wyze's cameras stream locally only over TUTK (ADR 0060) or Wyze's RTSP
firmware (Cam v3, Pan v3: the `wyze` preset). The hub signs in to the
Wyze account with the owner's own developer API key and plays live video
through Wyze's cloud (a Kinesis Video Streams channel Wyze signs for the
camera) only once the owner turned it on for the camera, as with Ring
(ADR 0061). Everything here ran against fakes: **no real Wyze account,
key, code or camera**, never the test camera, never a siren. Every
account, password, key, code, token and MAC below is made up.

**Furbo isn't built** (ADR 0071): it has no API, RTSP or ONVIF, and the
only open-source live view (ha-furbo's bridge) takes its protocol from
Furbo's decompiled app and runs ThroughTek's closed TUTK library with the
licence key from that app. There is no `furbo_qa.sh`.

## 1. Wyze: `wyze_qa.sh`

```
nix develop .#rust -c docs/qa/2026-10-23-wyze-furbo/wyze_qa.sh <out>
```

- `camstead-wyze`'s `fake_wyze` (`--port 19500`): the sign-in
  (`/auth/api/user/login`) with the developer key's `apikey` and `keyid`
  headers checked and the password hashed three times with MD5, then
  Wyze's code by text (`/auth/user/login/sendSmsCode`, sent to `***89`;
  code `135790`); the refresh (`/app/user/refresh_token`), turning the
  refresh token over each time; the device list (a Cam v3 `FAKE0000CAM1`,
  a Video Doorbell v2 `FAKE0000DB02`, a Battery Cam Pro `FAKE0000BAT3`, a
  Cam Pan v4 `FAKE0000PAN4` and a plug) and the event list, with Wyze's
  rate headers; thumbnails at presigned-looking links; the web viewer's
  `get-streams` (`/web/app/v4/camera/get-streams`), its `signature2`
  checked against the body, naming a Kinesis channel signed for a viewer
  (the doorbell's address encoded twice, as Wyze's Floodlight Pro sends
  it), single use; and the Kinesis channel (`/kvs`): a str0m master
  (`camstead_cloudkeys::webrtc::sender`: ffmpeg's testsrc2 H.264 at 10 fps
  and a 440 Hz Opus tone) that answers the hub's receive-only offer
  `a=sendrecv`, as Wyze's cameras do.
- A fresh hub built with `--features qa` (`CAMSTEAD_QA_WYZE_CLOUD`; a
  release build can't), `--no-cloud`, ports 19510 (API), 19511 (WebRTC),
  19512 (console). Live view is checked with headless Chrome on the hub's
  console (`?soak=sub&seconds=20&audio=1`), its last second's report.
- Its output is [`wyze_qa.txt`](wyze_qa.txt) (this branch at f319f763,
  2026-10-23): **0 failures**. Highlights:
  - Without the developer key the hub refused the add (`400
    invalid_request`) before anything reached Wyze. With it, Wyze texted
    its code (`maker_code_needed`, `***89`); another code answered
    `maker_code_wrong`; the code listed the account's four cameras and
    doorbells by name (`Battery Cam Pro`, `Video Doorbell v2`, `Cam v3`,
    `Cam Pan v4`), the plug left out.
  - The porch camera, the doorbell and the battery camera were added with
    one sign-in and no code or key; each keeps only Wyze's refresh token
    (`wyze1.…`). The Pan v4 answered `409 unsupported` ("no live view the
    hub can play"). The porch camera's picture came from Wyze's thumbnail
    (`200`), with no live view asked for.
  - Before the opt-in: `409 cloud_video_off`, 0 frames at the console,
    nothing asked of Wyze's stream service.
  - "Not now", then on: 20 s soaks over Kinesis: the Cam v3 198 frames
    and 987 sound packets; the Video Doorbell v2, whose signed address
    came encoded twice, 198 frames and 988 sound packets. Both
    `get-streams` calls signed right, no Kinesis address refused, the
    battery camera never asked for.
  - No view left after the soaks (48.6 s: Chrome was killed, so the hub
    first waited for WebRTC to say the viewer was gone, as Ring's and
    SimpliSafe's QA).
  - Motion with a person came as `motion` and `person` within 617 ms;
    the doorbell's press as `visitor` within 10.1 s (the event list is
    polled every 10 s).
  - Wyze refused the access token (`2001`): the hub refreshed it and
    stored the turned-over refresh token; revoked: `auth_failed`; `PUT
    …/password` with the password and `makerKey` brought Wyze's text, then
    the code brought the camera back `online`, its "on" kept.
  - No password, API key, code, session id, token, Kinesis signature or
    presigned link in the hub's log, nor in the clear in its database.

## 2. Tests

| Suite | What |
|---|---|
| `cargo test -p camstead-wyze` | unit: the password's three MD5s, the kept login, the developer key from the options (never printed), Wyze's codes, the rate headers (`X-RateLimit-Reset-By` with its zone before the year), the web signature (HMAC-MD5, RFC 2202's vector), DigiCert's legacy root (its SHA-256), the endpoints; the device list (models, battery cameras, doorbells, the Pan v4, both thumbnail shapes), events' detections, `get-streams`' answer (offline, turned off, an address encoded twice); the tracker; `tests/driver.rs`: no key, another key, a wrong password, the text, a wrong code, the listing, the kept sign-in, the Pan v4 refused, the thumbnail, no live view before the opt-in, Kinesis video and sound into the hub's own media source, the view ended, the doubly encoded doorbell, the battery camera never asked; motion with a person and a press, one poll for both cameras; the token refreshed and turned over, a restore, revoked (not tried again), signed in again; an authenticator app's code and an email's; Wyze's rate window held and its cloud down; `tests/logs.rs`: nothing secret logged |
| `cargo test -p camstead-cloudkeys` | the moved WebRTC viewer's own tests (STUN, TURN, Kinesis messages) and the `sendrecv` answer read as `sendonly` |
| `cargo test -p camstead-hub --test wyze` | the same through the hub's API: the catalog's `wyze-cloud` (`signIn`, `makerKey`) ahead of the RTSP firmware's, `maker_code_needed` (`***89`)/`maker_code_wrong`/`choose_channel`, the kept login (no password, no key), `409 cloud_video_off`, no stream registered while off, Kinesis frames once on, the view ended after the viewer's `DELETE`, a person and a press as events, the token turned over, revoked and `PUT …/password` with `makerKey` and the code |
| `cargo test -p camstead-core --test fixtures` | `wyze_add_with_the_developer_key_and_catalog_entry` (the fixtures below) |
| `cargo test -p camstead-simplisafe`, `-p camstead-hub --test simplisafe` | SimpliSafe's Kinesis and LiveKit views after the move |
| `fvm flutter test test/features/cameras/wyze_test.dart` | the copy, the lines, no key nothing sent, the code, the cameras added with the key and no code, the form's key fields (Ring has none), the first view's line, the sign-in again with the key both times, its sheet's fields |
| `fvm flutter test test/goldens/wyze_golden_test.dart` | `wyze_sign_in`, `wyze_sign_in_no_key`, `wyze_code`, `wyze_code_authenticator`, `wyze_cloud_video_sheet`, `wyze_sign_in_again` (Lagoon, Lagoon Night, Sunrise; 1× and 2× text; `app/test/goldens/goldens/linux/`) |
| `app/test/contracts/hub_fixtures_test.dart` | `contracts/fixtures/hub/{catalog,add_camera_request,camera}_wyze.json`, `password_request_wyze.json`, `error_maker_code_needed_wyze.json` |

## 3. The app (demo mode, emulator-5640)

`integration_test/wyze_test.dart`: Add camera → Other camera → Wyze
shows its lines (Cameras through Wyze's cloud first, then the RTSP
firmware's); the cloud line asks for the email, the password, the key ID
and the API key ("Sent only to Wyze, never kept", and the note "RTSP
firmware works without Wyze's cloud"); Wyze's code; the account's
cameras; the cameras with them; the porch camera's first live view asks
once, with "Wyze's plans may limit this"; Turn on plays it. The demo hub
answers as the contract says (no hub, no account, no Wyze).

- **Device:** Android emulator `emulator-5640` (AVD `camstead_wyze`, API
  36 `google_apis` x86_64, Pixel 8 profile, `-gpu swiftshader_indirect
  -no-snapshot -no-audio`, with `ANDROID_AVD_HOME=~/.config/.android/avd`),
  started for this run and stopped after.
- **Build:** debug, this branch at 1854d0a3. The bundled hub library for
  x86_64 was built from this branch (`cargo ndk -t x86_64 --platform 26
  build --profile embed -p camstead-embed`, 3 min 26 s); the ARM ones were
  copied from another build. Demo mode doesn't use
  it.
- **Result:** `All tests passed!` (52 s of test); its checks are in
  [`app_results.txt`](app_results.txt).
- **Theme:** Lagoon (the default), 1× text.
- **Captured with:** `tool/lock.sh emulator tool/capture_shots.sh
  emulator-5640 <out> integration_test/wyze_test.dart` (from `app/`,
  inside `nix develop`, `TMPDIR` on the disk); `adb exec-out screencap` on
  each `CAMSTEAD_SHOT` line.

| # | Screen | File |
|---|---|---|
| 1 | Wyze's lines: Cameras through Wyze's cloud, Cameras with RTSP firmware, Old RTSP beta firmware | [app_01_lines.png](app_01_lines.png) |
| 2 | Sign in to Wyze: email, password, Key ID ("From developer-api-console.wyze.com"), API key ("Sent only to Wyze, never kept"), the RTSP note | [app_02_sign_in.png](app_02_sign_in.png) |
| 3 | Enter Wyze's code ("Wyze sent a code to ***00") | [app_03_code.png](app_03_code.png) |
| 4 | Choose cameras: "Battery Cam Pro · Battery", "Video Doorbell v2", "Cam v3" | [app_04_account.png](app_04_account.png) |
| 5 | Cameras, the Wyze ones with the others | [app_05_cameras.png](app_05_cameras.png) |
| 6 | The first live view asks: Video through Wyze, "Wyze's plans may limit this" | [app_06_first_view.png](app_06_first_view.png) |
| 7 | Turned on: the video plays (the demo's illustration) | [app_07_live.png](app_07_live.png) |

## Not verified

- **A real Wyze account or camera.** The fake is shaped from the
  references' code and docs; Wyze's real replies may differ: whether Wyze
  asks for a code at all when the developer key signs in (wyze-node says
  the key stands for the second factor) and where its second step goes
  then (the older clients sent it with Wyze's app's own key, which
  Camstead doesn't use); the email code's call (known only from AGPL
  code); Kinesis' sound codec on Wyze's cameras (the hub takes Opus, µ-law
  and A-law); whether a battery camera answers while asleep; whether
  `get-streams` holds a free account to the web viewer's one camera a
  month; `recipientClientId` on Wyze's own signalling server for its
  Gwell-made cameras (Doorbell Pro, Duo Cam Doorbell, OG); a revoked
  refresh token's code; how long a refresh token lasts in use.
- **iOS:** the hub library wasn't built for iOS here (no Mac in this
  run). Every new dependency is pure Rust and already in the tree for iOS
  (`md-5`, `hmac`, `chrono`, `uuid`; `str0m`, `tokio-tungstenite` were
  SimpliSafe's); the Android x86_64 library built from this branch.
- Talk, PTZ, sirens, lights, Wyze's recordings, the Pan v4's Agora path
  and local TUTK aren't built (ADR 0070).

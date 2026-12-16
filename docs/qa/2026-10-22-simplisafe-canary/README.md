# SimpliSafe through its cloud, and Canary (ADR 0068, 0069)

SimpliSafe's cameras have no local video for anyone but SimpliSafe's
apps; the hub signs in to the account on SimpliSafe's own page and plays
live video through SimpliSafe's cloud only once the owner turned it on
for the camera, as with Ring (ADR 0061). Everything here ran against
fakes: **no real SimpliSafe account, device or token**, never the owner's
camera, never an alarm (the fake has none to arm or disarm). Every
account, password, code, token, uuid and serial below is made up.

**Canary isn't built** (ADR 0069): its service runs, but its live view
is gone for anyone but its own apps (the one open-source client's
watch-live session answers `403` since 2026-08; the web app's newer flow
has no open-source reference), and Arlo bought Canary's products in
March 2026. There is no `canary_qa.sh`.

## 1. SimpliSafe: `simplisafe_qa.sh`

```
nix develop .#rust -c docs/qa/2026-10-22-simplisafe-canary/simplisafe_qa.sh <out>
```

- `camstead-simplisafe`'s `fake_simplisafe` (`--port 19400 --turn-port
  19401 --livekit-seconds 10 --rotate`): Auth0's sign-in page
  (`/authorize`, checked as SimpliSafe's iPhone app's: its client,
  redirect, PKCE, `device`) and its form (`/u/login`,
  `owner@example.com` / `Fake-simplisafe-pass-1`), which sends the
  browser to `com.simplisafe.mobile://…/callback?code=…&state=…`;
  `/oauth/token` (the code checked against the challenge, refresh tokens
  turned over, an id token with the email); `authCheck`; the
  subscriptions (system "Home": a SimpliCam and a Video Doorbell Pro on
  FLV, an Outdoor Camera on LiveKit, a Wireless Indoor Camera on Kinesis;
  system "Cabin": an outdoor camera on LiveKit); the media server's FLV
  (ffmpeg's testsrc2 H.264 at 320×180, 10 fps, from
  `camstead_cloudkeys::testing`, and `camstead-media`'s AAC tone, muxed by
  `camstead_simplisafe::flv`) and MJPEG; the app hub's `live-view` and
  `camera-wakeup`; a LiveKit server (Protocol Buffers signalling, a str0m
  sender offering H.264 and an Opus tone, sessions of 10 s: SimpliSafe's
  ten minutes, shortened) and a Kinesis channel (a str0m master), both
  reached **only through the fake's TURN relay** (they drop packets from
  anywhere else, as SimpliSafe's LiveKit servers were reported to be); the
  event socket.
- A fresh hub built with `--features qa` (`CAMSTEAD_QA_SIMPLISAFE_CLOUD`;
  a release build can't), `--no-cloud`, ports 19410 (API), 19411
  (WebRTC), 19412 (console). Live view is checked with headless Chrome on
  the hub's console (`?soak=sub&seconds=20&audio=1`), its last second's
  report.
- Its output is [`simplisafe_qa.txt`](simplisafe_qa.txt) (this branch
  rebased on main with Tuya, 2026-10-22): **0 failures**. Highlights:
  - The email answered `maker_consent_needed` with the fake's sign-in
    page; signed in there as a browser, the page ended on the app's
    address; another code answered `maker_code_wrong`; the address listed
    the account's five cameras (two systems', `SimpliCam, Home` …
    `Outdoor Camera, Cabin`); one sign-in for the whole add; each camera
    keeps the refresh token (`ss1.…`).
  - The SimpliCam's picture came from the media server (`200`).
  - Before the opt-in: `409 cloud_video_off`, 0 frames at the console,
    nothing asked of SimpliSafe's media servers.
  - "Not now", then on: 20 s soaks: FLV 198 frames, 992 sound packets;
    LiveKit 179 frames, 929 sound packets, through the TURN relay (2 054
    packets relayed in), across two of its session ends (the hub opened
    the next each time; the gaps show as 54 352 concealed samples);
    Kinesis 198 frames, 988 sound packets. No camera woken that nobody
    watched (the Outdoor Camera shares its system with another battery
    camera: no wake was sent), no shutter opened, nothing asked of the
    alarm.
  - No view left after the soaks (48.7 s: Chrome was killed, so the hub
    first waited for WebRTC to say the viewer was gone, as Ring's QA).
  - Camera motion (`1170`) arrived as `motion` and the doorbell's press
    (`1458`) as `visitor`, each within 59 ms of the fake's event.
  - The shutter closed for the alarm's mode: the SimpliCam went to
    `privacy`, its snapshot answered `409` without asking SimpliSafe;
    open again: `online`.
  - SimpliSafe turned the refresh token over and the hub stored the
    newest; revoked: `auth_failed`; `PUT …/password` with `oauth: {}`
    named the page again, its address signed in again: `online`.
  - No password, code, token, live-view token, TURN password or Kinesis
    signature in the hub's log, nor in the clear in its database.

## 2. Tests

| Suite | What |
|---|---|
| `cargo test -p camstead-simplisafe` | unit: the kept login, the sign-in page (PKCE, `state`, the device id), the code back (address, code alone, another state), the id token's email, the subscriptions' cameras (providers, serials, the shutter per mode), live-view replies by shape, FLV in pieces (H.264 with parameter sets, AAC, G.711, refused tags), the event socket's messages and pictures, the tracker, STUN and TURN messages (integrity, XOR addresses, RFC 5769's key), TURN URLs, LiveKit's messages, Kinesis' messages, Protocol Buffers; `tests/driver.rs`: the page, a wrong code, the listing, the kept login, the picture, no live view before the opt-in, FLV with sound into the hub's own media source, motion and a press, the privacy shutter (no picture, no video, nothing opened), refreshed, a restore, revoked and signed in again; LiveKit through the relay across its session end, Kinesis, the cabin's camera woken (nobody else's), an event's picture and a turned-over token; SimpliSafe's cloud down; `tests/logs.rs`: nothing secret logged |
| `cargo test -p camstead-hub --test simplisafe` | the same through the hub's API: the catalog's `consent`, `maker_consent_needed`/`maker_code_wrong`/`choose_channel`, the kept login, `409 cloud_video_off`, no stream registered while off, FLV frames once on, the view ended after the viewer's `DELETE`, motion as an event, `privacy` and back, LiveKit frames through the relay, revoked and `PUT …/password` with `oauth` |
| `cargo test -p camstead-core --test fixtures` | `simplisafe_add_consent_and_catalog_entry` (the fixtures below) |
| `fvm flutter test test/features/cameras/simplisafe_test.dart` | the preset's email-only step, nothing sent without an email, the page, back and forward, a refused address, the cameras added with no code, the form's widgets (no password field, its line, Share link, Paste), the first view's line, the sign-in again |
| `fvm flutter test test/goldens/simplisafe_golden_test.dart` | `simplisafe_sign_in`, `simplisafe_sign_in_offline`, `simplisafe_consent`, `simplisafe_consent_wrong`, `simplisafe_cloud_video_sheet`, `simplisafe_sign_in_again` (Lagoon, Lagoon Night, Sunrise; 1× and 2× text; `app/test/goldens/goldens/linux/`) |
| `app/test/contracts/hub_fixtures_test.dart` | `contracts/fixtures/hub/{catalog,add_camera_request,camera}_simplisafe.json`, `error_maker_consent_needed_simplisafe.json` |

## 3. The app (demo mode, emulator-5636)

`integration_test/simplisafe_test.dart`: Add camera → SimpliSafe asks
for the email alone, then names SimpliSafe's page to open on a computer
(the test taps Copy link and checks the link, then puts the demo's
address on the clipboard as the owner would copy it from the computer),
Paste, Verify, the account's cameras, the cameras with them; the battery
camera's first live view asks once, with the plan line; Turn on plays it.
The demo hub answers as the contract says (no hub, no account, no
SimpliSafe).

- **Device:** Android emulator `emulator-5636` (AVD
  `camstead_simplisafe`, API 36 `google_apis` x86_64, Pixel 8 profile,
  `-gpu swiftshader_indirect -no-snapshot -no-audio`, with
  `ANDROID_AVD_HOME=~/.config/.android/avd`), started for this run and
  stopped after.
- **Build:** debug, this branch rebased on main (9e4ec976, with Tuya).
  The bundled hub library for x86_64 was built from this branch before
  the rebase (`cargo ndk -t x86_64 --platform 26 build --profile embed
  -p camstead-embed`); the ARM ones were copied from main's build (a
  fresh checkout has none). Demo mode doesn't use it.
- **Result:** `All tests passed!` (50 s of test, 84 s with the build);
  its checks are in [`app_results.txt`](app_results.txt).
- **Theme:** Lagoon (the default), 1× text.
- **Captured with:** `tool/lock.sh emulator tool/capture_shots.sh
  emulator-5636 <out> integration_test/simplisafe_test.dart` (from `app/`,
  inside `nix develop`, `TMPDIR` on the disk); `adb exec-out screencap` on
  each `CAMSTEAD_SHOT` line.

| # | Screen | File |
|---|---|---|
| 1 | Sign in to SimpliSafe: the email alone, "Your password goes only to SimpliSafe" | [app_01_email.png](app_01_email.png) |
| 2 | Sign in on a computer: Share link, Copy link, the page's address, Verify | [app_02_page.png](app_02_page.png) |
| 3 | The address pasted (Android's own clipboard preview at the bottom) | [app_03_pasted.png](app_03_pasted.png) |
| 4 | The account's cameras: "SimpliCam, Home", "Outdoor Camera, Home · Battery", "Video Doorbell Pro, Home" | [app_04_cameras.png](app_04_cameras.png) |
| 5 | Cameras, the SimpliSafe ones under Other cameras | [app_05_cameras.png](app_05_cameras.png) |
| 6 | The first live view asks: Video through SimpliSafe, "No SimpliSafe plan needed for live view" | [app_06_first_view.png](app_06_first_view.png) |
| 7 | Turned on: the video plays | [app_07_live.png](app_07_live.png) |

## Not verified

- **A real SimpliSafe account or camera.** The fake is shaped from the
  references' code and issues; SimpliSafe's real replies may differ:
  whether its LiveKit servers answer over UDP TURN (the hub has no
  `turns:` or ICE over TCP), whether a Kinesis master wants the data
  channel, a doorbell press's payload, the id token's email claim, how
  SimpliSafe's gateway treats the hub's user agent, how long a refresh
  token lasts.
- The sign-in page on a real computer: the address the browser can't
  open is copied from its developer tools, as Home Assistant's
  instructions have it.
- iOS: the hub library wasn't built for iOS here (no Mac in this run);
  every new dependency is one the tree already builds for iOS.
- Talk, SimpliSafe's recordings, sirens and lights aren't built; the
  alarm is never touched (ADR 0068).

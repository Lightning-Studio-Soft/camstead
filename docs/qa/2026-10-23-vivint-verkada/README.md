# Vivint and Verkada (ADR 0072, 0073)

Two brands listed as not reachable until now. **Vivint** (ADR 0072): the
hub signs in to the Vivint account (with Vivint's code) only for each
camera's RTSP address and login on the home network, and plays the camera
from the LAN, never through Vivint's relay: ADR 0060's opt-in, as Xiaomi
and eufy. Everything here ran against fakes: **no real Vivint account,
panel or camera**, no request to Vivint's real cloud, never the owner's
camera, and **nothing arms, disarms or sounds an alarm** (the fake has no
alarm and counts any request that would). **Verkada** (ADR 0073): the hub
uses Verkada's official API with the organization's API key, and its
video comes only through Verkada's Streaming API, so it's ADR 0061's
per-camera question at the first live view, as Ring's. Everything ran
against a fake: **no real Verkada organization, key or camera**, no
request to Verkada's real API.

## 1. Vivint: the hub against the fake Vivint cloud, `vivint_qa.sh`

```
nix develop .#rust -c docs/qa/2026-10-23-vivint-verkada/vivint_qa.sh <out>
```

- `camstead-vivint`'s `fake_vivint` (`--port 19600 --panel-port 19601
  --camera-port 19602`), shaped from vivintpy (MIT): id.vivint.com's
  sign-in (`/oauth2/auth` with its cookie, `/idp/api/submit` answering
  `validate`, `/idp/api/validate` with the code, `/oauth2/continue`
  redirecting to `vivint://app/oauth_redirect?code=…`, `/oauth2/token` with
  the PKCE verifier checked and refresh tokens turned over); the API's
  reads (`authuser`, `systems/{panid}`, `panel-login/{panid}`, a
  thumbnail's redirect), each with the bearer token checked; PubNub's
  subscribe (its key, the account's `PlatformChannel#<mbc>` channel and
  `uuid` checked, held until a message comes); and two RTSP servers on
  loopback, the panel's proxy (`/Video-<id>`, `/Video-<id>_SD`) and the
  front door camera's own stream (`/stream1`, `/stream2`), each asking a
  Digest login the fake can turn over, serving ffmpeg's testsrc2 (320×180,
  10 fps, H.264) and a 1 kHz tone as **Opus** (48 kHz, 20 ms packets), as
  Vivint's newer cameras send it. The account (made up): "Home" (panel
  1234) with a doorbell that has its own stream (28), a camera reached
  through the panel only (29), the panel and a lock; "Cabin" (panel 5678)
  with a camera (41). The fake has **no alarm**: any request whose path
  names one is counted (`alarmRequests`) and refused, as is any write.
- A fresh hub built with `--features qa`: `CAMSTEAD_QA_VIVINT_CLOUD` points
  Vivint's sign-in, API and PubNub at the fake (a release build can't).
  `--no-cloud`, ports 19640 (API), 19641 (WebRTC), 19642 (console).
- Live view is checked as the other drivers' QA does: headless Chrome on
  the hub's console (`?soak=<stream>&seconds=20&audio=1`), its last
  second's report.
- Its output is [`vivint_qa.txt`](vivint_qa.txt) (on 6e698edf with the
  working tree): **0 failures**. Highlights:
  - Without the opt-in: `maker_cloud_off`, and the fake saw no sign-in.
  - The password: `maker_code_needed` (`sentTo` "your phone or email"); a
    wrong code `maker_code_wrong`; the code: the account's three cameras
    of both systems to choose (`kind` `account`; the panel and the lock
    left out), named with their system.
  - Two cameras added from **one** sign-in (one code, one exchange); the
    database keeps the opt-in and the device in the camera's details and
    only `vivint1.` (the refresh token) as its password.
  - Both online from their LAN streams: the doorbell from its own stream,
    the backyard through the panel's proxy.
  - 20 s soaks: the doorbell's sub and main, 198 frames each at 320×180,
    `connected`, with 994 sound packets (Opus through the hub as G.711,
    then Opus to the browser; 0 samples concealed); the backyard's sub,
    199 frames. The HD stream's RTSP session ended once nobody watched
    (64 s, the engine's minute for a LAN camera); each camera's warm sub
    stream stays, as any LAN camera's.
  - From PubNub: motion with a person in view (`vdt`, `piv`) as `motion`
    and `person` events within 64 ms of the fake publishing, a doorbell's
    press (`dng`) as `visitor`, the privacy switch (`cpri`) as `status`
    `privacy`.
  - The RTSP logins turned over and the panel rebooted (`/_fake/rotate`,
    `/_fake/drop`): the old logins refused once by the camera and twice by
    the panel, the hub read Vivint's new ones (the panel's login read
    again), and the view played; the access token had lapsed too: one
    refresh, and Vivint's new refresh token stored in place of the old.
  - Vivint's cloud down (`/_fake/down`): live video went on from the LAN
    (73 frames in 8 s).
  - Revoked (`/_fake/revoke`): `auth_failed` within a minute (the next
    read of the system); `PUT …/password` with the password answered
    `maker_code_needed`, with the code: both cameras online again.
  - No password, code, token, RTSP password or event channel in the hub's
    log, nor in the clear in its database; `alarmRequests` 0, `writes` 0.

What the fake can't settle (`OWNER_TASKS.md` → Vivint): the content type
Vivint's sign-in wants, its answer when no code is asked, the tokens'
lifetimes and whether Vivint turns refresh tokens over, whether the panel
and cameras ask Digest or Basic, the real codecs, and that `piv` means a
person.

## 2. Verkada: the hub against the fake Verkada API, `verkada_qa.sh`

```
nix develop .#rust -c docs/qa/2026-10-23-vivint-verkada/verkada_qa.sh <out>
```

- `camstead-verkada`'s `fake_verkada` (`--port 19620`), shaped from
  Verkada's API reference: `POST /token` with `x-api-key`, every read
  checking `x-verkada-auth` (`401` "Token expired" once it lapses);
  `GET /cameras/v1/devices` two cameras a page (`next_page_token`);
  `GET /cameras/v1/footage/token` (a JWT; more than four alive at once
  refused with `429`, as Verkada limits them); the live
  `stream.m3u8` with `org_id`, `camera_id`, `jwt`, live times,
  `resolution` and `codec` checked: a media playlist of 2 s fMP4 segments
  (`#EXT-X-MAP`, links with `file=` and without the token, as Verkada's
  examples rewrite), made with camstead-media's `Fmp4Writer` from
  ffmpeg's testsrc2 (320×180, 10 fps, H.264 for `codec=h264`, H.265 for
  `hevc`) and a 1 kHz AAC-LC tone, AES-128 on demand; a token that
  doesn't work answered with `500` "Failed authentication step", as
  Verkada documents; `thumbnails/latest`; `/v2/events`. The organization
  (made up): "Lobby" (CD52, HQ, sound, time lapse), "Loading Dock"
  (CB52-E, HQ), "Front Desk" (CD42, Annex, sound). It takes no write and
  counts any (`writes`), and any key or token sent where Verkada doesn't
  take it (`misplaced`).
- A fresh hub built with `--features qa`: `CAMSTEAD_QA_VERKADA_CLOUD`
  points the driver at the fake (a release build can't). `--no-cloud`,
  ports 19660 (API), 19661 (WebRTC), 19662 (console).
- Its output is [`verkada_qa.txt`](verkada_qa.txt): **0 failures**.
  Highlights:
  - A wrong key: `camera_auth_failed`; the same key again refused by the
    hub without a request to Verkada.
  - The key: the three cameras to choose (`kind` `account`), two pages
    read; the lobby and the front desk added, `cloudVideo` `ask`; the
    database keeps Verkada's camera id and region in the details and the
    key as each camera's password.
  - Online from Verkada's events; the picture is Verkada's thumbnail; no
    streaming token or playlist asked.
  - Before the owner's yes: `409 cloud_video_off`, the console's viewer
    got no frame, nothing asked of the Streaming API.
  - Turned on: 20 s soaks, main and sub, 198 frames each at 320×180,
    `connected`, with 992 sound packets (AAC through the hub, Opus to the
    browser; 0 samples concealed); **one** streaming token for both;
    main on `high_res`, sub on `low_res`, H.264. Verkada's stream was no
    longer read 54 s after the soaks (the browser's session timing out,
    the engine's 5 s for a cloud camera, the session's 10 s), and no
    segment fetched after.
  - Motion with a person: `motion` and `person` events 5 s after the fake
    had it (the 10 s poll).
  - The API token and the streaming token lapsing during a view: both
    made again from the key, the view going on (138 frames by its 14th
    second). Three `429`s: every call held, the camera online
    after.
  - The key deleted: `auth_failed` in 29 s; a new key given for the lobby
    (`PUT …/password`): both cameras online again, both keep the new key,
    the owner's answer kept.
  - No key, token or streaming token in the hub's log; no token in its
    database, the key only as the cameras' password; no write to Verkada,
    no key or token out of place.
- Also in `cargo test -p camstead-verkada` (not the script): Verkada's
  HEVC when it serves no H.264, AES-128 segments with their key fetched,
  pacing at about 10 frames a second, a key without live streaming
  saying so.

What the fake can't settle (`OWNER_TASKS.md` → Verkada): whether live
segments are encrypted, whether `codec=h264` serves live video, the sound
codec, the streaming token's real lifetime and how many may be alive,
`/v2/events`' cursor field and event types for motion with objects, the
`403` and `429` bodies, and HLS's delay.

## 3. The app's journey, `integration_test/vivint_verkada_test.dart`

```
cd app && tool/lock.sh emulator tool/capture_shots.sh emulator-5644 <out> integration_test/vivint_verkada_test.dart
```

On emulator-5644 (the `camstead_api36` image, Android 16, API 36, x86_64,
started `-read-only` for this run), a debug build of 5028aeb3 with the
working tree, **demo mode** (the demo hub's made-up Vivint account and
Verkada organization; no hub, account or camera), the default theme
(Lagoon, light). `capture_shots.sh` took each screen with `adb exec-out
screencap` when the test printed its name; the test's lines are in
[`app_results.txt`](app_results.txt). **All tests passed.**

| # | Screen | File |
|---|---|---|
| 1 | Vivint's sign-in: "Video stays on your home network", email, password, the opt-in "Uses Vivint's servers to connect", off | `app_01_vivint_sign_in.png` |
| 2 | Sign in with the opt-in off: nothing sent, "Turn this on to add it" | `app_02_vivint_opt_in_off.png` |
| 3 | The opt-in on: Vivint's code, sent to the phone or email | `app_03_vivint_code.png` |
| 4 | The account's cameras, each with its system | `app_04_vivint_account.png` |
| 5 | A Vivint doorbell's live view, with no first-view question (its video is on the LAN) | `app_05_vivint_live.png` |
| 6 | Verkada's form: "Your Verkada organization", the Organization ID and the API key ("Kept on your hub, sent only to Verkada") | `app_06_verkada_key.png` |
| 7 | The organization's cameras: Lobby, Loading Dock, Front Desk, model and site | `app_07_verkada_cameras.png` |
| 8 | The cameras list with Verkada's three added (the demo shows no picture for them yet) | `app_08_cameras.png` |
| 9 | The lobby's first live view asks once: "Video through Verkada", "Needs the key's Streaming access" | `app_09_verkada_first_view.png` |
| 10 | Turn on: the lobby's live view plays | `app_10_verkada_live.png` |

# Tuya and Smart Life through Tuya's cloud (ADR 0067)

Most Tuya cameras have no local video Camstead can reach. The hub uses
Tuya's official IoT Development Platform with the owner's own cloud project
(its Access ID and Access Secret) and their Smart Life or Tuya Smart
account linked to it, gets motion, people and doorbell presses from Tuya's
message service, and plays live video through the RTSPS link Tuya allocates
for each view, only once the owner turned it on for the camera. Everything
here ran against fakes: **no real Tuya project, Smart Life account, token
or camera**, never the test camera, no request to Tuya's real API.

## 1. The hub against the fake Tuya cloud: `tuya_qa.sh`

```
nix develop .#rust -c docs/qa/2026-10-22-tuya/tuya_qa.sh <out>
```

- `camstead-tuya`'s `fake_tuya` (`--port 19310 --media-port 19311 --ca-out
  <pem>`): one data center with a made-up project
  (`camstead_tuya::fake::Options`): the token API (`grant_type=1`, the
  refresh token turned over at each use) and the business calls, **every
  request's HMAC-SHA256 signature and timestamp checked** as Tuya's
  documentation has it; a linked account with a wired camera (`sp`), a
  battery doorbell (`dghsxj`) and a plug, listed two to a page; the stream
  allocation (an `rtsps://echo:<password>@127.0.0.1:19311/v1/proxy/echo/
  <device>/<token>?signInfo=…` link, played once within 30 s); the message
  service as Pulsar's WebSocket consumer (its `username` and `password`
  headers checked, AES-GCM messages, acknowledgements counted); and an
  RTSPS media server whose certificate (`*.tuya.test`, `127.0.0.1`) its own
  authority signed, asking a Digest login per link, serving ffmpeg's
  testsrc2 (320×180, 10 fps, H.264) and a 1 kHz tone as G.711 A-law (8 kHz,
  20 ms packets). Controls for motion, a person, a press, a lapsed token,
  the secret reset, the cloud down, a camera offline, the account
  unlinked and the trial expired.
- A fresh hub built with `--features qa`: `CAMSTEAD_QA_TUYA_CLOUD` points
  every data center at the fake, `CAMSTEAD_QA_TUYA_CA` and
  `CAMSTEAD_QA_TUYA_DOMAIN` make the fake's authority and `tuya.test` what
  the media server must show (the check itself is the release build's:
  `MakerTrust`, chain, name in the domain, dates). A release build can do
  neither. `--no-cloud`, ports 19343 (API), 19353 (WebRTC), 19383
  (console).
- Live view is checked as the other drivers' QA does: headless Chrome on
  the hub's console (`?soak=<stream>&seconds=20&audio=1`), its last
  second's report.
- Its output is [`qa.txt`](qa.txt) (on 327f5fb6 with this branch's working
  tree): **0 failures**. Highlights:
  - A wrong secret: `camera_auth_failed`, the fake refused the signature
    and granted nothing. No account linked: `not_in_account`. Linked: the
    camera and the doorbell to choose (`kind` `account`, the plug left
    out, two pages read).
  - Both added from the listing's sign-in (no token granted while adding);
    the database keeps `tuya1.` logins, not the secret as typed.
  - Before the opt-in: `409 cloud_video_off`, the console's viewer got 0
    frames, and the fake allocated **no** view.
  - "Not now", then on: 20 s soaks of sub and main: 198 frames each at
    320×180, `connected`, with 993 and 994 sound packets (the G.711 tone
    through the hub as Opus; 0 samples concealed). Main joined the view
    sub had started: **one allocation** for both, 0 refused logins.
  - Tuya's view closed once nobody watched (49 s after, since Chrome was
    killed and the hub waits for WebRTC to say the viewer is gone;
    `cargo test -p camstead-hub --test tuya` shows the app's own close is
    faster).
  - One message consumer for the project; motion with a person
    (`movement_detect_pic` and `alarm_message` `ipc_human`) arrived as
    `motion` and `person` in 60 ms, a press (`doorbell_pic`, `ipc_doorbell`)
    as `visitor` in 64 ms; every message acknowledged; the battery
    doorbell was never allocated a view.
  - Tuya's token lapsed: renewed with its refresh token (one refresh, no
    new grant), the next view played. The secret reset on the platform:
    both cameras `auth_failed` within 1.2 s (the consumer's drop sent the
    hub to the device list, whose renewal was refused); the old secret
    given again was refused and changed nothing; the new one brought both
    back online, the same new login stored for both, the owner's answer
    (on) kept.
  - No secret, token, stream link or link login in the hub's log; none in
    the clear in the database, where the kept login appears only as the
    cameras' passwords.

## 2. The driver's and the hub's tests

- `cd hub && cargo test -p camstead-tuya`: the signature against Tuya's two
  documented examples, the message ciphers (GCM and ECB, another
  project's key refused), events, the link's login and its scrubbing; and
  `tests/driver.rs` end to end against the fake (also a camera going
  offline through the message service, Tuya's cloud down: events end and
  `maker_cloud_down` within seconds; the trial expired: "renew it", not a
  sign-out).
- `cargo test -p camstead-hub --test tuya`: the same through the hub's API,
  "Not now" kept across a restart, a member refused the switch, Tuya's
  cloud down: offline within 20 s and back.

## 3. The app in demo mode: `integration_test/tuya_test.dart`

```
app/tool/lock.sh emulator tool/capture_shots.sh emulator-5632 <out> integration_test/tuya_test.dart
```

Device: emulator-5632, AVD `camstead_tuya_api36` (API 36 google_apis
x86_64, pixel_8), a debug build, the default light theme (Lagoon), demo
mode (`DemoTuya`: made-up Access ID, two cameras); screenshots by
`tool/capture_shots.sh`. The hub library in the APK came from main's
Android x86_64 build (demo mode doesn't use it). Its summary is
[`app_results.txt`](app_results.txt).

| # | Screen | File |
|---|---|---|
| 1 | Tuya's lines: Cameras with ONVIF, Cameras through Tuya's cloud, ppstrong | [app_01_tuya_lines.png](app_01_tuya_lines.png) |
| 2 | Your Tuya project: Access ID, Access Secret, the Smart Life link and ONVIF lines | [app_02_tuya_project.png](app_02_tuya_project.png) |
| 3 | A secret Tuya refuses: "Access ID or Secret is wrong" | [app_03_tuya_refused.png](app_03_tuya_refused.png) |
| 4 | The linked account's camera and doorbell to choose | [app_04_tuya_cameras.png](app_04_tuya_cameras.png) |
| 5 | Both in the cameras | [app_05_cameras.png](app_05_cameras.png) |
| 6 | The doorbell's first view: Video through Tuya, with its line | [app_06_tuya_first_view.png](app_06_tuya_first_view.png) |
| 7 | Turn on: the video plays | [app_07_tuya_live.png](app_07_tuya_live.png) |
| 8 | The camera's first view | [app_08_tuya_first_view_camera.png](app_08_tuya_first_view_camera.png) |
| 9 | Not now: the calm state | [app_09_tuya_not_now.png](app_09_tuya_not_now.png) |

Goldens (Lagoon, Lagoon Night, Sunrise at 1× and 2× text) are in
`app/test/goldens/goldens/linux/tuya_*.png`.

## Not settled by the fakes

- Tuya's real answers: the error code for a project in a data center that
  doesn't serve it (taken as a refused signature, then the next data
  center), the device list's real fields for cameras, the alarm
  messages' `cmd` names (`ipc_motion`, `ipc_human`, `ipc_doorbell`, from
  Tuya's IPC SDK) and whether real messages carry `em`.
- The RTSPS server's login scheme (Digest is checked here; Basic would pass
  the bridge as it came), its certificates' names, codecs (H.265, AAC or
  G.711) and how long a view lasts.
- The trial's quotas, and the message service's behaviour with two hubs on
  one project (Failover: one gets the events).

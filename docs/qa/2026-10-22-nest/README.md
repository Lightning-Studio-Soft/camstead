# Google Nest through Google's SDM API (ADR 0064)

Nest cameras have no local video Camstead can reach. The hub uses
Google's official Smart Device Management API with the owner's own
Device Access project, OAuth client and Pub/Sub subscription, gets
motion, people and chimes from that subscription, and plays live video
through Google's WebRTC (newer cameras) or RTSPS (older ones) only once
the owner turned it on for the camera. Everything here ran against
fakes: **no real Google account, project, token or Nest device**, never
the test camera, and no Google page was opened.

## 1. The hub against the fake Google: `nest_qa.sh`

```
nix develop .#rust -c docs/qa/2026-10-22-nest/nest_qa.sh <out>
```

- `camstead-nest`'s `fake_nest` (`--port 19190 --rtsps-port 19191 --ca
  <der>`): a made-up project, client and secret
  (`camstead_nest::fake::Options`); the consent page, which checks the
  client, the redirect and the scope and sends the browser straight back
  to `https://www.google.com/?state=…&code=…`; the token endpoint (codes
  once, refresh tokens that stay, `invalid_client`, `invalid_grant`); the
  SDM API with a WebRTC battery doorbell (`fake-doorbell-1`) and an RTSP
  camera (`fake-camera-2`); a Pub/Sub pull subscription (`:pull` held
  2 s while empty, `:acknowledge`, messages handed out again after 10 s
  unacknowledged); event pictures (`Basic` token, 30 s); a str0m WebRTC
  sender whose answer is written as Google's are (ICE lite, candidates
  without a foundation, `sendrecv` on audio and video, the old
  `DTLS/SCTP 5000` data channel line), sending ffmpeg's testsrc2 (480×270,
  15 fps, H.264, the fake Ring cloud's file) and a 440 Hz Opus tone; and
  an RTSPS server whose certificate (for `127.0.0.1`) its own rcgen
  authority signed, serving the same pattern and a 440 Hz AAC-LC tone
  (16 kHz mono, `src/fake/tone.aac`, ffmpeg's `sine`), closing a stream
  that is stopped or not extended in time.
- A fresh hub built with `--features qa`: `CAMSTEAD_QA_NEST_CLOUD` points
  it at the fake, `CAMSTEAD_QA_NEST_CA` adds the fake's authority to
  Mozilla's roots for RTSPS (the certificate is still checked by web PKI:
  chain, name and dates). A release build can do neither. `--no-cloud`,
  ports 19143 (API), 19153 (WebRTC), 19183 (console).
- Live view is checked as the other drivers' QA does: headless Chrome on
  the hub's console (`?soak=<stream>&seconds=20&audio=1`), its last
  second's report.
- Its output is [`qa.txt`](qa.txt) (run on 70bbb909, after main was
  merged; the run before, on 8b71089, had the same results): **0
  failures**. Highlights:
  - The form got `409 maker_consent_needed` with Google's page for the
    project (`sdm.service` and `pubsub` scopes, `access_type=offline`,
    `prompt=consent`, a random `state`); followed as a browser does, it
    ended on `https://www.google.com/?state=…&code=…`. An address with
    another consent's state was refused (`maker_code_wrong`) without
    spending the code; the right one listed 2 devices (`kind`
    `account`).
  - Both added with one consent; the database keeps `nest1.` logins, not
    the secret as typed. Both online once the first Pub/Sub pull answered.
  - Before the opt-in: `409 cloud_video_off`, the console's viewer got 0
    frames, and the fake saw **no** command at all.
  - "Not now", then on: 20 s soaks: 299, 297 and 301 frames at 480×270,
    `connected`, with 988 sound packets on the doorbell's sub (WebRTC,
    the Opus tone as G.711 through the hub; 0 samples concealed), 992 on
    the camera's sub (RTSPS, the AAC tone; 0.07 % concealed), and 819 on
    the doorbell's main, which joins the stream sub started: as with
    Ring's main, Chrome concealed more of its sound (18 %; 20 % the run
    before).
  - The hub stopped both of Google's streams once nobody watched
    (`StopWebRtcStream`, `StopRtspStream`; 49 s after, since Chrome was killed
    and the hub waits for WebRTC to say the viewer is gone; the app's own
    close is faster, `cargo test -p camstead-hub --test nest`); none
    expired unextended.
  - Motion on the camera, a person and a chime on the doorbell arrived
    as `motion`, `person` and `visitor` within ~1 s; the camera's motion
    has Google's event picture (`GenerateImage`); every Pub/Sub message
    was acknowledged.
  - The access token refreshed with the same refresh token; revoked, the
    doorbell went `auth_failed`; `PUT …/password` with `oauth: {}` named
    the consent page again, and its address brought it back online with a
    new token, the owner's answer (on) kept.
  - No client secret, code, token, stream link or media session in the
    hub's log; none in the clear in the database, where the kept login
    (`nest1.`) appears only as the cameras' passwords.

## 2. Tests

- `cd hub && cargo test -p camstead-nest --features fake`: units (the
  consent URL and the pasted address, the kept login's form, devices and
  traits, the stream renewal time, SDM messages, the tracker's pulses and
  threads, Google's answer fixed for str0m, the offer's media order, the
  fake's offer check and RTP packetization) and `tests/driver.rs` (from
  the consent to WebRTC and RTSPS frames and sound in the hub's own media
  sources, the stream stopped and turned off, events, the event picture,
  a camera moved from Phone only, access revoked and allowed again,
  nothing secret logged), `tests/streams.rs` (both kinds kept past an 8 s
  lifetime by extending, a wrong secret, bad names, Google down).
- `cd hub && cargo test -p camstead-hub --test nest`: the same through
  the hub's API.
- `cd app && fvm flutter test test/features/cameras/nest_test.dart
  test/contracts/hub_fixtures_test.dart test/goldens/nest_golden_test.dart`.

## 3. The app on an emulator (demo mode)

`app/tool/lock.sh emulator tool/capture_shots.sh emulator-5624 <out>
integration_test/nest_test.dart`: emulator-5624 (an API 36 x86_64 AVD of
its own, `camstead_nest_api36`), a debug build of this tree with the hub
library built from it (x86_64 only), Lagoon (the default theme), demo
data. The test records the consent page instead of opening the browser,
and puts the demo's address on the clipboard as the owner would copy it.
Results in [`results.txt`](results.txt).

| # | Screen | File |
|---|---|---|
| 1 | Add camera → Google Nest: project, client id and secret, subscription | [app_01_form.png](app_01_form.png) |
| 2 | Allow access on Google: Open Google, the address field | [app_02_consent.png](app_02_consent.png) |
| 3 | The address pasted | [app_03_pasted.png](app_03_pasted.png) |
| 4 | The shared devices to choose | [app_04_nest_devices.png](app_04_nest_devices.png) |
| 5 | Cameras, the Nest camera added ("Garage" with a plain tile under Other cameras: Google gives no picture on demand; the doorbell further down) | [app_05_cameras.png](app_05_cameras.png) |
| 6 | The first live view asks: Video through Google | [app_06_first_view_sheet.png](app_06_first_view_sheet.png) |
| 7 | Turned on: the video plays | [app_07_live.png](app_07_live.png) |

Goldens (Lagoon, Lagoon Night, Sunrise; 1× and 2× text) in
`app/test/goldens/goldens/linux/nest_*.png`: the form and a refused
client, the consent step and a refused address, the first-view sheet, the
sign-in-again sheet.

## What this doesn't settle

- A real Google answer: whether today's str0m reads it after
  `fix_answer` (the fake's is shaped from a January 2025 answer in Home
  Assistant issue 135785), whether Google still wants a host candidate in
  the offer (the hub sends its candidates), and which keyframe requests
  Google honours (the hub asks FIR, then PLI).
- Google's RTSPS servers' real certificates against Mozilla's roots, and
  whether an RTSP stream's link changes on extend (the docs and the
  Python library disagree; the hub keeps its connection either way).
- A battery camera's stream past five minutes (it can't be extended: the
  hub lets it end and opens a new one for the next viewer), real Pub/Sub
  delays and the sandbox's quotas under use.

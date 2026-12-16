# Ring through its cloud (ADR 0061)

Ring has no local video; the hub signs in to the Ring account, gets
snapshots, dings and motion from Ring's cloud, and plays live video
through Ring's WebRTC only once the owner turned it on for the camera.
Everything here ran against fakes: **no real Ring account, device or
token**, never the test camera, never a siren.

## 1. The hub against the fake Ring cloud: `ring_qa.sh`

```
nix develop .#rust -c docs/qa/2026-10-21-ring/ring_qa.sh <out>
```

- `camstead-ring`'s `fake_ring` (`--port 19700`): Ring's OAuth with the
  two-step code (`owner@example.com`, `Fake-ring-pass-1`, code `123456`,
  all made up), refresh tokens that turn over on every refresh, a battery
  doorbell (30) and a spotlight camera (12), snapshots, a location's event
  history, live-view tickets and the signalling WebSocket, whose
  `live_view` starts a str0m sender: ffmpeg's testsrc2 (480×270, 15 fps,
  H.264 Constrained Baseline, looped) and a 440 Hz G.711 tone. It also
  hears two-way talk on the session (Opus or G.711, decoded to 8 kHz;
  played only while its speaker is on, `GET /_fake/talk.wav`) and takes
  `camera_options` (`stealth_mode`) for the speaker.
- Talk (step 6) through the hub's own talk path: the hub's `live_probe`
  (a headless str0m viewer, as the phone) plays sub for 12 s and, with
  `TALK_HZ=600 TALK_SECS=8`, does what the app's Talk button does: `POST
  /v1/live/{id}/talk`, a 600 Hz tone as Opus (48 kHz mono, 20 ms a
  packet) on its WebRTC session, `PUT` every 500 ms, `DELETE`. The hub
  decodes it to 8 kHz (its `TalkDecoder`), and the Ring driver sends it
  into Ring's session; the fake's WAV is checked with ffprobe and a
  Goertzel scan (100 Hz to 3.5 kHz, 50 Hz steps, the middle second) in
  Python.
- A fresh hub built with `--features qa` (`CAMSTEAD_QA_RING_CLOUD` points
  it at the fake; a release build can't), `--no-cloud`, ports 19643
  (API), 19653 (WebRTC), 19683 (console).
- Live view is checked the way the other drivers' QA does: headless Chrome
  on the hub's console (`?soak=<stream>&seconds=20&audio=1`), its last
  second's report (frames decoded, WebRTC state, sound packets).
- Its output is [`qa.txt`](qa.txt) (run on 6e61943, two-way talk, on main's
  e998835, 2026-10-22; before it on 61e43a5 with the same results for steps
  1 to 5 and 7 to 9): **0 failures**. Highlights:
  - Ring asked for its code (`maker_code_needed`, sent to `***00`), a
    wrong code answered `maker_code_wrong`, the account listed 2 devices
    (`kind` `account`), the doorbell was added with one code for the
    whole add, and the database keeps Ring's refresh token, not the
    password.
  - Before the opt-in: `409 cloud_video_off`, the console's viewer got 0
    frames, and the fake handed out **no** live-view ticket.
  - "Not now" (`off`), then on: 20 s soaks of sub and main: 283 and 301
    frames decoded at 480×270, `connected`, 988 and 865 sound packets.
    Chrome concealed 0.07 % of sub's samples and 13 % of main's (main
    joins the session Ring started for sub; 11 to 16 % in every run,
    through the loopback RTSP bridge before and the engine's frame
    source now; not chased further).
  - Ring's one session (sub and main shared it) ended 49 s after the
    last soak: Chrome was killed, so the hub first waited for WebRTC to
    say the viewer was gone; the app's own close ends it in ~15 s
    (`cargo test -p camstead-hub --test ring`).
  - Talk (step 6): the doorbell says `capabilities.talk`; the hub gave
    the probe the speaker (`204` in 140 ms; 6 ms in the run before), took
    15 renewals (none refused) and let go (`204`); the probe sent 400
    Opus frames (8 s) while it played 181 frames. The fake heard 400
    packets as Opus in the probe's own Ring session (no extra session
    for talk: 2 sessions in the run, the soaks' and the probe's), none
    while its speaker was off; Ring's speaker went on, then off
    (`camera_options` `[true,false]`). What it played: 8.0 s of 8 kHz
    mono, its strongest tone **600 Hz**, 1.0 of the sound (RMS 8469).
    Nothing came in the 2 s after the stop, and Ring's session ended
    after, as without talk. The hub's log: `Ring's speaker on=true`,
    `talking into Ring's session codec="opus"`, `talk closed
    samples_sent=64000`, `Ring's speaker on=false`.
  - A ding and a person arrived as `visitor` and `person` events, the
    first within 5.1 s (2.2 s the run before: the event history is
    polled every 5 s).
  - Ring turned the token over and the hub stored the newest; revoked, the
    camera went `auth_failed`; signed in again with a new code it came
    back online.
  - No password, code, token or ticket in the hub's log.

## 2. Tests

| Suite | What |
|---|---|
| `cargo test -p camstead-ring` | the sign-in, code, listing, the kept login, no video before the opt-in (not even a ticket), video and sound through Ring's WebRTC and the camera's frame source into the hub's own media source, one session for main and sub, off ends it, dings and motion, the token turned over and restored, revoked and signed in again, a camera moved from Phone only, no secret in the logs (`tests/driver.rs`); Ring's cloud down and gone, a wrong password (`tests/offline.rs`) |
| `cargo test -p camstead-ring --test talk` | two-way talk: refused before the opt-in (no ticket, no `camera_options`), the speaker on, a 600 Hz tone in 8 kHz PCM out of the fake's speaker as the same tone through Opus, 100 packets in 2 s, none while muted, nothing after stop, the speaker off and the session ended as before; G.711-only and Opus-only answers (talk follows the codec); a viewer's video and sound going on while talking, and its session outliving the talk; video turned off cutting talk at the next packet; a device without a speaker (`onvif_camera`) refused with nothing asked of Ring. Unit: `talk.rs` (Opus every 20 ms on the 48 kHz clock, G.711 160-byte packets, a pause in the timestamps, µ-law), the fake's tone finder and WAV |
| `cargo test -p camstead-hub --test ring` | the same through the hub's API: `maker_code_needed`/`maker_code_wrong`/`choose_channel`, `cloudVideo` `ask` → `off` (kept across a restart) → `on`, `409 cloud_video_off` for live view, recording and talk, no stream registered while off, frames once on, talk on the viewer's session switching Ring's speaker on and off (`talk_not_ready`: the test's viewer has no WebRTC, so no microphone), Ring's session ended after the viewer's `DELETE`, a ding as an event, the newest token stored, off again while watched, revoked and `PUT …/password` with the code; Ring's cloud down: offline, `maker_cloud_down` within 15 s, back online |
| `cargo test -p camstead-core --test fixtures` | (`talk` true since 2026-10-22) `camera_ring.json`, `camera_ring_on.json`, `cloud_video_request.json`, `error_cloud_video_off.json`, `error_maker_code_wrong.json`, `add_camera_request_ring*.json`, `password_request_code.json`, `device_channels_ring.json`, `catalog_ring.json` (the app asserts the same) |

## 3. The app (demo mode, emulator-5620)

Add camera → Other camera → Ring → sign in → Ring's code → the account's
cameras; then the doorbell's first live view asks once, "Not now" leaves
the calm state, its Settings button opens the camera's settings with the
switch, and turning it on brings the video back. The demo hub answers as
the contract says (no hub, no Ring account, no camera).

- **Device:** Android emulator `emulator-5620` (AVD `camstead_ring`, API
  36 `google_apis` x86_64, Pixel 8 profile, `-gpu swiftshader_indirect`;
  it starts with `ANDROID_AVD_HOME=~/.config/.android/avd`).
- **Build:** debug, this branch, `integration_test/ring_test.dart`
  (the bundled hub library isn't used in demo mode).
- **Result:** `All tests passed!` (60 s, again after the merge with ADR
  0060); its checks are in [`app_results.txt`](app_results.txt).
- **Theme:** Lagoon (the default), 1× text.
- **Captured with:** `tool/lock.sh emulator tool/capture_shots.sh
  emulator-5620 <out> integration_test/ring_test.dart` (from `app/`,
  inside `nix develop`); `adb exec-out screencap` on each `CAMSTEAD_SHOT`
  line.
- Goldens of the same screens (Lagoon, Lagoon Night, Sunrise; 1× and 2×
  text): `app/test/goldens/goldens/linux/cloud_video_*.png` (the sheet,
  the calm state for the owner and for a member, the settings, the sign-in
  form and its refusal, the code step and its refusal).

| # | Screen | File |
|---|---|---|
| 1 | Sign in to Ring: email and password | `app_01_sign_in.png` |
| 2 | Enter Ring's code ("Ring sent a code to ***00") | `app_02_code.png` |
| 3 | The Ring account's cameras to choose | `app_03_ring_cameras.png` |
| 4 | The cameras, with the two Ring cameras | `app_04_cameras.png` |
| 5 | First live view: "Video through Ring", Turn on / Not now | `app_05_first_view_sheet.png` |
| 6 | Not now: "Ring video is off", Settings | `app_06_not_now.png` |
| 7 | Camera settings: the "Video through Ring" switch, off | `app_07_settings_switch.png` |
| 8 | The switch on | `app_08_settings_on.png` |
| 9 | Back on live view: the video plays | `app_09_live.png` |

## Not verified

- A real Ring account and devices: Ring's real OAuth answers, its device
  list's shapes beyond ring-client-api's types, its media server's SDP
  (BUNDLE, codecs, candidates), battery cameras' wake time, and whether
  `dings` show in the event history as fast as the poll assumes.
- Two-way talk on a real device: which codec Ring's answer picks (our
  offer lists G.711 first; the talk follows the answer), whether
  `stealth_mode: true` switches the speaker off again (neither reference
  sends it), whether a real device plays mono Opus (ring-client-api sends
  stereo), and the app's Talk button with a Ring camera (it follows
  `capabilities.talk`; no device journey was run).
- Ring's Firebase pushes (polled instead).

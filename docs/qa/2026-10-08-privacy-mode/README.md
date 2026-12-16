# Privacy mode — 2026-10-08

## Hardware (the test E1 Pro, fw 3.1.0.4417)

Dev hub (`hub/.data`, built from this change) against the camera at
192.0.2.157, driven through the real HTTPS API by a temporary member device
("Privacy QA", unpaired afterwards) with [`privacy_qa.sh`](privacy_qa.sh).
Its output is kept out of git.

| Check | Result |
|---|---|
| Capability read (Baichuan 574 on channel 0) | `privacy: true`, state off |
| `PUT …/privacy {"on":true}` | 200 in 0.10 s, status `privacy`; the camera's cmd 623 push 50 ms later |
| Snapshot / live / manual recording while private | 409 `privacy` each |
| RTSP while private (12 s) | no connection attempts |
| `PUT …/privacy {"on":false}` | 200 in 0.11–0.16 s, status `online` |
| Video after waking | run 1: 11 s (RTSP 404 ×2, backoff 1/2/5 s); run 2, with fast wake retries: **6.6 s** (404 ×3, then streaming) |
| Final state | privacy off (as found) |

The camera also pushes 623 with the current state on every subscription.
Detection suppression is covered by the hub API tests
(`privacy_mode_closes_video_and_follows_the_camera`).

### App against the real hub (emulator)

`integration_test/privacy_real_hub_test.dart` on the emulator below, paired
with a fresh link from the dev hub; it leaves privacy off and unpairs itself.
No screenshots (real frames). Three runs:

| Run | First frame | Privacy on → panel | Hub closed the app's viewer | Privacy off → video |
|---|---|---|---|---|
| 1 | 1272 ms | 881 ms | yes (`viewers_closed=1`) | — (stopped at a snapshot assertion: byte responses lost the hub's error code; fixed in `api_errors.dart`) |
| 2 | 1244 ms | 843 ms | yes | 9973 ms |
| 3 (with one retry after waking) | 1241 ms | 1603 ms | yes | 7955 ms |

Waking takes 6–10 s on this camera, close to the app's 12 s first-frame
limit, so the live view retries once when the first attempt after waking
fails (`live_cubit_test`: "waking: a failed first attempt is retried once").

## App (demo mode)

Android emulator `camstead_api36` (Pixel 8 profile, API 36 `google_apis`
x86_64, headless, swiftshader), debug build from this tree, Flutter 3.47.5.
Captured with
`make screenshots DEVICE=emulator-5556 SHOT_TARGET=integration_test/privacy_shots_test.dart SHOT_OUT=../docs/qa/2026-10-08-privacy-mode`
inside `nix develop`. Demo pictures only.

| # | Screen | Lagoon | Lagoon Night | Sunrise |
|---|---|---|---|---|
| 01 | Live view, privacy switch off | [01](lagoon_01_live.png) | [01](lagoon_night_01_live.png) | [01](sunrise_01_live.png) |
| 02 | Privacy on: panel instead of video | [02](lagoon_02_privacy_on.png) | [02](lagoon_night_02_privacy_on.png) | [02](sunrise_02_privacy_on.png) |
| 03 | Cameras grid while asleep | [03](lagoon_03_grid_asleep.png) | [03](lagoon_night_03_grid_asleep.png) | [03](sunrise_03_grid_asleep.png) |
| 04 | Turned off from the panel: live again | [04](lagoon_04_awake.png) | [04](lagoon_night_04_awake.png) | [04](sunrise_04_awake.png) |

Goldens (1× and 2× text, three themes): `app/test/goldens/goldens/linux/camera_view_privacy.png`
and `cameras_privacy.png`.

## Not covered

- A physical phone (no phone was attached this session) and iOS.
- A change made in the Reolink app (the hub's own switch produces the same
  623 push the hub follows).

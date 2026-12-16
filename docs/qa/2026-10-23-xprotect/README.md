# Milestone XProtect (2026-10-23)

ADR 0098. The hub's `xprotect` driver against fakes of our own
(`camstead-xprotect --features fake`) with test patterns; never a real
XProtect server, account or camera, never the test camera.

## The hub, against the fake API Gateway

From the repo root, in `nix develop .#rust`:

```text
nix develop .#rust -c docs/qa/2026-10-23-xprotect/xprotect_qa.sh <out>
```

It writes `<out>/xprotect.txt` (PASS/FAIL lines) and keeps its logs in
`private/` here (gitignored). It uses `../2026-10-23-bridges/lib.sh`: a
fresh hub and its owner, the 20 s soak in headless Chrome (`SOAK_SECS`),
the hub's headless viewer (`live_probe`), and the checks that nothing
secret reached the hub's log or its cameras' stored details.

Ports: the fake 20200, the older fake 20201, the hub 20205 (UDP 20206,
console 20207).

Two fakes (`fake_xprotect --tls`, each with its own certificate): a 2025
R2 gateway, and an older one (`--old`) that refuses `deviceId` sessions,
so the hub falls back to `cameraId` (video only). Each has the identity
provider (a basic user by password, a random one per run; a Windows user
`CORP\anna` by NTLMv2 with its MIC checked), the configuration API (Back
yard disabled; Driveway with one stream and no microphone; Front door
with two streams and a microphone), WebRTC sessions whose offers carry no
candidates (only the candidates' endpoint gives them) and send the test
pattern at 10 a second and a 440 Hz Opus tone, and the Events and State
WebSocket with resumable sessions.

What the run checks: a wrong password twice (one reaches the server), the
cameras as channels, the disabled one refused, Front door added by the
basic user (H.264 with sound) and Driveway by the Windows user, both
online, 20 s soaks in headless Chrome (Front door with sound), Front
door's HD at the hub's headless viewer and its XProtect session ending
after the viewer left (the engine's minute, the session's 10 s linger,
then the gateway's), a person, motion and a vehicle as hub events, a live
picture, the events WebSocket dropped and resumed, the older server's
Front door added by `cameraId` without sound and playing, nothing secret
(the password, the Windows password, tokens, NTLM messages) in the log or
database.

Result, 2026-10-23 on 1c350331 and the working tree (`results-xprotect.txt`):
24 PASS, 0 FAIL. Front door's last second of the soak: 198 frames at
320×180, 993 sound packets; HD at the headless viewer: 77 frames and 384
Opus frames in 8 s; the older server's camera: 98 frames in 10 s, no
sound. The fake counted 3 basic tokens, 1 refused, 1 Windows token, 6
sessions (2 left: the warm ones), 129 candidate reads, 6 events sent and
2 resumes.

Tests: `cd hub && cargo test -p camstead-xprotect` (NTLMv2 against
MS-NLMP §4.2.4's values; the driver against the fake: wrong logins once,
channels, video and sound on main and sub, one session for a camera with
one stream, the older server, a Windows user over TLS with the session's
token renewed, events and a resumed session) and `cargo test -p
camstead-hub --test xprotect`.

## The app, in demo mode

`integration_test/xprotect_test.dart` on emulator-5660 (an API 36
`google_apis` x86_64 image, AVD `camstead_xprotect_api36`, started for
this run), a debug build of the working tree on 1c350331 with the hub
library built from the same source (`make native`: arm64, 32-bit ARM and
x86_64), the default theme (Lagoon), screenshots taken by
`tool/capture_shots.sh` when the journey prints `CAMSTEAD_SHOT`. Demo
data only (`DemoXprotect`): no XProtect server.

```text
cd app && tool/lock.sh emulator tool/capture_shots.sh emulator-5660 ../docs/qa/2026-10-23-xprotect/app integration_test/xprotect_test.dart --dart-define-from-file=env/local.json
```

Result, 2026-10-23: the journey passed (`app/results.txt`). The search
finds "XProtect" (Milestone's alias), which opens Milestone's line.

| # | Screen | File |
|---|---|---|
| 1 | XProtect's form: the server, "XProtect user" and its Windows hint | `app/01_xprotect_form.png` |
| 2 | A wrong password, refused under the password field | `app/02_xprotect_refused.png` |
| 3 | A Windows user (`CORP\anna`): the system's cameras, Front door chosen | `app/03_xprotect_cameras.png` |
| 4 | Front door added | `app/04_xprotect_added.png` |
| 5 | A basic user on the same server: Front door added, Driveway offered | `app/05_xprotect_basic_user.png` |
| 6 | The cameras | `app/06_cameras.png` |
| 7 | Front door's live view (the demo's picture) | `app/07_front_door_live.png` |

Goldens (Lagoon, Lagoon Night, Sunrise at 1× and 2× text):
`app/test/goldens/goldens/linux/add_camera_xprotect_server.png`,
`add_camera_xprotect_cameras.png` (`test/goldens/xprotect_golden_test.dart`).

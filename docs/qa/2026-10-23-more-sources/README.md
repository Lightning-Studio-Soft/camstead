# go2rtc's other sources (2026-10-23)

ADR 0090 (ESeeCloud's newer stream), 0091 (GoPro), 0092 (Flussonic Media
Server), 0093 (Creality K2 printers), 0094 (Roborock vacuums' cameras);
0095 to 0097 for what wasn't built (Ivideon, Yandex, the rest of go2rtc's
sources). One script per built source, each against fakes of our own
(`--features fake`) with test patterns; never a real device, server or
account, never the test camera, never a command that moves a vacuum.

From the repo root, in `nix develop .#rust`. Each script writes
`<out>/<source>.txt` (PASS/FAIL lines) and keeps its logs in `private/`
here (gitignored). They use `../2026-10-23-bridges/lib.sh`: a fresh hub
and its owner, the 20 s soak in headless Chrome (`SOAK_SECS`), the hub's
headless viewer (`live_probe`, checked with ffprobe), and the checks that
nothing secret reached the hub's log or its cameras' stored details.

| Source | Script | Ports |
|---|---|---|
| ESeeCloud's newer stream | `eseecloud_qa.sh <out>` | 20000–20007 |
| GoPro | `gopro_qa.sh <out>` | 20010–20017 |
| Flussonic Media Server | `flussonic_qa.sh <out>` | 20020–20027 |
| Creality K2 | `creality_qa.sh <out>` | 20030–20037 |
| Roborock (hub built with `--features qa`) | `roborock_qa.sh <out>` | 20040–20047 |

Each run's own output, kept: `results-<source>.txt`. Runs of 2026-10-23:
ESeeCloud, Flussonic, GoPro and Creality on 6648c90a and the working tree
(the GoPro and Roborock stream fix, c71fced1, already in it for GoPro and
Creality); Roborock on c71fced1 and the working tree (the revoked sign-in,
bee99218, and the candidates' check). GoPro and Roborock again on 1c350331
and the working tree with the media engine's idle-stream fix (ADR 0099:
unwatched streams stop on single-stream cameras too): 0 failed each, the
webcam and the vacuum's camera stopped once nobody watched; their
`results-*.txt` are those runs.

## ESeeCloud's newer stream (ADR 0090)

`fake_bubble --livestream --chunked` as a camera that doesn't speak
bubble: `/livestream/11` H.265 and `/12` H.264 with an A-law tone, its
body chunked, `/snapshot`. A fresh hub: a wrong password twice (one
reaches the camera), the camera added by the `eseecloud` preset (bubble
tried first, then the newer stream), online, a 20 s soak with sound in
headless Chrome (the sub), the H.265 main at the hub's headless viewer,
its picture, nothing secret in the log or database. No events: the
stream has none.

Results: 9 PASS, 0 FAIL. The sub's last second: 199 frames at 320×180,
996 sound packets; the main: 108 H.265 frames in 10 s, `hevc,320,180`.

## GoPro (ADR 0091)

Two fakes (`fake_gopro`): a HERO12 whose webcam streams MPEG-TS over UDP,
and an older camera with no webcam (501), whose preview plays (H.265, as
HERO13's). A fresh hub (`CAMSTEAD_GOPRO_UDP_PORT`): both added by the
`gopro` preset with no login, online from their status, nothing streamed
while nobody watches, a 20 s soak in headless Chrome (the HERO12), the
preview's H.265 at the hub's headless viewer, the webcam kept awake while
it streamed and stopped once nobody watched, only the Open GoPro calls
the driver names (never the shutter or a setting), no login stored. No
sound or events: GoPro sends none.

Results: 12 PASS, 0 FAIL. The webcam's last second: 198 frames at
320×180; the preview: 164 H.265 frames in 15 s.

## Flussonic Media Server (ADR 0092)

The fake (`fake_flussonic --tls`, its own certificate): the API behind
Basic auth, its streams two to a page, MSE-LD with the test pattern and
an AAC tone, previews, episodes. A fresh hub: a wrong login twice (one
reaches the server), the streams as channels, the disabled one refused,
Front door (H.264, AAC) and Garage (H.265) added, online, a 20 s soak with
sound in headless Chrome, Garage at the hub's headless viewer, a face as a
person and a vehicle as hub events, a preview, the server's sessions
dropped and the hub playing again, nothing secret in the log or database.

Results: 16 PASS, 0 FAIL. Front door's last second: 198 frames at
320×180, 995 sound packets; Garage: 168 H.265 frames in 15 s.

## Creality K2 (ADR 0093)

The fake (`fake_creality`): the page on its port, the base64 offer and
answer with the K2's quirks (an extra payload type, Google's fmtp lines),
the test pattern over WebRTC. A fresh hub: the hub's own console as a
"printer" refused, the printer added by the `creality` preset with no
login, online, a 20 s soak in headless Chrome, every offer video only,
one session for the hub's stream and the soak, no login stored. No sound
or events: the printer's camera has none.

Results: 8 PASS, 0 FAIL. The last second: 198 frames at 320×180; the
fake saw 1 call and no offer with sound.

## Roborock (ADR 0094)

The fake (`fake_roborock`): the cloud's sign-in with its emailed code,
the home's vacuums behind Hawk, an MQTT broker over TLS behind its own
authority, the vacuums' camera commands, the test pattern and an Opus
tone over WebRTC. A fresh hub built with `--features qa`
(`CAMSTEAD_QA_ROBOROCK_CLOUD`, `_CA`): nothing sent without the opt-in,
the code (the address masked; a wrong one refused), three vacuums as
channels, the one without a camera refused, a wrong pattern twice (sent
to the vacuum once), the S7 MaxV added with its pattern, online from the
broker, a 20 s soak with sound in headless Chrome, the camera stopped
after (`stop_camera_preview` once the viewer left), only home-network
candidates sent to the vacuum, only the camera's commands ever sent (no
move, no `get_turn_server`), the stored password the kept `rr1.` login,
nothing secret in the log or database. No events: the camera has none.
A revoked sign-in (the broker refusing the kept keys, then a new code) is
covered by `cargo test -p camstead-roborock` (`a_revoked_sign_in_…`), not
by this script.

Results: 16 PASS, 0 FAIL. The last second: 173 frames at 320×180, 864
sound packets; the hub sent one candidate, `127.0.0.1` (host); the fake
saw one preview and one stop.

## The app, in demo mode

`integration_test/more_sources_test.dart` on emulator-5656 (an API 36
`google_apis` x86_64 image, AVD `camstead_moresources`, started for this
run), a debug build of the working tree on 6648c90a with the hub library
built from the same source (x86_64), the default theme (Lagoon),
screenshots taken by `tool/capture_shots.sh` when the journey prints
`CAMSTEAD_SHOT`. Demo data only (`DemoMoreSources`): no device, server or
account.

```text
cd app && tool/lock.sh emulator tool/capture_shots.sh emulator-5656 ../docs/qa/2026-10-23-more-sources/app integration_test/more_sources_test.dart
```

Result, 2026-10-23: the journey passed (`app/results.txt`). Signing a
Roborock camera in again (its sheet asks for the pattern, then the code)
is covered by `test/features/cameras/more_sources_test.dart`, not by the
journey.

| # | Screen | File |
|---|---|---|
| 1 | GoPro: the address alone, "No login needed" | `app/01_gopro_form.png` |
| 2 | The GoPro added | `app/02_gopro_added.png` |
| 3 | Flussonic: the server and the login in its config | `app/03_flussonic_form.png` |
| 4 | Flussonic's streams to choose (the offline one not offered) | `app/04_flussonic_streams.png` |
| 5 | Roborock: the email, the camera pattern, the opt-in off and refused | `app/05_roborock_opt_in_off.png` |
| 6 | Roborock's emailed code | `app/06_roborock_code.png` |
| 7 | The account's vacuums, the Q7+ (no camera) unticked | `app/07_roborock_vacuums.png` |
| 8 | Creality: the printer's address, no login | `app/08_creality_form.png` |
| 9 | The cameras | `app/09_cameras.png` |
| 10 | The GoPro's live view (the demo's picture) | `app/10_gopro_live.png` |

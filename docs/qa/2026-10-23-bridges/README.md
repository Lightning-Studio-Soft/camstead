# Bridges and the remaining local protocols (2026-10-23)

ADR 0074 (bridges), 0075 to 0078 (Home Assistant, Synology, Frigate,
Blue Iris), 0079 (TP-Link Kasa), 0080 (DoorBird), 0081 (ESeeCloud and
dvr163). One script per source, each
against fakes of our own (and, for Home Assistant, a real Home Assistant
from nixpkgs in a private network namespace); never a real server, camera
or recorder on the LAN, never the test camera.

From the repo root, in `nix develop .#rust`. Each writes `<out>/qa.txt`
(PASS/FAIL lines) and keeps its logs in `private/` here (gitignored).
`lib.sh` holds what they share: a fresh hub and its owner, the 20 s soak
in headless Chrome (`SOAK_SECS`), events, and the checks that nothing
secret reached the hub's log or its cameras' stored details.

| Source | Script | Ports |
|---|---|---|
| Home Assistant | `homeassistant_qa.sh <out>` (part B: `homeassistant_real.sh`, run by it in `unshare -rn`; `home-assistant.nix`) | 19700–19732 |
| Synology Surveillance Station | `synology_qa.sh <out>` | 19740–19747 |
| Frigate | `frigate_qa.sh <out>` | 19750–19759 |
| Blue Iris | `blueiris_qa.sh <out>` | 19770–19777 |
| TP-Link Kasa | `kasa_qa.sh <out>` | 19790–19797 |
| DoorBird | `doorbird_qa.sh <out>` | 19810–19819 |
| ESeeCloud and dvr163 (bubble) | `bubble_qa.sh <out>` | 19830–19837 |

Each run's own output, kept: `results-<source>.txt`.

## Home Assistant (ADR 0075)

A. The fake (`fake_ha`) through a fresh hub: a wrong token twice (one
reaches the fake), the three cameras as channels (one without WebRTC,
refused), the doorbell and the garden camera added and online, 20 s soaks
with sound in headless Chrome (Opus from Home Assistant, A-law in the hub,
Opus to Chrome), a person sensor, a ring (an event entity) and a motion
sensor named after its camera as hub events, a snapshot, the WebSocket
dropped and logged in again, nothing of the token in the log or database.

B. Home Assistant 2026.9.4 (nixpkgs) with the `generic` integration on a
mediamtx test pattern (H.264, an AAC tone) and go2rtc 1.9.14 (nixpkgs) as
its WebRTC provider (`go2rtc: url:`), all in `unshare -rn` with a dummy
link 10.79.0.1: onboarded, a long-lived token made over its WebSocket
(`examples/ha_token.rs`), the generic camera made through its config flow,
a wrong token once, the camera listed with WebRTC, added, a 20 s soak with
sound through Home Assistant's own WebRTC, a motion sensor posted to its
REST API as a hub event, a snapshot through `camera_proxy`, nothing secret
in the log or database.

Results, 2026-10-23 (the working tree at 5b7982d8):

- A: 21 PASS, 0 FAIL. The doorbell's last second: 198 frames, 320×180,
  993 sound packets; the garden's: 199 frames, 994 packets. One WebRTC
  session per camera.
- B: 12 PASS, 0 FAIL. Home Assistant's camera: 166 frames at 640×360 in
  the last second's count, 828 sound packets (AAC turned into Opus by
  Home Assistant's go2rtc, A-law in the hub).

## Synology Surveillance Station (ADR 0076)

The fake (`fake_synology`) with mediamtx as Surveillance Station's RTSP
server: each read login goes to the fake (`authMethod: http`), which
allows only the account with a stream key it handed out and that hasn't
expired. Its live view paths name 192.0.2.10 (the NAS's other network);
the hub must read them at the address typed. mediamtx takes no `=` in a
path, so the fake's paths are `Sms_<id>.unicast` here, where Surveillance
Station's are `Sms=<id>.unicast` (the crate's tests play that form). A
fresh hub: a wrong password twice (one reaches the NAS), the three
cameras as channels (the disabled one refused), the Driveway (H.264, an
AAC tone) and the Garden (H.265, G.711 A-law) added and online, 20 s of
the Driveway in headless Chrome and of the Garden at the hub's own
headless viewer (`live_probe` offering H.265: Chrome here has no H.265
over WebRTC), a motion recording as an event, a snapshot, the NAS's
sessions ended (logged in again, no wrong try), nothing secret in the log
or database.

Results, 2026-10-23: 21 PASS, 0 FAIL (`results-synology.txt`). The
Driveway's last second in Chrome: 189 frames, 896×512, 982 sound packets;
the Garden at `live_probe`: 207 H.265 frames (ffprobe: hevc), 998 Opus
frames; 8 live view paths and 14 RTSP logins, none refused.

## Frigate (ADR 0077)

The fake (`fake_frigate`) on HTTPS with its own certificate, as Frigate's
8971, and mediamtx as go2rtc's restream: each read login goes to the fake
(mediamtx's HTTP auth, relayed by socat from plain HTTP on 19759 to the
fake's TLS), which allows only go2rtc's RTSP login from its config. A
fresh hub: a wrong password twice (one reaches Frigate), the four cameras
as channels (the garage without a restream and the attic turned off
refused), the front door (main 1280×720 and sub 640×360, H.264 with an
AAC tone) and the yard (H.264, G.711 µ-law) added and online, 20 s soaks
with sound in headless Chrome, a person, a car and the front door's motion
from Frigate's WebSocket (one for both cameras), a snapshot, the
WebSocket dropped and opened again (a dog after it), nothing secret in
the log or database (the password, go2rtc's, Frigate's JWTs).

Results, 2026-10-23: 23 PASS, 0 FAIL (`results-frigate.txt`). The front
door's last second: 197 frames, 995 sound packets; the yard's: 199
frames, 998 packets; 12 restream logins, none refused.

## Blue Iris (ADR 0078)

The fake (`fake_blueiris`) and mediamtx as Blue Iris's RTSP server, behind
the same Blue Iris user with a Digest login; the hub runs with
`CAMSTEAD_BLUEIRIS_RTSP_PORT` (Blue Iris serves RTSP on its web port,
which the fake can't). A fresh hub: a wrong password twice (one reaches
Blue Iris, no ban), the cameras as channels (no group, no cycle; the
disabled one refused), the front door and the driveway (H.264, an AAC
tone) added and online, 20 s soaks with sound in headless Chrome, the
front door's motion, an AI alert (a person and a car) on the driveway, a
snapshot, a PTZ preset (button 102), the sessions ended and opened again,
every request with a real User-Agent, nothing secret in the log or
database.

Results, 2026-10-23: 20 PASS, 0 FAIL (`results-blueiris.txt`). The front
door's last second: 189 frames at 1920×1080, 960 sound packets; the
driveway's: 200 frames, 992 packets. The first run had no sound: mediamtx
left `rtptime` out of a PLAY over TCP and the hub turned sound off at
once; it now waits for the third in a row (`hub/agent-notes/media.md`).

## TP-Link Kasa (ADR 0079)

Two fake Kasa cameras (`fake_kasa`) on loopback addresses of their own,
each with its own self-signed certificate, the fixtures' H.264 test
pattern and a µ-law tone, and `get_sysinfo` on its info port: 127.0.0.1
answers in chunks over HTTP/1.0 (as the KD110 and KC401 do), 127.0.0.2
without. The hub runs with `CAMSTEAD_KASA_PORTS` (Kasa's ports are
fixed; the host stays bare). A fresh hub: a wrong TP-Link password twice
(one reaches the camera), both cameras added, named and modelled from
`get_sysinfo`, online, 20 s soaks with sound in headless Chrome, another
client turned away with `503` while the hub watches, nothing of the
password (plain or base64) in the log or database. Kasa has no local
events or pictures: none are checked.

Results, 2026-10-23: 12 PASS, 0 FAIL (`results-kasa.txt`). The chunked
camera's last second: 198 frames at 320×180, 990 sound packets; the
plain one's: 199 frames, 996 packets.

## DoorBird (ADR 0080)

The fake (`fake_doorbird`) and mediamtx as its RTSP on a D10x's paths
(`/mpeg/720p/media.amp` at 1280×720, `/mpeg/media.amp` at 640×480,
H.264 without sound, Basic login with the DoorBird user); the hub runs
with `CAMSTEAD_DOORBIRD_PORTS` (HTTPS tried first on a port with nothing,
then HTTP). A fresh hub: a wrong password twice (one reaches the door
station), the door station added with its 720p path as main and the
basic one as sub, online, a 20 s soak with the API's µ-law sound in
headless Chrome, a press as a visitor event that rang, motion, a
snapshot from `image.cgi`, the hub's headless viewer talking for 8 s (a
600 Hz tone as Opus, µ-law to `audio-transmit.cgi`) and the fake hearing
it, a second between the API's connections, no call outside the five the
driver makes, nothing of the password (or its Basic form) in the log or
database.

Results, 2026-10-23: 16 PASS, 0 FAIL (`results-doorbird.txt`). The last
second: 209 frames at 640×480, 981 sound packets; the fake heard 64000
bytes of µ-law at 600 Hz; the shortest gap between its connections was
1000 ms; no other call.

## ESeeCloud and dvr163 (ADR 0081)

Two fakes (`fake_bubble`): a recorder with four inputs (its XML padded
with `#` to 1024 bytes) and a camera with one (its XML unpadded, H.265
main, H.264 sub), both with the test pattern and an A-law tone. A fresh
hub: a wrong password twice (one reaches the recorder), the preset
answering `choose_channel` with the four inputs, channels 2 and 4 added,
the camera added without a channel (H.265 main, H.264 sub), all online,
20 s soaks with sound in headless Chrome (channel 2, the camera's sub),
the camera's H.265 main at the hub's headless viewer (`live_probe`,
checked with ffprobe), nothing of the password in the log or database.

Results, 2026-10-23: 14 PASS, 0 FAIL (`results-bubble.txt`). Channel 2's
last second: 199 frames at 320×180, 994 sound packets; the camera's sub:
198 frames, 996 packets; its main: 112 H.265 frames in 10 s, `hevc,320,180`.

## The app, in demo mode

`integration_test/bridges_test.dart` on emulator-5648 (an API 36
`google_apis` x86_64 image, started read-only for this run), a debug build
of 24ec5762 with the hub library built from the same source
(x86_64 only), the default theme (Lagoon), screenshots taken by
`tool/capture_shots.sh` when the journey prints `CAMSTEAD_SHOT`. Demo data
only (`DemoBridges`): no server, camera or recorder.

```text
cd app && tool/lock.sh emulator tool/capture_shots.sh emulator-5648 ../docs/qa/2026-10-23-bridges/app integration_test/bridges_test.dart
```

Result, 2026-10-23: the journey passed (`app/results.txt`).

| # | Screen | File |
|---|---|---|
| 1 | Home Assistant: the server and a token, a wrong one refused | `app/01_home_assistant_token_refused.png` |
| 2 | Home Assistant's cameras to choose | `app/02_home_assistant_cameras.png` |
| 3 | Frigate: the server and a Frigate user | `app/03_frigate_form.png` |
| 4 | Frigate's cameras to choose | `app/04_frigate_cameras.png` |
| 5 | TP-Link Kasa: the TP-Link email and password | `app/05_kasa_form.png` |
| 6 | The Kasa camera added | `app/06_kasa_added.png` |
| 7 | DoorBird: its setup line and user | `app/07_doorbird_form.png` |
| 8 | ESeeCloud: admin by default | `app/08_eseecloud_form.png` |
| 9 | The recorder's four inputs, two chosen | `app/09_eseecloud_inputs.png` |
| 10 | The cameras, the new ones among them | `app/10_cameras.png` |
| 11 | The DoorBird's live view, with talk | `app/11_doorbird_live.png` |

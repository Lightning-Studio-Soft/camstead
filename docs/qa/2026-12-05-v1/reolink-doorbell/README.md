# A real Reolink doorbell through the hub and the Linux desktop app (2026-12-05)

A Reolink Video Doorbell WiFi, checked end to end on a fresh hub
(`--no-cloud`, its own ports) and in the Linux desktop app, with a Tapo
C100 on the same hub. Frames, clips, logs and raw replies are kept out of
git (rule 11).

Tools here: `doorbell_hub_qa.sh` (the hub, step by step; its header lists
the steps), `desktop.sh` with `app/integration_test/doorbell_desktop_test.dart`
(the desktop app). The doorbell's login is a `test` user made in the
Reolink app, read from a file outside the repository inside
`app/tool/lock.sh doorbell …`. Nothing here asked the doorbell or the
chime to play a sound, but pressing the button.

## The doorbell

| | |
|---|---|
| Model | Reolink Video Doorbell WiFi (`itemNo` D340W, `type` BELL, hardware DB_566128M5MP_W) |
| Firmware | v3.0.0.6460_2605211897 |
| Power | Wired, no battery: `battery` ability 0; `GetBatteryInfo` and `GetChargeStatus` answer -9 (not supported). Reolink lists 12–24 V AC or 24 V DC for this model; nothing in the API says whether it runs from the doorbell transformer or the plug-in adapter |
| Ports before the hub | Only Baichuan (9000) open: HTTP, HTTPS, RTSP, RTMP and ONVIF off |

## How it was found

Without logging in: it was the host on the LAN with TCP 9000 open. A
passive 50 s listen on UDP 2000, 2015, 2018, 3000, 3702 and 5353 heard
nothing from it. The hub's discovery (`GET /v1/discovery`, 4 s) lists it as
`brand: reolink` with no name or model (it would need a login). In the
desktop app, Add camera listed it 3.2 s after opening, as "Camera · <address>
· Added".

## Adding it

`POST /v1/cameras` (brand reolink, the `test` login): **201 in 4 s**, one
login. What the hub changed on the doorbell, as normal setup: it switched
on the **HTTPS API** and the **RTSP server** over Baichuan. HTTP, ONVIF
and RTMP stayed off. The doorbell's time zone and clock were already right:
the hub wrote no time.

The app's own Add camera wasn't used to add it: for any Reolink it first
tries the factory login (admin, no password; `AddCameraCubit.tryFactoryLogin`),
which this doorbell must never get. The desktop app joined a hub that
already had it.

## Live view, sound and snapshots

| | |
|---|---|
| Sub stream | 640×480 H.264, steady **9.8 fps**, Opus sound in the browser (1216 packets in 25 s) |
| Main stream | 2560×1920 H.264, steady **20 fps**, sound (1129 packets in 25 s) |
| Desktop app | "Live · Standard" 115 ms after opening the camera |
| Snapshot | sub 640×480 JPEG in 295 ms, main 2560×1920 JPEG in 498 ms |

## Fixed: the hub didn't know it was a doorbell

This firmware has no `visitor` in `GetAiState` and no `doorbellVersion`
ability, the two signs the driver looked for, so the hub took it for a
plain camera: no visitor detection, and its sounds without the button's
sound, the visitor tune or the chime. Its doorbell abilities
(`supportVisitorLoudspeaker`, `supportDoorbellLight`) now say it
(the real replies are fixtures in
`hub/crates/camstead-reolink/tests/fixtures/doorbell_*.json`). After: its
detections are motion, person, vehicle, pet and visitor.

## The Reolink Chime

Read through the hub (`GET /v1/cameras/<id>/sounds`) and raw with
`settings_probe … chimes` (`GetDingDongList`, `DingDongOpt` option 2,
Baichuan 486); the two agree:

| | |
|---|---|
| Chimes paired | One, online (`netState` 2); up to 5 can pair |
| Model, version | Not in any reply (the list and option 2 give id, name, state, volume, light) |
| Volume | 4 of 4 |
| Light | On |
| Tunes | visitor (button press): City bird (`musicId` 0, on); person, motion, vehicle, pet: off |

The desktop app's Sounds screen shows exactly this: Speaker 100, Button
sound on, then Chime: Volume 4, Light on, Motion, Person, Vehicle, Pet Off,
Visitor City bird.

**Changing the tune works, from the app and the hub**:
the visitor tune set to Piano key and back to City bird through
`PUT /v1/cameras/<id>/sounds` (200 in 1.7 s and 1.3 s, read back each
time; Baichuan 487), then again from the desktop app's Sounds screen
(the Visitor row's picker: 4.0 s and 4.3 s, the hub read back each, the
row showed it). The chime's raw configuration (486, option 2) afterwards
was byte for byte what it was before. Nothing suggested a write plays a
preview, and none was asked for (never `DingDongOpt` option 4). In the
app: the doorbell's page → Settings → Controls → Sounds ("Volumes, chimes
and tunes"): the chime's volume, light and a tune for each of motion,
person, vehicle, pet and visitor (Off or one of ten melodies).

## A house's own wired chime

A digital wired chime doesn't ring on a press. Reolink's battery
doorbells have a wired-chime setting (Baichuan 483 `machineStateGet`:
`type` none, machine (mechanical), negativeWave or positiveWave (digital)).
It was read once (`settings_probe … hardwired`): this
doorbell answers **status 400**. It has no such setting: it has no
`doorbellVersion` ability either, which is where reolink_aio looks for the
wired chime. `supportDingDongCtrl` 1 is about Reolink's own chime. Reolink's
pages for this model talk only of mechanical chimes (and one support
article says to pair the Reolink Chime instead). So nothing in Camstead or
the API can make a digital wired chime ring with this doorbell; the
Reolink Chime, which does ring, is the way.

## What the app offers for it

Live view: talk (hold), siren (hold), snapshot, record, HD, privacy mode,
detection and recording tiles. Settings: recording, SD card, time lapse,
detection, privacy masks, sound alerts, hub AI, siren, **Sounds** (volumes,
the button's sound, the chime), picture, on-camera settings, users, time,
firmware, network, restart, email, FTP. No light row: the doorbell's own
status light (`supportDoorbellLight`, `GetPowerLed` `eDoorbellLightState`
On) isn't offered. Talk, siren, the button's sound and chime tunes weren't
tried: each plays at the door or on the chime.

## Events, pushes and recording (Away, 24/7 on both cameras)

Both cameras recorded 24/7 (sub, with sound), the hub in Away with a push
sink registered. 24/7 segments decode: the doorbell's 640×480 H.264 with
AAC, the Tapo's 1280×720 H.264 with A-law. Sound alerts were off on both.

| Mode | What was done | Result |
|---|---|---|
| Away | Nothing asked for | The doorbell's own motion, person and vehicle events came through, each with a pushed alert and a clip (H.264 640×480 with AAC 16 kHz) |
| Away | A person in front of the Tapo | Motion and person events, each pushed, with a clip |
| Away | A person at the doorbell | Motion and person events, each pushed, with a clip |
| Away | The button pressed | A **visitor** event, the hub's "doorbell ring" and a push (`kind` visitor, urgency high) 10 ms later; the app writes it as "Someone rang <camera>" |
| Home | The button pressed | The same, its push 5 ms after the event; the only push in Home (Home sends no motion, person or vehicle alerts; a ring goes out in any mode) |

Pushes are end-to-end encrypted to the app's keys; the sink saw each
arrive.

## The Tapo C100 on the same hub

Added with its Camera Account (preset tapo, ONVIF): 201 in 5 s, detections
motion and person. With nobody in view every pull is empty (`messages=0`,
a 2026-byte reply; no first states either). With a person in view it sent
`tns1:RuleEngine/CellMotionDetector/Motion` (`IsMotion`) and
`tns1:RuleEngine/PeopleDetector/People` (`IsPeople`), rule
`MyMotionDetectorRule` / `MyPeopleDetectorRule`, and the hub made motion
and person events from them: the events the
[Tapo run](../../2026-12-04-v1/tapo/README.md) didn't get. Two quirks:
every message says `Initialized`, never `Changed`; and the camera repeats
the state, one message per pull, as fast as the hub pulls (636 pulls with a
message in about two minutes). The hub read them correctly, one event each.
It now logs each notification's topic, items and readings, and each pull's
size, at debug. A hub restart cost the Tapo about 40 s of RTSP (describe
timed out twice) before it came back. It also dropped off once on its own
(36 s: no frames, its ONVIF pull timed out) and came back, 24/7 picking up
again.

## Not verified

- Talk, the siren, quick replies and a chime test ring: each makes a sound
  at the door or on the chime.
- The doorbell's status light: Camstead doesn't offer it.

## Checks

- `hub`: `make check` (fmt, clippy, tests): 1904 passed, 0 failed.
- `app`: `make check`: "No issues found!", then "+2934: All tests passed!".
- The live soak on the doorbell's sub stream (headless Chrome, with sound):
  1605 s, 10 fps, no stalled second, 80,424 audio packets (stopped early
  at the end of the run; the browser counted 2318 dropped frames).
- After the run: both cameras removed from the QA hub, the hub stopped. The
  doorbell keeps the HTTPS API and RTSP server the hub turned on (any hub
  turns them on again when it connects); nothing else on either camera was
  changed, and the chime's tune is back to City bird.

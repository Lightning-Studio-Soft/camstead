# PTZ presets, guard and patrol; siren and light settings (2026-10-17)

Reolink parity rows "PTZ settings", "Siren" and "Light"
(`docs/FEATURE_PARITY.md`; `contracts/hub-api.md` → PTZ presets, guard
and patrol; Siren settings; Light settings).

- **Camera:** the test Reolink E1 Pro ("E Series E330", fw
  v3.1.0.4417_2412122130), reset (admin, empty password).
- **Every camera step held the shared lock** (`app/tool/lock.sh camera`),
  one request at a time.
- **Never a sound:** no `AudioAlarmPlay`, no siren command, no test play;
  the siren's alarm switch was read and never turned on.
- **Raw replies** are kept out of git: `original.json` (the camera as
  found), `before.json`, `after.json`, the probe logs.

## Screens

Golden renders (`app/test/goldens/ptz_siren_light_golden_test.dart`, plus
the camera settings and live view goldens they changed): demo mode, the
Linux golden renderer, Lagoon, Lagoon Night and Sunrise at 1× and 2×
text. No camera frames.

| # | Screen | File |
|---|---|---|
| 1 | Camera settings: Pan and tilt, Siren, Floodlight rows (a camera without them) | `01_camera_settings.png` |
| 2 | Pan and tilt: presets, guard, patrol, tracking, calibration | `02_ptz_settings.png` |
| 3 | Pan and tilt on a camera with none of them (each says so) | `03_ptz_settings_bare.png` |
| 4 | Patrol stops sheet | `04_ptz_patrol_sheet.png` |
| 5 | Live view: presets under the joystick | `05_live_presets.png` |
| 6 | The presets strip (Guard, presets, Add) | `06_preset_strip.png` |
| 7 | Siren: alarm switch, volume, plays, when each detection sounds it | `07_siren_settings.png` |
| 8 | A detection's week (tap or drag the hours) | `08_siren_schedule.png` |
| 9 | Siren on a camera with no settings of its own (plays only) | `09_siren_plays_only.png` |
| 10 | Floodlight: brightness, mode, triggers, how long it stays on | `10_light_settings.png` |
| 11 | Floodlight on a schedule | `11_light_schedule.png` |
| 12 | A camera without a floodlight | `12_light_unsupported.png` |

## What the E1 Pro has (ability flags, `GetAbility`)

```
ptzCtrl 1, ptzType 3 (pan/tilt), ptzPreset 1, ptzPatrol 0, ptzTattern 0,
aiTrack 1, supportPtzCalibration 1, supportPtzCheck 1, supportGuardPointImage 1,
alarmAudio 1, supportAudioAlarm 1, supportAudioAlarmEnable 1, supportAudioAlarmSchedule 1,
floodLight 0, supportFLswitch 0, supportFLSchedule 0, supportFLKeepOn 0, supportFLIntelligent 1
```

So, in `capabilities`: `ptz {pan, tilt, presets, guard, tracking,
calibrate}` (guard: GetPtzGuard answers with a ranged return time),
`siren`, `sirenSettings`; no `patrol`, no `light`, no `lightSettings`.

The firmware answers GetPtzPatrol (six empty "cruise" patrols), GetWhiteLed
(brightness 85, mode 1, 18:00–06:00, people and pets) and the Baichuan
floodlight task (cmd 289: duration 180 s, brightness 1–100, two schedules)
with placeholders although it has neither: support follows the flags,
never a reply. Patrol and the floodlight were therefore not exercised on
it; they're covered by the hub API tests on the fake driver
(`hub/crates/camstead-hub/tests/api.rs`), unit tests on reolink_aio's
shapes and these placeholder replies (`camstead-reolink/src/{ptz,light}.rs`),
the demo hub and the goldens. Calibration (`PtzCheck`: the camera turns to
its limits and back) was not run on the test camera.

## Driver round trip on the camera

```
cd hub && cargo build -p camstead-reolink --example ptz_siren_light_probe
CAM_PASS= ../app/tool/lock.sh camera target/debug/examples/ptz_siren_light_probe <camera> ../docs/qa/2026-10-17-ptz-siren-light/private roundtrip
```

Second run (the first one is under "What went wrong"), as printed:

```
start position: (5201, 577)
presets:
  saved PtzPreset { id: 0, name: "Camstead QA" } at (5201, 577)
  turned right to (6670, 577)
  renamed PtzPreset { id: 0, name: "Camstead QA 2" }, the camera at (5201, 577) ((0, 0) from where it was saved)
  turned right to (6438, 577)
  went to the preset: (5201, 577), (0, 0) from where it was saved (back)
  listed: [PtzPreset { id: 0, name: "Camstead QA 2" }]
  deleted; listed: []
guard:
  return time 60 -> 70 (read back; enabled false, set false)
  put back: 60 s
tracking:
  auto tracking: Some(Bool(false))
  on, read back: Some(Bool(true))
  off, read back: Some(Bool(false))
patrol: ptzPatrol ver 0; skipped (its GetPtzPatrol reply is a placeholder)
siren settings:
  volume 90 -> 85 and Sunday 03:00 for motion 1 -> 0 (read back; alarm still Some(false))
  put back: volume Some(90)
light (read only): mode Motion of [Off, Motion], brightness Some(85), schedule Some("18:00-06:00"), triggers ["person=true", "pet=true"], duration Some((180, 30, 900))
position:
  at (5201, 577), going to (5201, 577)
  end position: (5201, 577) (start (5201, 577))
configuration: after.json is exactly before.json
PASS
```

- **Presets:** the camera went back to the preset to the exact motor step
  (pan 5201, tilt 577), after a turn of 1237 steps.
- **Guard:** only its return time changed. Saving a guard position can't
  be undone (`bexistPos` stays 1), and an enabled guard turns the camera
  by itself, so neither was done on the test camera.
- **Siren:** the volume and one hour of motion's schedule changed, read
  back and restored; the alarm switch stayed off.
- **The restore diff:** `original.json` (the camera as found, before the
  first run), `before.json` and `after.json` are byte-identical: the 64
  preset slots (names `pos1`…`pos64`, all off), the guard, the placeholder
  patrols, GetAiCfg, GetAudioAlarmV20, GetAudioCfg, GetWhiteLed and the
  Baichuan replies 190, 332, 264 and 289.
- **The camera's position:** put back to the exact step with the probe's
  `home 5201 577` (16 pulses of 5–20 ms at speed 1).

## What went wrong first

1. **A saved preset read back as missing.** `SetPtzPreset` answered, the
   next `GetPtzPreset` still showed slot 0 empty, and the save reported
   `setting_changed`; a later read showed the preset. The driver now reads
   back up to 8 times, 0.5 s apart (presets and guard). The slot was put
   back from `original.json` (`… ptz_siren_light_probe … undo original.json`:
   `slot 0 back to {"channel":0,"enable":0,"id":0,"imgName":"","name":"pos1"}`).
2. **Renaming moved the preset.** Renamed after a turn to (6418, 577),
   the preset then went to (6418, 577), not where it was saved:
   `SetPtzPreset` saves the name with the current position. A rename now
   turns to the preset first and renames it once the motors stop (the
   second run: renamed at 0 steps from where it was saved, then back at it
   exactly). Documented in `contracts/hub-api.md` (the app says "The camera
   turns to it first").
3. **Pulses don't land on a step.** Turning back by short pulses after
   the first run left the camera at 5136; a 20 ms pulse at speed 1 moves
   it 18–88 steps. The round trip now gets back with the preset (exact),
   and `home` keeps pulsing (5 ms near the target) until it lands.

## Through a fresh hub's API

```
cd hub && cargo build -p camstead-hub && cd ..
CAM_PASS= nix develop .#rust -c app/tool/lock.sh camera docs/qa/2026-10-17-ptz-siren-light/hub_api_qa.sh docs/qa/2026-10-17-ptz-siren-light/hub_api <camera>
```

[`hub_api/hub_api.txt`](hub_api/hub_api.txt), with the capabilities and
the JSON read before each change next to it:

```
camera E1 Pro v3.1.0.4417_2412122130
ok    capabilities.ptz: presets, guard, tracking, calibrate; no patrol
ok    capabilities.sirenSettings, no floodlight
GET ptz/presets: {"presets":[],"maxPresets":64,"maxNameLength":31}
position at the start: [5201,577]
POST ptz/presets: {"id":0,"name":"Camstead QA hub"}
ok    the preset is listed
turned right to [6435,577]
ok    it turned
ok    go to the preset (204)
at the preset: [5201,577] (saved at [5201,577])
ok    back within 12 steps
ok    delete it (204)
ok    the list is as before
GET ptz/guard: {"enabled":false,"returnAfter":{"max":300,"min":10,"value":60},"revision":"4ec9bceb229066cc","set":false}
ok    switching it on without a position is refused (400)
ok    read back: return after 70 s
ok    guard put back: GET equals before
ok    patrol: 409 (ptzPatrol ver 0)
ok    light settings: 409 (no floodlight)
GET siren-settings: {"enabled":false,"volume":{"max":100,"min":0,"value":90},"plays":{"max":10,"min":1,"value":2},"schedule":[{"kind":"motion","hours":168},{"kind":"person","hours":168},{"kind":"pet","hours":168}]}
ok    plays 11 is refused (400)
ok    read back: plays 3, the camera's part as it was
ok    read back: volume 85
ok    siren put back: GET equals before (revision too)
position at the end: [5201,577]
hub log lines with an error: 0
0 failure(s)
```

Then, with the hub gone, the probe checked the camera against the
reading from before any of this:

```
… ptz_siren_light_probe <camera> …/private undo original.json   → presets: as saved
… ptz_siren_light_probe <camera> …/private/final read            → position: (5201, 577)
cmp private/final/before.json private/original.json                   → identical
```

A deleted preset slot gets its factory name (`pos1`) back by itself: the
undo had nothing to write.

## Not verified on hardware

- **Patrol:** the E1 Pro has none. The fake driver, reolink_aio's
  PtzPatrol shape with the E1 Pro's ranges, the demo hub (a demo living
  room with a patrol in the goldens) and the screens cover it.
- **Floodlight settings:** the E1 Pro has no floodlight. Its placeholder
  WhiteLed and floodlight task replies are the unit tests' shapes
  (`camstead-reolink/src/light.rs`); the hub API test drives the fake.
- **Calibration** turns the camera to its limits: not run on the test
  camera.
- **The guard turning back** after its time, and `setHere`: not done on
  the test camera (a saved guard position can't be forgotten; an
  enabled guard turns the camera on its own).
- **The siren's alarm switch** stayed off; nothing was sounded.
- **ONVIF presets and home position:** not wired. ONVIF preset tokens are
  strings (the hub's ids are numbers), `SetPreset` with a token moves the
  preset to the current position, and the home position has no return
  timer: ONVIF still goes to a preset by number, and reports the rest
  unsupported.

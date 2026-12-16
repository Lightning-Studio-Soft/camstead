# Detection settings and privacy masks — 2026-10-17

The first Reolink parity gap: which
detections are on, their sensitivity, zones, delays, object sizes and
times of day, and privacy masks, end to end (driver, hub API, contracts,
app). Contract: `contracts/hub-api.md` → Detection settings, Privacy masks.

Hardware: the test Reolink E1 Pro ("E Series E330", fw
v3.1.0.4417_2412122130), reset (admin, empty password). Every camera
command ran under the shared lock (`app/tool/lock.sh camera …`), one
request at a time; no siren. Raw replies and the camera's pictures are
kept out of git.

## What the E1 Pro has (read with `action: 1`)

| Kind | Switch | Sensitivity | Delay | Zone | Object size | Times of day |
|---|---|---|---|---|---|---|
| Motion (`GetMdAlarm`) | none (always on) | `sensDef` 1–50, counting down (shown 51 − value: 41) | — | 90 × 50 (`scope.table`, maxLen 12999) | — | 4 periods (`newSens.sens`: enable, begin/end hour:min, own sensitivity), all off |
| Person (`GetAiAlarm people`) | `GetAiCfg` `AiDetectType.people` = 1 | 0–100 (60) | `stay_time` 0–8 s (0) | 90 × 50 (`scope.area`) | `min/max_target_width/height` 0–1 (0, 0 = no limit) | — |
| Pet (`GetAiAlarm dog_cat`) | `AiDetectType.dog_cat` = 0 | 0–100 (60) | 0–8 s (0) | 90 × 50 | as person | — |
| Vehicle | `AiDetectType.vehicle` = 1, but `GetAiState` `support` 0 and no `supportAiVehicle`: not listed | | | | | |
| Masks (`GetMask`) | `enable` boolean | | | | | up to 4 areas (`maxAreas`), none set (`area: null`) |

- Abilities: `alarmMd`, `supportMd`, `mask`, `shelterCfg`, `supportAi*`
  (`Sensitivity`, `StayTime`, `TargetSize`, `DetectConfig`, `People`,
  `DogCat`, `Animal`) → `capabilities.detectionSettings` and
  `privacyMasks`.
- `GetAlarm` (older firmware's motion) answers `-9 not support`.
- A mask's block is in the `screen` the writer sends (any size; the camera
  keeps it): 0,0,250×500 in 1000×1000 blacked out the left quarter, top
  half of the picture. `area: []` clears back to `null`.
- Target sizes are stored as 32-bit floats (0.9 reads back
  0.8999999761581421).
- One HTTPS request carries all six reads (`HttpApi::batch`): `GET
  /detection` took 514 ms through the hub, a write and its read-back 461 ms.

## Round trips (driver code, `detection_probe`)

```sh
cd hub && cargo build -p camstead-reolink --example detection_probe
CAM_PASS= ../app/tool/lock.sh camera target/debug/examples/detection_probe <camera> \
  ../docs/qa/2026-10-17-detection/private/roundtrip-motion --roundtrip --only motion
# --only person,pet ; --only masks ; --zone-check --stimulus daynight
```

Each setting: changed, read back, put back, then the camera's raw
configuration (`GetMdAlarm`, `GetAiCfg`, `GetAiAlarm` × 3, `GetMask`,
`GetIsp`, values only) compared with the copy taken before
(`private/*/before.json` vs `after.json`).

```text
motion sensitivity: Some(41) -> Some(42) -> Some(41)  ok
motion zone: top row 1111…1111 -> top row 0000…0000 -> top row 1111…1111  ok
motion periods: false 00:00-06:00 41 -> true 00:30-06:00 42 -> false 00:00-06:00 41  ok
raw configuration after the round trip: identical to before

person enabled: Some(true) -> Some(false) -> Some(true)  ok
person sensitivity: Some(60) -> Some(61) -> Some(60)  ok
person delay: Some(0) -> Some(1) -> Some(0)  ok
person zone: top row 1111…1111 -> top row 0000…0000 -> top row 1111…1111  ok
person targetSize: 0-100 % wide, 0-100 % high -> 10-100 %, 0-90 % -> 0-100 %, 0-100 %  ok
pet enabled: Some(false) -> Some(true) -> Some(false)  ok
pet sensitivity / delay / zone / targetSize: the same, each ok
raw configuration after the round trip: identical to before

masks: 0 area(s) off -> 1 area(s) on -> 0 area(s) off  ok
raw configuration after the round trip: identical to before
```

With the mask on, the camera's picture has a black box at 5–25 % across and
down, where it was drawn; with it off, the whole picture again.

## A real detection: a zone that leaves out the picture

`--zone-check` sets motion's zone to no cells, changes the picture, watches
`GetMdState` and the Baichuan alarm pushes, puts the camera's zone back and
changes the picture again.

```text
zone check (daynight): motion with no zone: false; with the camera's zone (4500 of 4500 cells): true; zone restored: true  ok
pan/tilt position after: as before
raw configuration after the zone check: identical to before
```

Run twice, the same each time. The full round trip above was also run in
one go with the final build: every line ok, raw configuration identical.

The stimulus is the day and night setting going to black and white and
back (the picture changes everywhere). A short pan (`--stimulus pan`, right
and back 1.5 s each at speed 16) raised no motion even with the whole zone,
so it can't tell zones apart, and it left the pan motor 3 steps from where
it started.

## Through a fresh hub's API (`hub_api_qa.sh`)

```sh
cd hub && cargo build -p camstead-hub && cd ..
CAM_PASS= app/tool/lock.sh camera nix develop .#rust -c \
  docs/qa/2026-10-17-detection/hub_api_qa.sh docs/qa/2026-10-17-detection/hub_api <camera>
```

[`hub_api/hub_api.txt`](hub_api/hub_api.txt): capabilities on the real
camera, a stale revision `409`, out-of-range `400`, five mask areas `400`,
person sensitivity and zone changed and read back with motion and pets
untouched, one mask area on and read back, both put back and `GET` equal to
`before-*.json` (revisions too). 0 failures, no errors in the hub log.

## Screens (golden renders, demo data)

Rendered by `app/test/goldens/detection_golden_test.dart` and
`organize_golden_test.dart` (camera settings) with the Linux test font
setup; each image has Lagoon, Lagoon Night and Sunrise at 1× and 2× text.
Demo pictures only.

| # | Screen | File |
|---|---|---|
| 1 | Camera settings: Detection and Privacy masks rows (a camera without them: "Not on this camera") | [01_camera_settings.png](01_camera_settings.png) |
| 2 | Detection, the owner (E1 Pro ranges: motion always on with times of day, person, pet) | [02_detection.png](02_detection.png) |
| 3 | Detection, an admin: "Only the owner can change these" | [03_detection_read_only.png](03_detection_read_only.png) |
| 4 | A camera without detection settings | [04_detection_unsupported.png](04_detection_unsupported.png) |
| 5 | Person zone: Draw / Erase, All / Clear, over the picture | [05_zone_editor.png](05_zone_editor.png) |
| 6 | Object size sheet | [06_object_size.png](06_object_size.png) |
| 7 | By time of day sheet | [07_time_of_day.png](07_time_of_day.png) |
| 8 | Privacy masks, two areas, one selected with its corners | [08_privacy_masks.png](08_privacy_masks.png) |
| 9 | Privacy masks, none yet | [09_privacy_masks_empty.png](09_privacy_masks_empty.png) |

## Checks

- Hub: `camstead-core` detection checks and fixtures
  (`detection_fixtures_are_consistent`), `camstead-reolink`
  `detection::tests` (the E1 Pro's shapes, older firmware's `GetAlarm`,
  unknown fields kept, nothing sent without a change, masks reusing old
  areas), `camstead-hub` `detection_settings_and_masks_are_read_by_managers_and_changed_by_the_owner`.
- App: `test/features/detection/` (cubits with bloc_test; painting,
  dragging, resizing, saving, admins, unsupported cameras),
  `test/contracts/hub_fixtures_test.dart`, the goldens above.

## Not covered

- Other models: NVR and Home Hub channels (the code sends `channel`; not
  on hardware), battery cameras' PIR, firmware with only `GetAlarm`
  (unit-tested from reolink_aio's shapes), the newer AI models reolink_aio
  reads over Baichuan (`ai_yolo`), kinds the hub doesn't name (face,
  package).
- A phone journey on a device (goldens and widget tests only, as asked).
- ONVIF and RTSP cameras answer `unsupported`; external drivers' protocol
  has no detection settings yet.

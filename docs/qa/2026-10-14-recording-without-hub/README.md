# Recording without a hub (2026-10-14)

ADR 0033: a Reolink camera can record 24/7 by itself, without a hub.

**Captured:** no device for the frames. They are the Lagoon 1× panels of
the goldens (demo data; `app/test/goldens/`, Lagoon, Lagoon Night and
Sunrise, 1× and 2× text). The switch itself was run on the test camera
(below).

| # | Screen | File |
|---|---|---|
| 1 | The camera's Camera recording settings: "Record around the clock" | `01_camera_recording.png` |
| 2 | Phone only, cloud recording or clip storage: the camera's own card first, then a hub | `02_needs_a_hub_card.png` |

## On the test camera

Reolink E1 Pro, fw 3.1.0.4417, reset (factory login), on the LAN:

```
cd hub && CAM_PASS= cargo run -p camstead-reolink --example controls_probe -- 192.0.2.157 --record-always
```

```
recording: 5 fields, 5 editable
recordAlways: false (editable)
recordAlways after the change: true
recordAlways restored: false
```

Read straight from the camera afterwards (`GetRecV20`): `TIMING` 0 of 168
hours on (as before), `MD` and `AI_PEOPLE` 168 of 168. Event recording
wasn't touched. Before the change, `GetFtpV20` showed the camera offers
FTP with TLS only and a continuous week too, which is the way to cloud
recording without a hub (ADR 0033 §3, not deployed).

## From the app, on a device

The Android emulator (`camstead_api36_b`, API 36) in Phone only with the
same camera, through the app's own path: a long press, Camera settings, On
the camera, Camera recording, the switch. The test reads the camera's own
API between steps. If it stops half way, it puts the week back.

```
cd app && tool/capture_shots.sh <emulator> ../docs/qa/2026-10-14-recording-without-hub/private \
  integration_test/record_always_test.dart --dart-define=CAM_HOST=<camera>
```

```
Camera recording shows "Record around the clock", off
on: the camera says 168 of 168 hours, motion 168 as before
off again: 0 of 168 hours, motion 168
00:36 +1: All tests passed!
```

The frames (`rec_01_off`, `rec_02_on`, `rec_03_off_again`) are in the
gitignored `private/` folder here.

## How it's verified

- `camstead-reolink` `settings::tests::around_the_clock_is_every_hour_of_the_week_or_none`:
  - the E1 Pro's reply shape;
  - on sets all 168 hours and off clears them;
  - motion and the camera's other fields are kept;
  - a mixed week shows "custom", read-only, and can't be flattened;
  - no advertised range means not writable.
- `test/features/cameras/organize_test.dart`, "recording without a hub":
  - the card row leads to the camera's recording settings, for cloud
    recording and for clip storage;
  - it doesn't show for Home & Away.
- Goldens `camera_settings_recording` and `needs_a_hub`.
- `make check`: hub 419 passed, 0 failed; app 1110 passed, analyze clean.

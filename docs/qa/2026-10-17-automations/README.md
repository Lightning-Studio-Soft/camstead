# Automations and time lapse (2026-10-17)

Reolink parity rows "Smart linking" and "Time lapse"
(`docs/FEATURE_PARITY.md`; ADR 0038 and 0039; `contracts/hub-api.md` →
Automations, Time lapse).

- **Hub:** this branch's `camstead-hub` (debug build), fresh data dirs,
  `--no-cloud`, Clip storage set to keep 1 % free (the shared disk is over
  90 % full; hub/AGENTS.md Traps).
- **Owner's camera:** the Reolink E1 Pro ("E Series E330", fw
  v3.1.0.4417_2412122130) at 192.0.2.157, reset (admin, empty password).
  Every camera step held the shared lock (`app/tool/lock.sh camera`), one
  request at a time. **Never a sound:** no siren step and no siren
  command; the Test button skips sirens by design.
- **Frames of a real home** stayed in the gitignored `private/` folder and
  the videos and pictures were deleted after the checks (`private/real`
  keeps only the hub's log, its database and the PATCH answers).

## Screens

Golden renders (`app/test/goldens/automations_golden_test.dart`): demo
mode, the Linux golden renderer, each PNG with Lagoon, Lagoon Night and
Sunrise at 1× (top) and 2× text (bottom). No camera frames.

| # | Screen | File |
|---|---|---|
| 1 | Settings → Automations: each rule's switch, what sets it off, its last run (a failed one marked) | `01_automations.png` |
| 2 | Add: the templates | `02_automations_templates.png` |
| 3 | The When / If / Then builder, a filled rule with the loud siren step | `03_automation_edit.png` |
| 4 | Add a step: every action (email and MQTT off when the hub can't) | `04_automations_add_step.png` |
| 5 | Test: each step's outcome (the siren skipped) | `05_automations_test_results.png` |
| 6 | No rules yet, in Phone only (runs only while the app is open) | `06_automations_empty_phone_only.png` |
| 7 | Camera settings → Time lapse, taking one | `07_timelapse_running.png` |
| 8 | Time lapse, daily, in Phone only | `08_timelapse_daily.png` |

## Test patterns (`automations_qa.sh`)

```sh
nix develop .#rust -c docs/qa/2026-10-17-automations/automations_qa.sh docs/qa/2026-10-17-automations/pattern 3 2
```

mediamtx and three ffmpeg test patterns: Porch (main 1280x720 20 fps,
keyframe 2 s; sub 896x512 10 fps, keyframe 1 s) and Garage (640x360 10 fps,
keyframe 1 s), added as `rtsp` cameras. Output: [pattern/qa.txt](pattern/qa.txt),
the rule as saved, the run, the webhook's payload, the time lapse's
ffprobe, the hub's automation lines.

| Check | Result |
|---|---|
| Rule "Person at the porch": a person on Porch → webhook (secret header) + a 15 s clip on Garage | saved; shown with `hasSecret: true`, the secret never in a reply or the hub's log |
| A simulated person (`/dev/cameras/{id}/simulate/person`, the real event path) | ran 62 ms after it (polled every 250 ms; the hub's log: run, webhook and clip within 3 ms of the event); `webhook ok, record ok` |
| Webhook received | 1 POST, `X-Camstead-Secret` right, `User-Agent: Camstead-Hub/0.1.0`, the payload as `contracts/fixtures/automations/payload.json` |
| A second person 8 s later (cooldown 60 s) | held back ("its cooldown" in the log), no second webhook |
| Garage's clip | titled "Person at the porch", 18.7 s (3.7 s pre-roll + 15 s), 187 frames, ffprobe 18.70 s, decodes clean |
| Test button | `webhook ok, record ok`, cause `test` |
| Time lapse: Porch sub, one frame every 2 s for 3 min at 30 fps | **90 frames** (expected 90), **3.00 s** at 30/1, 896x512, all 90 frames I, no decode error |
| While it ran (30 s in) | 15 frames, `capturing`; in History as `timelapse`, kept, recording; the file so far decodes |
| Afterwards | `durationMs` 3000, kept; not on the timeline |

## The test camera (`real_camera_qa.sh`)

```sh
CAM_PASS= nix develop .#rust -c app/tool/lock.sh camera \
  docs/qa/2026-10-17-automations/real_camera_qa.sh docs/qa/2026-10-17-automations/real 192.0.2.157 10 10
```

Its raw output is kept out of git.

| Step | Result |
|---|---|
| Found | pan/tilt (5201, 577), no presets, day and night `Auto` |
| QA presets | "QA home" (0) at (5201, 577); turned right and "QA away" (1) at (7071, 577); back at QA home: (5201, 577) |
| Rule "Motion → QA away and back" | motion on the camera → webhook, preset QA away, preset QA home after 20 s; cooldown 600 s |
| Stimulus: day and night `Auto` → `Black&White` → `Auto` through the hub's settings API | 5.2 s and 6.8 s per PATCH (the camera's HTTPS), read back `Auto` |
| Real motion event | 13.0 s after the stimulus began (the switch back) |
| The run | started 1 ms after the event; webhook 3 ms after (secret header right, cause `detection motion`); ended 21.2 s later (the 20 s delay); `webhook ok, preset ok, preset ok`, ok |
| Where the camera ended | **(5201, 577)**, to the motor step, where it started |
| Its own turns' motion | merged into the ongoing event: no second event, nothing to hold back |
| Time lapse: sub, one frame every 10 s for 10 min at 30 fps | **60 frames** (expected 60), **2.00 s** at 30/1, 896x512, all 60 frames I, no decode error, 1.5 MB, a thumbnail from the camera |
| Put back | presets `[]` (as found), day and night `Auto`, position (5201, 577), the camera removed from the QA hub; no error in the hub's log |

The reset E1 Pro's sub stream has a keyframe every 4 s (hub/AGENTS.md
Traps), so the sampler took keyframes 10–12 s apart; the count stays one
an interval on average.

`qa.txt`'s line "position 8 s after the run" was printed when the run had
ended (`lastRun` is written after the last step, the turn back): it's the
position after the return. The script now says "when the run ended".

### What went wrong first

The first run stopped at its own check of the day and night
PATCH's answer, which it read as empty, and its exit killed the hub in the
middle of the rule's 20 s wait. The rule had run on a real motion event
(webhook sent, the camera turned to QA away), so the camera was
left at QA away, **(7360, 577)**: the turn to a preset works. Putting it
back: a recovery through the same QA hub found day and night `Auto`,
deleted the QA presets and the time lapse's clip (5 frames, resumed after
the restart), and removed the camera; then the PTZ probe's `home`
(`ptz_siren_light_probe … home 5201 577`, under the lock) pulsed it from
(7360, 577) to (5221, 577) in 80 pulses and to (5201, 577) with one more.
The script now reads the setting back with GET, keeps going whatever a
check finds, and its exit turns the camera to QA home before deleting the
presets.

## Tests with fakes

`cd hub && cargo test -p camstead-hub --test automations` (fake cameras
that record what they're told, a webhook receiver, a UnifiedPush
distributor, an SMTP sink and rumqttd in the test; a fake clock):

- `a_person_at_night_runs_every_step_against_the_fakes`: light on 80 and
  off after 5 s, push (UnifiedPush), email (the hub's mail with its alert
  mail off), a titled clip on the other camera, preset, webhook with its
  secret, MQTT skipped (bridge off), siren (a fake), a delayed preset; held
  while the light is on; the activity log.
- `conditions_and_cooldowns_hold_rules_back`: hours that don't include now,
  a mode condition, a cooldown on the fake clock, a doorbell press, a rule
  switched off.
- `mode_changes_set_rules_off_without_looping`: "everyone left → home" and
  "home → away" each run once; privacy off once per camera.
- `the_api_checks_rules_keeps_secrets_and_tests_without_a_sound`: roles,
  bad rules, the Test button (siren skipped, no fake siren call), secrets
  kept for the same address and dropped for a new one, a refusing
  webhook, a removed camera.
- `an_mqtt_step_publishes_the_run_not_retained`, `time_lapse_settings_start_stop_and_the_daily_one`.
- `camstead-core`: hours across midnight and DST (Paris, both changes),
  the gate (running, cooldown from start and finish, the hub's rate,
  tests), validation, secrets; the time-lapse sampler (keyframes every
  2 s and 4 s, a hole, a restart), the daily start across DST and
  midnight; fixtures in `contracts/fixtures/automations/` and
  `timelapse/` from Rust and Dart.

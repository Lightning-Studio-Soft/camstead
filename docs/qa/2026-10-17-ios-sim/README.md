# Camera settings, automations and recording on iOS: the Simulator against a real camera (2026-10-17)

**Before you run the scripts:** `export MAC=user@mac-host` (the Mac over SSH; the scripts stop if it is unset).

Detection and masks, recording to the hub and History → Day, email and
FTP, PTZ presets, siren and light settings, camera settings in sections,
automations and time lapse, the camera's administration, clip sound,
exports and Download had only widget tests and goldens on Linux. Three
journeys run them on iOS, in Phone only (the hub inside the app), against
a test Reolink E1 Pro.

**All three pass.** They found four app bugs, fixed here:

- History → Day played muted;
- the hub inside the app kept UTC;
- Time lapse never refreshed;
- Record to the hub never refreshed.

**The camera:** every run held the camera lock, and none left a setting
changed (below).

## Setup

| | |
|---|---|
| Simulator | iPhone 17, iOS 27.0 (24A434), light mode, default text size |
| Mac | macOS 26.6, Xcode 27.0 (27A266a), Flutter 3.47.5 (fvm), Rust 1.98.1 |
| Build | debug builds run by `flutter test` through `app/tool/capture_shots.sh` (`simctl` screenshots) |
| Hub library | `tool/build_native.sh ios` on the Mac from the same source (profile `embed`, about 3 min). The Simulator slice is `LC_BUILD_VERSION` platform 7 (iOS Simulator), minimum iOS 15.0. Its 12 `camstead_*` exports are every name the Dart binding looks up |
| Camera | a test Reolink E1 Pro, reset (factory login: admin, empty password), added through Add camera as a new owner would |
| Cloud | none (`CLOUD_URL` unset): no account, no cloud recording row |

The Mac's copy of `app`, `contracts` and `hub` came from `git archive`,
leaving out the files CocoaPods edits there.

## Journeys

The frames show a real camera's picture, so they're kept out of git. The
results below are the last run of each journey, on the final code; the
earlier runs found the bugs and the harness problems listed after them.

### 1. Camera settings, detection, masks, read-only pages (`camera_settings_real_test.dart`)

```text
camera added in 2550 ms
sections: camera (name, groups); recording (hubRecording, card, sdSchedule, timelapse); detection (detection, masks); controls (ptz, siren); delivery (email, ftp); advanced (onCamera, users, time, firmware, network, restart)
rows: name, groups, hubRecording, card, sdSchedule, timelapse, detection, masks, ptz, siren, email, ftp, onCamera, users, time, firmware, network, restart
left out: light hidden, cloud hidden (no cloud in this build); "Some settings aren't on this camera" shown
detection kinds with a sensitivity shown: motion, person (a kind switched off shows only its switch)
person sensitivity 60 -> 61: saved, read back
person sensitivity back to 60: saved, read back
masks as found: off, 0 area(s)
snapshot before: middle 82.2, whole 101.0 (0-255)
mask saved and read back: on, 1 area at 0.35,0.35 0.30x0.30
snapshot with the mask: middle 0.0, whole 92.4
mask removed: off, 0 areas; snapshot middle 84.3
siren settings read: alarm off, schedules 3; nothing played
email read: off
FTP read: off
users read: admin listed
time read: zone row shown
firmware read: v3.1.0.4417_2412122130; check for update: Up to date
network read: mode row shown
01:51 +1: All tests passed!
```

- **The rows** are the E1 Pro's: every row but Floodlight (the E1 Pro has
  none), and no Cloud recording (this build has no cloud). The quiet "Some
  settings aren't on this camera" line is there.
- **Detection:**
  - Pet shows only its switch: it's off on the camera.
  - The step is the slider's increase and decrease actions (what
    VoiceOver does): one step, saved at once.
  - Read back two ways: the page's reload, and the hub's `GET`.
- **Masks:** the middle box (35 % to 65 % each way) is black in the
  camera's own snapshot, measured in the 40 % to 60 % box.
- **Firmware's Check for update** only asks Reolink's servers.

### 2. A preset, an automation's Test, a time lapse (`controls_automation_real_test.dart`)

```text
camera added in 1466 ms
presets as found: 0
preset saved: "QA here" (0)
turned right for 1.5 s
went to the preset (the camera's position is read after the run)
preset deleted: 0 left
rule "Blank": steps push, webhook
test: push skipped (nobody)
test: webhook failed (refused)
rule deleted: 0 left
time lapse started: every 5 s
the page 30 s in: "Taking a time lapse", "5 frames"
time lapse stopped after 72 s, 14 frames
its clip: timelapse true, 466 ms, 344837 bytes, kept true
in History: "Time lapse"
02:47 +1: All tests passed!
```

- **The preset:** the frames show the turn and the way back. The camera
  ended at the pan/tilt position where it started.
- **The rule:** Blank, then a push and a webhook to `127.0.0.1:9` (nothing
  listens there).
  - No siren step, no light step: Test ran nothing loud.
  - The push was skipped ("No phone took it": Phone only has no push),
    the webhook refused.
- **The time lapse:** a frame every 5 s for 72 s is 14 frames, 0.47 s at
  30 fps. It's kept, and History labels it "Time lapse".

### 3. 24/7 to this phone, History → Day, export, Download (`hub_recording_real_test.dart`)

```text
camera added in 2347 ms
as found: events, sub, audio true; camera sends audio true, follows its Record audio true; single stream true
capturing 589 ms after 24/7 was picked
Record audio: on ("Also needs the camera's Record audio")
ok: the page follows the recording: "Recording now"
24/7 for 171 s, then back to events: 3 minutes stored, 5258644 bytes
Day: 1 24/7 run(s); sources hub ok, card ok, cloud off
a tap at 244.5 of 270 px picked TimelineContinuous (the run is 0.53 px wide)
ok: the Day player plays the run (25395 -> 28396 ms)
ok: the minute playing has a sound track (mp4a)
ok: the Day player plays its sound (volume 1.0)
export ready: 126772 ms, 4021708 bytes, audio true, skipped 3 ms
ok: the export says "With sound"
ok: the downloaded export is whole and has a sound track
ok: Download: "Saved to Photos"
03:43 +1: All tests passed!
```

- **Recording:** 24/7 on Standard (a single-stream camera), Record audio
  on (the camera's own Record audio is on). Then back to events, as found.
- **The Day:** the run is about half a pixel wide on the 270 px bar (24
  hours). A tap at its middle picked it, because it's the nearest video
  there.
- **The export:** from the run's first whole wall-clock minute to its end,
  joined on the hub.
- **Download:** "Saved to Photos". The Simulator's library
  (`data/Media/DCIM/100APPLE`) gained one `.MP4` of exactly the export's
  size each run.

## The camera before and after

- **How it's read:** `harness/cam_state.sh`, one request at a time: 30
  commands' values (detection, masks, PTZ, siren, light, recording, email,
  FTP, picture, users, time, network, pan/tilt), before and after each
  run, inside the same lock hold.
- **The digest:** SHA-256 of the sorted JSON. It was identical before and
  after every run but two: in those the camera stopped answering for a
  while (20 s timeouts), some values couldn't be read, and every value
  that was read was equal.

## Bugs found and fixed (app)

| # | What the Simulator showed | Cause | Fix |
|---|---|---|---|
| 1 | History → Day played the 24/7 minute muted, with no way to hear it (player volume 0.0 on a minute with an AAC track) | `TimelinePlayer` set the volume to 0. It predates ADR 0040's sound, and nobody unmuted it | It plays with sound, as History's clip player does. `timeline_player_test.dart` (the fake video platform now records volumes) |
| 2 | After two minutes of 24/7 in the evening, History → Day had no run: card recordings only | A hub's day is `ModeAutomation.timeZone`, UTC until Home & Away saves one, and Home & Away needs a hub at home. So the hub inside the app never got a zone, and an evening west of UTC was already the next day | The hub inside the app gets the phone's zone (`HubZoneSeeder`, ADR 0043) |
| 3 | Time lapse said "Waiting for video · 0 frames" 30 s into a run that had 14 frames by 70 s | `TimelapseCubit` read the time lapse once (the start's answer) and never again | It reads again every 5 s while one runs (`refreshEvery`, from the module; none in tests unless asked). Two bloc tests |
| 4 | Record to this phone said "Waiting for the schedule" through two minutes of 24/7 that stored 3 minutes | The same, in `HubRecordingCubit`. Also, the hub's save answer predates the plan (its recorder takes it a moment later, so a fresh 24/7 reads "not wanted") | It reads again every 5 s while 24/7 or a schedule is on. Two bloc tests. The journey now checks "Recording now" |

## Harness problems (not the app)

- **The slider step:** `tester.getSemantics(find.byType(Slider))` returns a
  parent node without the increase action. The slider's own node is its
  leaf render object's.
- **Sections:** Camera settings builds lazily, so the sections are
  recorded while each row is built.
- **The export's span:** the run starts its minute at least 45 s in, so
  the export always has a whole minute.
- **A slow camera:** its HTTPS answers timed out at 20 s now and then; two
  runs failed on that. In one, the write had reached the camera.
- **A folder instead of a file:** a loop that didn't split its arguments
  gave `flutter test` the whole `integration_test/` folder. Both wrappers
  now refuse anything but one `integration_test/*_test.dart` file.

## Seen, not fixed

- **The masks page keeps its picture after a save.** It loads the camera's
  picture when it opens, so after removing a mask it still showed the
  masked frame, while the camera's own snapshot was clear again.
- **The card's lane said "Card not reachable now"** right after 24/7 in
  2 of the 4 hub-recording runs. The other two read the card's recordings
  at that point.
  - Not 24/7 itself: a probe (not committed) read the card lane 13 times
    before, during and after 2 minutes of 24/7 set through the API, all
    "ok" (about 1 s uncached, 5 ms cached).
  - The embedded hub logs that failure at debug only (it logs at info), so
    the cause is open. The page handles it with its line.
- **A short run is under a pixel on the Day bar.** A tap picks the nearest
  video, which was the run here. With card recordings nearer, only a drag
  would reach it.

## Not run on the Simulator

- **Never done on the test camera:** the siren (its page was only read;
  live view's hold button was never touched), firmware installs, a
  restart or reset, network writes, users or passwords, Secure this
  camera, a time change.
- **Email and FTP:** only read. The camera's sends were checked with the
  Mac's sinks (`docs/qa/2026-10-17-email-ftp`).
- **Photos, through files:** the arrival is checked in the Simulator's
  library files, not in the Photos app. Photos (add only) was granted
  through `simctl privacy`, so the system prompt itself wasn't seen.
- **Push** (Phone only has none here), a real iPhone, HD 24/7 (the E1 Pro
  serves one stream at a time).

## Commands

From the Linux machine, one journey per command, each holding the camera
lock:

```sh
docs/qa/2026-10-17-ios-sim/harness/locked_sim.sh settings integration_test/camera_settings_real_test.dart --dart-define=CAM_HOST=<camera>
docs/qa/2026-10-17-ios-sim/harness/locked_sim.sh controls integration_test/controls_automation_real_test.dart --dart-define=CAM_HOST=<camera>
docs/qa/2026-10-17-ios-sim/harness/locked_sim.sh recording integration_test/hub_recording_real_test.dart --dart-define=CAM_HOST=<camera>
```

- The camera's login: `CAM_USER` and `CAM_PASS` in `locked_sim.sh`'s
  environment. It goes to the Mac on ssh's stdin; there the camera reads
  (`cam_state.sh`, `person_sens.sh`) send it on curl's stdin, and the
  journey gets it as `--dart-define-from-file` (a 0600 file, deleted
  after). Unset, it's admin with an empty password (a reset camera).
- `locked_sim.sh` takes the lock (`app/tool/lock.sh camera`). It starts
  `sim_journey.sh` on the Mac with nohup and polls for its exit file.
- `sim_journey.sh` (on the Mac, in this folder) does four things:
  1. removes the app;
  2. reads the camera and counts Photos;
  3. runs `app/tool/capture_shots.sh <udid> private/<name> <journey>`;
  4. reads the camera and counts Photos again, then diffs.

  Its log is `private/<name>.log`, the results
  `private/<name>/results.txt`.
- `cam_state.sh <out.json> <host>` is the camera read on its own;
  `person_sens.sh <host> [value]` reads (or writes back) person
  sensitivity alone.
- Before the first run: the Simulator's hub library,
  `cd app && tool/build_native.sh ios` on the Mac.
- `capture_shots.sh` grants Photos (add only) as well, so Download needs
  no prompt.

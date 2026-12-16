# Recording to the hub, and one timeline per day (2026-10-17)

ADR 0036, to match the features of Reolink's app. Per camera: off, events, 24/7 or a
schedule (the cloud plans' own), the stream, the days kept; one-minute
segments in the hub's clip store (copied to the storage target like any
clip); gaps stored with their reason; History → Day merges the hub's
clips and 24/7 video, the SD card and cloud clips
(`contracts/hub-api.md` → Recording to the hub).

## Screens

Golden renders (`flutter test`, Linux, alchemist; demo data), the same
files as `app/test/goldens/goldens/linux/`. Each frame shows Lagoon, Lagoon
Night and Sunrise at 1× and 2× text.

| # | Screen | File |
|---|---|---|
| 1 | Camera settings: Recording → "Record to the hub" | `01_camera_settings.png` |
| 2 | Record to the hub: 24/7 on Standard, recording now, a single-stream camera (no HD to pick) | `02_hub_recording_continuous.png` |
| 3 | A schedule (nights) on HD, waiting for video: "No video from the camera · Since 4:14 PM" | `03_hub_recording_schedule_waiting.png` |
| 4 | Phone only: "Record to this phone", "Records only while Camstead is open" | `04_hub_recording_phone_only.png` |
| 5 | History → Day: the Living Room's day | `05_history_day.png` |
| 6 | The day: hub (24/7 runs, event clips, the 03:12 gap), card and cloud rows, the playhead at 2:12:30 PM | `06_timeline.png` |
| 7 | Phone only, the card still being read | `07_timeline_reading_the_card.png` |

Changed by this work and regenerated: `history_all`, `history_saved`,
`history_saved_manual_recording` (the third segment, "Day"), `camera_settings`
(the Recording section) and the store listing's
`docs/qa/2026-10-13-store-listing/03_phone_03_history.png` (the same
segment; the others came back unchanged).

## A test-pattern camera

`hub_recording_qa.sh` (from the repo root, `nix develop .#rust`):

```sh
docs/qa/2026-10-17-hub-recording/hub_recording_qa.sh docs/qa/2026-10-17-hub-recording/pattern 240
```

- **Camera:** mediamtx + ffmpeg `testsrc2` with noise, the E1 Pro's keyframe
  intervals: main 1280×720 20 fps, keyframe every 2 s; sub 896×512 10 fps,
  keyframe every 1 s. Added as an `rtsp` camera to a fresh hub
  (`--no-cloud`). Clip storage keeps 1 % free (see "Found on the way").
- **Phase A, 24/7 on sub for 240 s:** a simulated person at 40 s, a manual
  recording of 10 s at 70 s, the sub ffmpeg paused 6 s at 110 s
  (`SIGSTOP`), then killed and started again 15 s later at 160 s (a reboot
  or a Wi-Fi drop: the RTSP source reconnects).
- **Phase B:** a schedule of one whole minute (`sat 18:43–18:44` UTC, the
  hub's zone without Home & Away settings).
- Every segment is fetched (`GET /v1/cameras/{id}/segments?at=` paged, then
  `GET /v1/clips/{id}`) and ffprobed. Results in `pattern/qa.txt`, the
  recorder's lines in `pattern/hub_recorder.log`, the day in
  `pattern/timeline_2026-10-17.json` (the final code; the two runs before
  it gave the same numbers within a frame).

| Phase A segment | Start (UTC) | durationMs | ffprobe | Frames | Hole before |
|---|---|---|---|---|---|
| 1 | 18:37:02.932 | 60000 | 60.000 s | 600 | – |
| 2 | 18:38:02.932 | 50400 | 50.400 s | 504 | 0 ms |
| 3 | 18:38:53.932 | 45200 | 45.200 s | 452 | 600 ms |
| 4 | 18:40:01.054 | 60000 | 60.000 s | 600 | 21922 ms |
| 5 | 18:41:01.054 | 2000 | 2.000 s | 20 | 0 ms |

- **Contiguous:** each minute starts exactly where the last ended (0 ms)
  unless something happened; ffprobe's length equals `durationMs` for every
  segment (0 mismatches), frame counts are exact (10 fps).
- **Against wall time:** wall 240.529 s from the PUT to the switch; the
  first segment began 423 ms after it (the next keyframe); the last ended
  at the switch. Sum of durations 217.6 s + holes 22.522 s = 240.122 s from
  the first frame to the last: every millisecond is either video or a hole.
- **The pause** (6 s, `SIGSTOP`): segment 2 ended 3 s into it ("no video;
  waiting"), capture came back at `SIGCONT`. A paused ffmpeg resumes
  without a timestamp jump (its clock stood still), so the next minute was
  placed 0.6 s after the last and the 6 s show as only that (`lag_ms=3660`
  in the log: the whole segment came 3.7 s "late"). Had it reached a cut,
  the hub would have re-anchored and stored the gap (unit test
  `a_camera_clock_that_stood_still_is_put_right_after_a_gap`). A camera
  that stops sending and stamps by its capture clock jumps: a gap at once
  (`a_camera_that_stops_sending_leaves_a_gap_with_its_reason`).
- **The drop** (15 s, ffmpeg killed): one gap, `no_video`, 21.922 s (the
  15 s, the RTSP retries and the first keyframe), logged ("continuous
  recording: gap seconds=21") and on the timeline.
- **The schedule's boundaries:** one segment, 18:43:00.052 to 18:44:00.052:
  52 ms after the window opened (the next keyframe) and 52 ms after it
  closed (the keyframe ending the minute). Nothing before or after.
- **The timeline** (`sources=hub,cloud,sd`): 3 continuous runs (3, 2 and 1
  segments), the person's event clip (18:37:39.0–18:37:47.9), the manual
  recording (18:38:13.9–18:38:23.0), the gap. `sd` and `cloud` are `off`
  (no card, no plan).

## The test camera

Reolink E1 Pro (fw 3.1.0.4417), reset (factory login), on this machine's
LAN; a fresh hub (`--no-cloud`), 24/7 on Standard (sub, 896×512 10 fps).
The hub reports `singleStream: true`, so it held no stream: it recorded the
sub stream it keeps warm anyway. The whole run held the shared camera lock,
and every request was sent after the last one's answer:

```sh
nix develop .#rust -c app/tool/lock.sh camera docs/qa/2026-10-17-hub-recording/real_camera_qa.sh docs/qa/2026-10-17-hub-recording/real 192.0.2.157 10
```

A real camera's frames and the run's raw output are kept out of git: the
minutes were kept only while ffprobe read them, and the hub's data was
deleted when the run ended.

| Segment | Start | durationMs | ffprobe | Frames | Hole before |
|---|---|---|---|---|---|
| 1 | 0.000 s | 63999 | 63.9999 s | 640 | – |
| 2 | 64.000 s | 63969 | 63.9695 s | 640 | 1 ms |
| 3 | 127.969 s | 60019 | 60.0199 s | 600 | 0 ms |
| 4 | 187.989 s | 60009 | 60.0096 s | 600 | 1 ms |
| 5 | 247.999 s | 60000 | 60.0004 s | 600 | 1 ms |
| 6 | 307.999 s | 60000 | 60.0006 s | 600 | 0 ms |
| 7 | 368.000 s | 63999 | 63.9998 s | 640 | 1 ms |
| 8 | 431.999 s | 63989 | 63.9897 s | 640 | 0 ms |
| 9 | 495.989 s | 64009 | 64.0095 s | 640 | 1 ms |
| 10 | 559.999 s | 39500 | 39.5004 s | 395 | 1 ms |

- **Contiguous:** holes between the minutes add up to 6 ms over 9 joins
  (millisecond rounding), no overlap, no gap logged; ffprobe's length
  equals `durationMs` to the millisecond for all 10, and every frame is
  there (10 fps × length).
- **Against wall time:** 10 minutes 1.251 s from the PUT to the switch back
  to events; the first segment began 1.821 s after it (the next keyframe:
  after its reset the camera sends one every 4 s, hence minutes of 60 or
  64 s); the last ended at the switch. Sum of durations 599.493 s against
  599.499 s from the first frame to the last.
- **The camera's clock:** every segment's frames came 40–86 ms "early"
  against the anchor (`lag_ms`), steady: no drift correction was needed.
- **About 0.5 MB a minute** for a still scene (64 kbps): a week of
  Standard 24/7 is ~5 GB.
- **The SD card in the same timeline:** its search took 746 ms (once,
  before recording; cached after). The day lists the card's recordings and
  the hub's run of 10 minutes (`sources: hub ok, sd ok, cloud off`).
- **The first run** (12 minutes): the same, plus a motion event while
  recording, so the card's recording (33 s), the hub's event clip (15 s)
  and the continuous run overlap on the timeline. It also found the one bug of
  this work: the minutes met ±20 ms apart (holes of 23, 21, −20, …), the
  last GOP of each estimated from its own frames instead of ending at the
  next keyframe. Fixed (`Segment::end_before`) and run again above.
- Not run on the camera: a reboot or Wi-Fi drop while recording (the test
  pattern's drop covers the code path; a reboot needs the owner), HD
  (single-stream: Standard only in the app).

## Found on the way

- **This machine's disk is over 90 % full**, and the first test-pattern run
  found no segments at all: Clip storage keeps 10 % free by default, so the
  hub's disk guard deleted each minute (and the event clip) as it should,
  continuous video first. QA hubs keep 1 % free now (hub/AGENTS.md, Traps).
- **A paused ffmpeg is a frozen clock** (above): drift is put right at the
  next cut, not at once (hub/AGENTS.md, Traps).
- **Minutes must end at the next keyframe** (the test camera, above):
  the test pattern's even timestamps hid it (hub/AGENTS.md, Traps).
- **The reset E1 Pro's sub stream has a keyframe every 4 s**, not 1 s.

## Tests

- Hub: `local_recording` (12: contiguous minutes, jittery timestamps that
  still join to the millisecond, a segment a crash left open, gaps and their reasons, a
  reconnect, catching up without a false gap, the start's grace, a span
  ending while waiting, HD while watched, a clock ahead, a clock that stood
  still), `timeline` in camstead-core (plans, schedules across midnight
  and modes, DST days of 23 and 25 hours, runs), the API end to end
  (`recording_to_the_hub_and_one_timeline_per_day`: roles, bad plans, the
  writer waiting, History without minutes, the timeline with the card,
  segments from a time, saving and cutting a minute, storage counts,
  retention, off), the disk guard (minutes before event clips), fixtures
  `contracts/fixtures/timeline/` from Rust and Dart.
- App: fixtures, `HubRecordingCubit` and `TimelineCubit` (bloc_test),
  widget tests (24/7, HD, days kept, a schedule through the sheet, a
  single-stream camera in Phone only, tapping the day, History → Day), six
  new goldens.

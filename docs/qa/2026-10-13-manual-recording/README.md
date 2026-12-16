# Manual recording: when capture begins — 2026-10-13

On build 7 (Phone only, an E1 Pro), a recording made while panning the
camera kept only its last second or two: the app said "Recording" before
the camera had started. The clip in History → Saved was 0:01 long, 82.9 KB,
and labelled "Motion".

## What was wrong

- **The app said "Recording" at the press.** The hub creates the clip at
  once, but capture begins at the stream's next keyframe received after the
  press (≤ 1 s on the E1 Pro's sub, ≤ 2 s on main, plus the connection for
  an idle stream). The app counted from the press, with no sign of the wait.
- **The camera's pauses were invisible.** The E1 Pro stops its video for
  5–25 s now and then while it pans (hub/AGENTS.md traps). The recorder can
  only keep what the camera sends, but nothing said it wasn't receiving.
  83 KB is about one GOP of the sub stream: that clip got about 1 s
  of video during the pan. No hub path loses frames that arrive (below).
- **A lagging receiver deleted the whole recording.** `Lagged` marked the
  manual recording failed, which deletes it. Now only the GOP with the lost
  frames is dropped (`lost_frames_cost_their_gop_not_the_recording`).
- **Manual clips had no marker**, so History named them by their (empty)
  kinds: "Motion". Clips now carry `manual`; older rows with no kinds and no
  event picture count as manual, so a clip like that relabels itself.
- **HD could be switched mid-recording**, and a frozen HD video came back
  in Standard: the hub then holds both streams, which freezes the E1 family.
  Both wait for the recording now.

## Measured: a fresh hub, a test-pattern camera

`manual_recording_qa.sh` (from the repo root, `nix develop .#rust`):

```sh
docs/qa/2026-10-13-manual-recording/manual_recording_qa.sh docs/qa/2026-10-13-manual-recording/after 10
```

- **Camera:** mediamtx + ffmpeg `testsrc2` with noise, the E1 Pro's keyframe
  intervals: main 1280×720 20 fps, keyframe every 2 s; sub 896×512 10 fps,
  keyframe every 1 s. Added as an `rtsp` camera (sub warm, main on demand).
- **Each case:** `POST …/recording`, `GET` it every ~150 ms, `DELETE` 10 s
  after the press, then ffprobe the clip. `startedAt-press` is where the
  stored clip starts; `capturing after` is when a poll first saw
  `capturing: true`.
- **Cases:** `sub` (warm); `main` (idle: it connects first); `main2` (main
  again within 60 s, still connected); `stall` (sub, its ffmpeg stopped for
  4 s, 3 s in, like the E1 Pro pausing).

Before (`before/qa.txt`, the hub at db598ef; no `capturing` field):

| Case | Wall ms | startedAt − press ms | durationMs | MP4 (ffprobe) |
|---|---|---|---|---|
| sub | 10072 | 651 | 9400 | 94 frames, 9.40 s |
| main (idle) | 10084 | 15 (moved only after 500 ms) | 9550 | 191 frames, 9.55 s |
| main2 (running) | 10083 | 13 | 9700 | 194 frames, 9.70 s |
| stall (4 s) | 10085 | 14 | 6100 | 61 frames, 6.10 s |

After (`after/qa.txt`, this change):

| Case | Wall ms | capturing after ms | startedAt − press ms | not capturing later | durationMs | MP4 (ffprobe) |
|---|---|---|---|---|---|---|
| sub | 10115 | 746 | 672 | 0 | 9400 | 94 frames, 9.40 s |
| main (idle) | 10136 | 584 | 477 | 0 | 9650 | 193 frames, 9.65 s |
| main2 (running) | 10135 | 429 | 289 | 0 | 9850 | 197 frames, 9.85 s |
| stall (4 s) | 10052 | 1057 | 937 | ~2.1 s | 5300 | 53 frames, 5.30 s |

- The stored length is the wall time minus the wait for the first keyframe
  (and minus the camera's pause), to within a frame: nothing that arrives
  is lost, before or after. The MP4's own length always equals `durationMs`.
- Before, `startedAt` stayed at the press when the first keyframe came
  within 500 ms (main), so the app's timer ran ahead of the video. Now it
  is the first frame's time in every case.
- `stall`: the hub said `capturing: false` 2 s after the last frame and
  `true` when frames came back (`hub_recorder.log`: "no video from the
  camera; waiting", then "capturing").
- Not run: the test E1 Pro (no `cam.env` in this sandbox). On the real
  camera, `app/integration_test/manual_recording_test.dart` now waits for
  `capturing`, prints how long it took, and requires > 5 s of a 6 s
  recording.

## Screens

Golden renders (`flutter test`, Linux, alchemist; demo imagery), the same
files as `app/test/goldens/goldens/linux/`. Each frame shows Lagoon, Lagoon
Night and Sunrise at 1× and 2× text.

| # | Screen | File |
|---|---|---|
| 1 | Live view, Record pressed: "Cancel", spinner "Starting…" | `01_live_starting.png` |
| 2 | Live view, capturing: "Stop recording", "Recording · 0:07" | `02_live_recording.png` |
| 3 | History → Saved: a manual recording, labelled as one | `03_history_manual_recording.png` |

While the camera sends nothing mid-recording, the line under the button
reads "Waiting for video" with the same spinner (widget and cubit tests).

## On the test camera (2026-10-14)

`real_camera_qa.sh real 192.0.2.157` on this machine: a fresh hub
(`--no-cloud`) added the test Reolink E1 Pro (fw 3.1.0.4417) with its
factory login; each case pressed Record, pressed Stop 10 s later and, in
the `*_pan` cases, panned the camera left then right (about 2 s each) from
2.5 s in. The MP4s and the raw output of a real camera are kept out of git
(rule 11); the numbers:

| Case | Capturing after | Not capturing later | Stored | MP4 |
|---|---|---|---|---|
| sub, still | 751 ms | ~0 | 9521 ms | 95 frames, 9.52 s |
| sub, panning | 3466 ms | ~0 | 6781 ms | 68 frames, 6.78 s |
| main, still (connects first) | 2341 ms | ~0 | 7955 ms | 159 frames, 7.96 s |
| main, panning | 1214 ms | ~0 | 9234 ms | 184 frames, 9.23 s |

- **Panning loses no video:** once capture began, no case had a gap (the
  recorder logged no "no video"), and the MP4 always matches the stored
  length. Stored = wall time − the wait for the camera's first keyframe.
- **That wait is the 0:01 clip:** on the real camera the first
  keyframe after the press came up to 3.4 s later (sub, while panning).
  Build 7 said "Recording" and ran its timer from the press, so a short
  recording kept about a second. Now the app shows "Starting…" until
  `capturing`, and the timer counts from the first frame.

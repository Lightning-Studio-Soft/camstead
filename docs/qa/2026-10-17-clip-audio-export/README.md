# Sound in the hub's video, longer recordings, saving, exports, the card's week (2026-10-17)

ADR 0040, to match the features of Reolink's app: the camera's AAC in event clips, manual
recordings and 24/7 minutes (copied as it came), manual recordings up to
30 minutes and 2 GiB with a clear auto-stop, Download to Photos or the
gallery, exports of up to an hour of 24/7 video, the card's recording
week and its HD files (`contracts/hub-api.md`, blocks marked 2026-10-17;
`contracts/signaling.md` → `range`; fixtures in `contracts/fixtures/clips/`).

## Screens

Golden renders (`flutter test`, Linux, alchemist; demo data), the same
files as in `app/test/goldens/goldens/linux/`. Each frame shows Lagoon,
Lagoon Night and Sunrise at 1× and 2× text.

| # | Screen | File |
|---|---|---|
| 1 | Record to the hub: 24/7 with Record audio on, "Also needs the camera's Record audio" | `01_hub_recording_audio.png` |
| 2 | A camera that sends no audio: the switch off and disabled | `02_hub_recording_no_audio.png` |
| 3 | Phone only, with the audio switch | `03_hub_recording_phone_only.png` |
| 4 | History → Day with the Export button by the playhead | `04_timeline_export.png` |
| 5 | The export sheet: From, To, Length, "Up to 1 hour, joined without re-encoding", Export | `05_export_pick.png` |
| 6 | Preparing… | `06_export_preparing.png` |
| 7 | Ready: length, size, "With sound", what was left out, Download / Share | `07_export_ready.png` |
| 8 | Failed: "The hub's disk is full", Retry | `08_export_failed.png` |
| 9 | Camera settings → Recording → Card schedule: a week per trigger, an unsaved edit, Save | `09_sd_schedule.png` |
| 10 | A card without schedules: "This card has no schedule" | `10_sd_schedule_unsupported.png` |
| 11 | The card's recordings with Standard / HD | `11_recordings_standard.png` |
| 12 | HD: "HD files are larger and open slower", Download / Share | `12_recordings_hd.png` |
| 13 | The clip player: Download next to Share | `13_clip_player_download.png` |
| 14 | Live view's snapshot sheet: the picture, Download, Share | `14_snapshot_sheet.png` |
| 15 | History → Day with Export | `15_history_day.png` |

Regenerated because they changed: `hub_recording_*`, `timeline*`,
`history_day`, `recordings_*`, `clip_player*`; in the store listing only
`docs/qa/2026-10-13-store-listing/03_phone_02_live.png` (the record hint
now reads "With sound · Up to 30 min"). Save is called **Download** in the
app: "Save" already means keeping a clip forever.

## A test-pattern camera with sound

`pattern_qa.sh` (from the repo root, `nix develop .#rust`), on the final
code; `pattern/qa.txt` and `pattern/hub_recorder.log` have every number:

```sh
docs/qa/2026-10-17-clip-audio-export/pattern_qa.sh docs/qa/2026-10-17-clip-audio-export/pattern 300 1
```

- **Camera:** mediamtx + ffmpeg, the E1 Pro's keyframe intervals (main
  1280×720 20 fps, a keyframe every 2 s; sub 896×512 10 fps, every 1 s) and
  its sound (AAC-LC 16 kHz mono, 32 kbit/s): a quiet 440 Hz bed, and every
  2 s a white frame and a 100 ms 1 kHz beep at the same moment. Added as an
  `rtsp` camera to a fresh hub (`--no-cloud`, Clip storage keeps 1 % free).
- **The run:** 24/7 on sub for 300 s; a 20 s manual recording at 15 s; a
  simulated person at 40 s; at 50 s a manual recording on **main** that
  nobody stops; the sub ffmpeg paused 6 s at 200 s (`SIGSTOP`), then killed
  and started again 15 s later at 240 s. Every file is fetched from the hub
  and checked: ffprobe's packets per stream (start, end), each beep
  against its flash, the bed's dropouts, a full decode
  (`-c:v wrapped_avframe -enc_time_base demux -fps_mode passthrough`).
- **The reference:** ffmpeg's own RTSP client on the same sub stream for
  60 s. The publisher declares its beeps 192 ms after its flashes (190–215
  ms from one start of ffmpeg to another; the same graph written straight
  to a file shows 0), and ffmpeg's client sees exactly that. Sync below is
  against that reference.

| File | Video (start – end, packets) | Sound (start – end, packets) | Beep − flash (n, mean, max) | Decode errors |
|---|---|---|---|---|
| reference (ffmpeg's client, 60 s) | 0.440 – 60.040, 596 | 0.000 – 60.032, 938 | 30, 192 ms, 192 ms | 0 |
| minute 1 | 0.000 – 60.000, 600 | 0.017 – 59.985, 937 | 30, 193, 193 | 0 |
| minute 2 | 0.000 – 60.000, 600 | 0.049 – 60.017, 937 | 30, 193, 193 | 0 |
| minute 3 | 0.000 – 60.000, 600 | 0.017 – 59.985, 937 | 30, 193, 193 | 0 |
| minute 4 (ends at the pause) | 0.000 – 20.000, 200 | 0.049 – 20.017, 312 | 10, 193, 193 | 0 |
| minute 5 (after the pause) | 0.000 – 36.400, 364 | 0.081 – 36.369, 567 | 19/20, 202, 369 | 0 |
| minute 6 (after the drop) | 0.000 – 31.800, 318 | 0.016 – 31.760, 496 | 16, 192, 192 | 0 |
| manual, sub, 20 s | 0.000 – 19.700, 197 | 0.057 – 19.641, 306 | 10, 193, 193 | 0 |
| event clip (person) | 0.000 – 8.800, 88 | 0.049 – 8.817, 137 | 5, 193, 193 | 0 |
| export of minutes 1–3 | 0.000 – 180.000, 1800 | 0.017 – 179.985, 2811 | 90, 193, 193 | 0 |
| export of the whole span | 0.000 – 268.200, 2682 | 0.017 – 268.160, 4186 | 135, 193, 193 | 0 |
| manual, **main**, nobody stops it | 0.000 – 1799.850, 35 997 | 0.050 – 1799.858, 28 122 | 900, 242, 242 | 0 |

- **Sound in step:** every file, both exports included, puts each beep
  193 ms after its flash, 1 ms from ffmpeg's own client (millisecond
  rounding). Each file's sound starts where its first frame was heard
  (0.016–0.081 s in) and ends within a frame of the video. In minute 5,
  which starts in the pause, one beep at its start matched the wrong
  flash (369 ms): inside the whole-span export, which runs across that
  boundary, all 135 beeps are 193 ms.
- **Minutes contiguous:** each starts where the last ended (0 ms) apart
  from the pause (the hole it made is placed after minute 5's cut) and the
  drop (32 375 ms, a `no_video` gap); no join starts with the frame the
  minute before ended with; no dropouts in the bed.
- **Exports:** minutes 1–3 exported edge to edge are 180 000 ms, the sum
  of the three; the whole span is 268 200 ms (the sum of its six minutes)
  with `skippedMs` 32 375 (the drop). Each was fetched in two `Range`
  parts and whole: the same bytes. Prepared in 55 ms.
- **The first runs found** (fixed since, Traps in `hub/AGENTS.md`):
  rounding each file's sound to the AAC frame grid put minutes ±32 ms
  around the reference (192 and 224 ms alternating) and an export up to
  64 ms off; a 30-minute HD recording came out silent (main was still
  connecting at the press, so its sound track wasn't known yet); the QA
  script's ffmpeg read its loop's input and every other minute "failed".

- **The 30-minute recording** (HD, started 50 s in, nobody stopped it):
  it stopped by itself 1804 s after the press (the script polled every
  10 s), keeping 1 799 850 ms (30 minutes from the press, less the wait
  for main to connect and send a keyframe), 458 MB, `recording: false`,
  `manual`, `kept`. The hub logged "manual recording stopped by itself
  reason=TimeLimit" and a WebSocket listener on the hub got
  `{"type":"recordingStopped",…,"reason":"time_limit"}`. Its sound runs
  the whole 30 minutes, every one of the 900 beeps 242 ms after its flash
  (main is another ffmpeg, which declares its own offset; there was no
  reference for it, but the offset never moved in 30 minutes: no drift).
  It decodes without an error.

## The test camera

Reolink E1 Pro (fw 3.1.0.4417), reset (factory login), on this machine's
LAN; a fresh hub (`--no-cloud`). The whole run held the shared camera
lock, every request was sent after the last one's answer, and the siren
was never sounded:

```sh
CAM_PASS= AUDIO_OFF=1 nix develop .#rust -c app/tool/lock.sh camera \
  docs/qa/2026-10-17-clip-audio-export/real_camera_qa.sh docs/qa/2026-10-17-clip-audio-export/real 192.0.2.157 4
```

A real camera's video and sound, and the run's raw output, are kept out of
git: files were kept only while ffprobe read them, and the hub's data was
deleted when the run ended. Run three times; the last, below, on the final
code.

- **The card's week** (GetRecV20 / SetRecV20): read (`motion`, `person`,
  `pet` all week, `timer` none; streams `main`, `sub`), Sunday 03:00 of
  `timer` turned on, read back (only that hour differs, the other weeks
  the same), put back and read again: identical to the first read,
  revision included (`eb971504b8e8f108`). The same three times.
- **A 30 s manual recording on sub:** 27 509 ms kept (from the first
  keyframe: the reset camera's sub has one every 4 s); video 0.000 –
  27.510 s, 275 packets; AAC 0.046 – 27.502 s, 429 packets; 0 decode
  errors.
- **The camera's own Record audio:** off through the hub (`recordAudio`
  false, read back) → `local-recording` says `available: false,
  followsCamera: true`, and a 12 s recording has **no sound track** (the
  E1 Pro's RTSP keeps sending AAC: the hub leaves it out because it read
  the setting); on again, read back. The camera's encoder came back as it
  was.
- **24/7 on sub for 4 minutes:**

| Minute | Start | durationMs | Hole before | Video (start – end, packets) | Sound (start – end, packets) |
|---|---|---|---|---|---|
| 1 | 0.000 s | 60 001 | – | 0.000 – 60.001, 600 | 0.000 – 60.032, 938 |
| 2 | 60.001 s | 63 978 | 0 ms | 0.000 – 63.979, 640 | 0.058 – 63.994, 999 |
| 3 | 123.980 s | 60 020 | 1 ms | 0.000 – 60.021, 600 | 0.060 – 60.028, 937 |
| 4 | 184.000 s | 46 110 | 0 ms | 0.000 – 46.110, 461 | 0.060 – 46.076, 719 |

  Contiguous (1 ms over 3 joins, millisecond rounding), sound in each
  minute within a frame of its video, 0 decode errors.
- **Export of minutes 1–3:** 184 000 ms for minutes adding up to 183 999 ms
  (each minute's `durationMs` is rounded down to the millisecond; the
  export counts the 90 kHz ticks), `segments` 3, `skippedMs` 1 (the same
  rounding), sound; two `Range` parts = the whole file (3 186 649 bytes);
  video 0.000 – 184.001 s, AAC 0.000 – 184.008 s, 0 decode errors.
- **The card's HD files** (last: two searches and a 15 MB download stall
  the E1 Pro's video for a while; in the first run, a manual recording
  right after them got no frames): a day lists as many HD files as
  Standard ones, all `main`; the newest HD file, 15 354 763
  bytes in 46 s (330 KB/s), is H.264 2880×1616 with AAC 16 kHz mono,
  37.1 s. Reolink records both streams to the card; there is no setting
  to choose one.
- Not run on the camera: a 30-minute recording (the test pattern's covers
  the limit), a reboot while recording, exports through the remote tunnel
  (the API test fetches one in parts through a real data channel).

## Tests

- **camstead-media:** the silent AAC frames decode as silence (mono and
  stereo, oxideav); a sound track written and read back; trims and joins
  keep both tracks in step (byte-identical samples, sound from a part's
  first frame heard, silence for a part without sound, nothing past half a
  frame over the video); placement by timestamps, holes, a reconnect, the
  sound after a cut.
- **camstead-hub:** `local_recording` (every AAC frame in exactly one
  minute, to the millisecond, with the sound arriving after or before the
  keyframe that cuts), `recorder` (an event clip's sound pre-roll in step,
  a clip without sound, an HD recording whose track is known only at its
  first keyframe, why a manual recording stopped by itself, on the
  WebSocket), `export` (minutes cut to a span and joined, holes left out),
  the API end to end (`exports_join_minutes_into_one_video_in_parts_through_the_tunnel`:
  bad spans, who sees an export, Range, the tunnel's `range` through a
  real data channel, four kept; `the_cards_week_hd_card_files_and_longer_recordings`;
  `the_hubs_clips_follow_the_cameras_own_record_audio_and_the_plan`).
- **camstead-reolink:** the E1 Pro's GetRecV20 week, a write that changes
  only the weeks asked and keeps the rest of `Rec`.
- **Fixtures:** `contracts/fixtures/clips/` round-trip from Rust
  (`the_clips_fixtures_round_trip`) and Dart
  (`app/test/contracts/clips_fixtures_test.dart`).
- **App:** ExportCubit, SdScheduleCubit, the audio switch, the stop
  reasons, downloads in parts (and the tunnel frame's `range`), gallery
  saves for clips, cloud clips, card recordings and snapshots, Standard /
  HD; goldens above.

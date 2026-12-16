# The camera's card, sounds and picture (2026-10-17)

Reolink parity: **Storage**, **Sounds** and **Display** (`docs/FEATURE_PARITY.md`),
`contracts/hub-api.md` → "The camera's card", "Sounds", "Camera settings"
(the `display` section and "After an encoder change"). Fixtures in
`contracts/fixtures/media/` (own manifest), asserted from Rust
(`camstead-core/tests/fixtures.rs`) and Dart (`app/test/contracts/media_fixtures_test.dart`).

## Screens

Golden renders (Lagoon, Lagoon Night, Sunrise; 1× above, 2× below), demo
data only, from `app/test/goldens/media_golden_test.dart` and the camera
settings golden. Built 2026-10-17, Flutter 3.47.5 (FVM),
`make check` (alchemist, Linux).

| # | Screen | File |
|---|---|---|
| 1 | Camera settings: Camera's card under Recording; Sounds and Picture and video under Controls | `01_camera_settings.png` |
| 2 | Camera's card: ready, space, overwrite when full, what it records, Format (owner) | `02_card_page.png` |
| 3 | A new card: unformatted, Format first | `03_card_unformatted.png` |
| 4 | Format, first step: "Format this card?" | `04_card_format_confirm.png` |
| 5 | Format, second step: hold "Erase all" | `05_card_format_hold.png` |
| 6 | Sounds: a doorbell on a Home Hub (volumes, button sound, the hub's tunes, two chimes, one offline) | `06_sounds_page.png` |
| 7 | Sounds: the E1 Pro's (the speaker only) | `07_sounds_speaker.png` |
| 8 | A tune picker (a chime's: melodies and Off, never the siren's) | `08_sounds_tune_picker.png` |
| 9 | Picture and video: the `display` section grouped (HD stream, Standard stream, Picture, Image, Overlay) | `09_display_section.png` |
| 10 | "Change resolution?" before a new resolution is sent | `10_display_resolution_confirm.png` |

Nothing on these pages plays a sound, and there's no test or play button
(the screen test checks it).

## The hub following a new resolution (test pattern)

`nix develop .#rust -c docs/qa/2026-10-17-media-storage/pattern_qa.sh <out>`:
a fresh hub, mediamtx and ffmpeg test patterns as an `rtsp` camera. While
the hub records 24/7 on sub, a time lapse samples sub every second, a manual
recording runs, a simulated person spans the change and headless Chrome
watches sub through the hub console (`?soak=sub&seconds=80`, new in
`web/console.js`: one session, a report a second), the sub stream stops at
30 s and comes back 2 s later at 640×360 (a camera's encoder restarting with
a new resolution). Result in `pattern/qa.txt` (PASSED):

- 24/7: a 29.6 s segment at 896×512, a 3.4 s `no_video` gap (the restart),
  then 640×360. Before this change the new segment's MP4 header would have
  said 896×512 (the size the hub had stored); it's read from each
  keyframe's SPS now.
- The event clip that spanned the change ended there (896×512, 8.9 s); the
  next person made a new one at 640×360.
- The manual recording stopped by itself at the first new keyframe
  (`recordingStopped`, `stream_changed`), keeping its 30.1 s at 896×512.
- The time lapse went on in a new clip: 31 frames at 896×512, then 44 at
  640×360.
- The viewer stayed connected: frames stopped for 3 s and came back at
  640×360 (`pattern/soak.txt`: second 34).

Unit tests cover a change on the same RTSP session (timestamps going on):
`local_recording::a_new_picture_starts_a_new_file_without_a_gap`,
`recorder::a_new_picture_stops_a_manual_recording_and_says_so`,
`recorder::an_event_clip_ends_where_the_picture_changes_and_the_preroll_starts_over`,
`segment::a_file_holds_one_picture_made_from_its_own_sps`.

## The test camera

Reolink E1 Pro (fw v3.1.0.4417), reset (admin, empty password), every step
holding the camera lock (`app/tool/lock.sh camera`). Raw replies are kept
out of git.

**What it has** (`media_storage_probe … read`):
- Card: `GetHddInfo` one SD card, ready; `GetRecV20`
  `overwrite` 1 with a boolean range. Reolink records both streams; there's
  no setting for it. `Format` was **never sent** to it (tested against
  fakes only: `camstead-reolink/tests/media_storage.rs`,
  `camstead-hub/tests/media.rs`).
- Sounds: `GetAudioCfg` has only `volume` (0–100); Baichuan 264 adds
  `audioSelect`, `timeout`, `preAlarm` (left alone). No `GetDeviceAudioCfg`,
  `GetAudioFileList`, `GetAutoReply`, `GetDingDongList` (`-9`). Its
  abilities list `customAudio` (permit 1), but neither Reolink's HTTP API
  nor reolink_aio 0.21.17 has an upload or a choice of siren sound: none
  offered.
- Display: main 2880×1616 / 2560×1440 / 2304×1296 (each with its own frame
  rates and bit rates), sub 896×512 only (so a sub resolution change isn't
  possible on this camera), keyframe intervals 1–2 s (main) and 1–4 s (sub,
  `supportGop`); `GetImage` brightness, contrast, saturation, sharpness
  (0–255; hue reported but `ispHue` 0, so not offered); `GetIsp` adds
  `blc`, `drc`, `gain`, `shutter`, `constantFrameRate` to today's
  allowlist, shown for the mode that uses them; `bd_day`/`bd_night` and
  `encType` left out.

**Round trip through the driver** (`… roundtrip`, `private/e1pro/roundtrip.log`):

| Setting | Changed to, read back | Back to, read back |
|---|---|---|
| Speaker volume | 90 → 85 | 90 |
| Sub bit rate | 1024 → 1228 kbps | 1024 |
| Sub frame rate | 10 → 7 fps | 10 |
| Sub keyframe interval | 4 → 3 s | 4 |
| Brightness | 128 → 136 | 128 |

`GetAudioCfg`, `GetEnc`, `GetImage`, `GetIsp`, `GetOsd`, `GetRecV20`,
`GetHddInfo` (free space aside) and Baichuan 264 read identical before and
after.

**Through a fresh hub** (`app/tool/lock.sh camera real_camera_qa.sh <out> <host>`,
raw output kept out of git): the card, sounds and display read through the
API; 24/7 on sub and a headless viewer;
sub frame rate 10 → 7 at 30 s and back at 90 s, the speaker −5 and back,
the brightness +8 and back.
- Each frame-rate change: the API answered in 11 s, the camera's streams
  were read again 8–9 s later (`GetEnc` alone) and sent on the WebSocket,
  cloud recording's measured bit rate was reset. The E1 Pro stops its RTSP
  for 16–27 s after each `SetEnc`; the 24/7 recording stored that as a
  `no_video` gap and went on (a 35.4 s segment at 7.0 fps between the
  changes, 9.9–10.4 fps around it, all 896×512); the viewer stayed
  connected (817 frames in 170 s, longest wait 27 s).
- The speaker round trip read back each time. The brightness write landed
  after the hub's 14 s limit (`409 camera_offline`, "reload to check"), and
  the write back failed while the camera's HTTPS was busy; the probe put it
  back (`… restore`, then `… compare`: identical).
- An earlier run read the whole camera again after each change (six HTTPS
  calls, an RTSP probe, Baichuan) and the camera's HTTPS stopped answering
  for about a minute after the second change: the hub now reads only `GetEnc`, 5 s after the change.
- The camera's configuration is as it was (`… compare`: identical to the
  original `before.json`).

Never done here: a format, any sound, an admin or network change, a main
stream change.

## Left

- Format on real hardware (fake only, by design here).
- Custom siren sounds (`customAudio`: no documented upload), quick replies
  (`GetAudioFileList`, `AutoReply`) for doorbells.
- Doorbell, chime and Home Hub sounds on hardware (fakes only).
- Main-stream resolution changes on the E1 Pro (not run: only sub-stream
  encoder changes were allowed); a sub resolution change on a camera that
  has more than one.

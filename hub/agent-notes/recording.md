# Events, clips and recordings
Read before working on events, event clips (History), manual recordings, recording to the hub (24/7, the timeline), cloud recording and the FTPS ingest, time lapse, sound in files, exports or clip copies.

## Events

- **Events:** the driver's detection set is diffed into start/end events per
  kind; one snapshot per burst is saved to `snapshots/<eventId>.jpg`.
  Retention 30 days (hourly prune).

## Clips (History)

- **Clips (History):** `recorder.rs` keeps ~3 s of the sub stream per camera
  (from a keyframe); an event starts a fragmented MP4 (`mp4.rs`, our own
  muxer, no transcoding) that runs until 5 s after the last detection ends
  (max 2 min). Overlapping events share one clip (`clips` table +
  `events.clip_id`). Frame durations are evened out per GOP (the camera's
  timestamps jitter; total GOP length is kept). Clips expire after 30 days
  unless **kept**; `/v1/clips` lists/keeps/renames/trims/deletes them; a trim
  cuts whole fragments (= keyframes, ~1 s) and rebases `tfdt`/`mfhd`, never
  re-encoding. The first event's snapshot becomes `clips/<id>.jpg`.
  Verified 2026-10-04 on the E1 Pro: simulated events → 14.7–20 s clips,
  thumbnails, keep/rename, trim-as-new 5.05 s, clean ffmpeg decode.

## Recording to the hub

- **Recording to the hub** (ADR 0036, `src/local_recording.rs`,
  `camstead_core::timeline`): plans per camera in `meta`
  (`local_recording`); every 5 s `reconcile` gives each 24/7 or scheduled
  camera one writer and tells the recorder which cameras get event clips
  and how long their segments last. A writer ticks every 500 ms (the plan
  through `records_now`, the disk guard's pause, privacy, a jump in the
  hub's own clock) and feeds the followed stream's frames to `Continuous`:
  it opens a segment at a keyframe (a `clips` row with `segment` set,
  `recording` until it's closed, its length saved every 10 s), cuts at the
  first keyframe past 60 s (`segment::cut_here`), places each segment by
  the camera's RTP clock anchored to the hub's (`Timebase`), and stores a
  gap (`recording_gaps`) when video comes back after a hole. At start,
  `repair_open_segments` gives segments a crash left open what their file
  holds. Pruned hourly by each camera's days. `GET …/timeline` merges the
  store (clips, runs, events without clips, gaps, the writer's ongoing
  gap), cloud clips and the card (`sd_day` through `SdListings`: cached
  2 min / 30 min, one search per camera at a time, the last listing when
  the camera doesn't answer, a failure logged as a warning).
  Verified 2026-10-17 on a test pattern and the test E1 Pro
  (`docs/qa/2026-10-17-hub-recording`).

## Cloud recording

- **Cloud recording** (ADR 0029, `contracts/recording.md`;
  `src/cloud_recording.rs`, `src/seal.rs`): the hub asks its helper
  (`POST /v1/recording/hub`, signed like a push) with each camera's
  measured usage, at `checkAgainAt`, on `POST /v1/cloud-recording/refresh`,
  on linking, when an alert's answer shows another plan, on the cloud's
  `{"type":"plan"}` rendezvous frame, and when a rendezvous reconnection's
  plan answer differs (`cloud_plan::recheck`) (`cloud_plan::changed`, the
  one place for what follows the plan)
  and on a new helper; `404` is a helper without it. The answer (minus
  credentials) is kept in `meta` (`cloud_recording_plan`) so writers start
  again after a restart. One writer task per (camera, stream) of an active
  plan decides once a second (`records_now`: 24/7, a schedule in the hub's
  time zone, the mode, or an event from `Recorder::activity` plus 5 s) and
  writes `cloud-spool/<id>.part` → `.mp4` + `.json`: 60 s segments cut at
  the first keyframe past a minute (the pending GOP counted), or event
  clips from a 3 s pre-roll, at most 2 min. Every 5 s the spool is sealed
  (`seal::seal`, key `recording_key` in `meta`) and put with the upload
  credentials; a segment whose prefix the plan no longer writes is
  dropped, and so is everything past 1 GiB or a day. Bit rates are sampled
  every minute from `Source::video_bytes` (EWMA, `cloud_recording_usage`),
  events a day from `Store::clip_activity` over 7 days, Away's share from
  minute ticks. Cloud clips are listed per local day with the read
  credentials (14 listings in parallel: 7 retentions × 2 streams) and
  opened in memory before `serve_bytes` answers with `Range`.

## Time lapse

- **Time lapse** (ADR 0039, `src/timelapse.rs`, `camstead_core::timelapse`):
  settings, runs and the last daily day in `meta` (`timelapse`,
  `timelapse_running`, `timelapse_daily`). A writer per camera samples the
  stream's keyframes (`Sampler`, the hub's clock) and writes each as one
  fragment of the clip's fMP4 (`Fmp4Writer::resume` after a restart, from
  the file's own fragments). Keyframes with other parameter sets are left
  out. `Stop::End` closes the clip (deleted without a frame), `Stop::Pause`
  (the hub stopping) keeps the run for the next start. The schedule is
  checked every 5 s.

QA: `hub/agent-notes/integrations.md` "Automations".

## Sound and exports

- **Sound and exports** (ADR 0040, 2026-10-17): the source sends every AAC-LC
  unit as it came (`Source::subscribe_aac`, cheap: no decode) with its session
  and its time on the video's clock; the recorder (a 5 s sound pre-roll with
  the video's), manual recordings and `Continuous` hand them to the file's
  `ClipAudio`, which writes them with each GOP by timestamp and pads silence
  at the end. `LocalRecordingPlan.audio` off, or the camera's own Record audio
  off (`CameraManager::record_audio`, read by `record_audio_watch`), leaves
  them out (`Recorder::set_camera_plan` from each reconcile); cloud segments
  never take them. Exports (`export.rs`): `POST /v1/cameras/{id}/exports`
  picks one stream's minutes and joins them on a blocking task into
  `exports/<id>.mp4` (`mp4::Joiner`), polled by `GET /v1/exports/{id}`, served
  in ranges, deleted after an hour, on `DELETE` or at start. The card's week
  (`sd_schedule.rs`) is written like the other settings. Verified on a test
  pattern with beeps and flashes and on the test E1 Pro
  (`docs/qa/2026-10-17-clip-audio-export`).

## Commands: recording

From `hub/`:

| Goal | Command |
|---|---|
| Clip copies against a real S3 server | `nix shell nixpkgs#rclone -c rclone serve s3 --addr 127.0.0.1:9100 --auth-key KEY,SECRET <dir>` (a bucket is a folder in `<dir>`; MinIO is marked insecure in nixpkgs), then `CAMSTEAD_S3_ENDPOINT=http://127.0.0.1:9100 CAMSTEAD_S3_BUCKET=… CAMSTEAD_S3_KEY=… CAMSTEAD_S3_SECRET=… cargo test -p camstead-hub --test api -- --ignored bucket` |

QA hubs keep 1 % free: `hub/agent-notes/qa-tools.md` "Traps: a nearly full
disk". Recording QA runs: the root's `agent-notes/qa.md` "Recording".

## Traps: minutes and segments

- **A minute must end where the next keyframe begins** (2026-10-17). Closing
  a segment flushes its last GOP with no next timestamp, so its length is
  estimated from its own frames; on the E1 Pro's jittery timestamps the
  minutes then met ±20 ms apart (the test pattern's even ones hid it).
  `Segment::end_before(next)` before the cut fixes it, in both writers
  (`jittery_timestamps_still_join_up_to_the_millisecond`).
- **A segment's length includes the GOP still pending.** Fragments are
  written when the next keyframe arrives, so `ticks` lags a GOP behind:
  cutting at "ticks ≥ 60 s" made 61 s segments (`Segment::length_at`).
- **A file's size must come from its own SPS** (2026-10-17): segments and
  clips took the size the hub had stored for the stream, so after a new
  resolution their MP4 header said the old one. And a keyframe with other
  parameter sets can't go on in the same file: each writer ends the file
  there.
- **A source started again has no `discontinuity` on its first frame**
  (`source.rs::run` begins each task with it false): after a stop and start
  (a single-stream camera's sub paused for HD and resumed) the timestamps
  start again from about 0 with the flag unset. Anything that places
  frames in time treats timestamps going back as a new session
  (`Continuous::frame`).
- **A paused ffmpeg resumes without a timestamp jump** (`kill -STOP` in the
  QA scripts): its clock stood still, so its video comes back placed
  seconds early and the hole doesn't show until the next cut, where
  `Continuous` re-anchors (`FELL_BEHIND_MS`) and stores the gap. A camera
  that buffers and catches up has continuous timestamps too, but some of
  its frames arrive on time: only a whole minute late is drift.

## Traps: sound in files

- **A minute's last sound arrives after the keyframe that ends it**
  (2026-10-17). An AAC frame is sent once its 64 ms are heard, a keyframe
  as soon as it's encoded, so at each cut a frame or two of the old
  minute's sound is still on its way. `Segment::cut` ends the video and
  `Continuous` keeps routing the sound filmed before the cut keyframe to
  that minute (`wants_audio`, up to `TAIL_WAIT`) before closing it; closing
  at once put ~100 ms of silence at every minute's end.
- **The AAC frame heard across a cut belongs to neither minute**
  (2026-10-17): with "never past the video" it went to the next minute,
  half a frame late, and that minute's own last frame then didn't fit and
  was dropped (one frame lost a minute, `local_recording` test
  `segments_carry_the_sound_in_step_…`). Sound may end half a frame past
  the video (`mp4::Placer`).
- **Start each file's sound where it was heard, not on the frame grid**
  (2026-10-17). Placing a minute's first AAC frame at 0 rounded every
  minute by up to ±32 ms (the test pattern's minutes alternated 192 and
  224 ms against ffmpeg's 192), and an export stacked a part's rounding on
  the minute's (up to 64 ms). The first frame of a file or an export part
  now opens a run at its exact position (`Placer::fresh`, the fragment's
  `tfdt`); frames heard before it are left out.
- **Only sound no minute took may seed the next one** (2026-10-17): the
  "recent sound" a new segment starts with included frames already given
  to the minute before, so the frame across the cut could play twice.
  Frames heard while no segment is open, and those the cut minute holds
  past the cut (`Segment::audio_after_cut`), seed it.
- **An HD recording's sound track isn't known at the press** (2026-10-17):
  main connects only when the recording asks for it, so
  `Source::audio_config` was still empty and a 30-minute HD recording came
  out silent. A clip takes its track at its first keyframe and keeps the
  sound heard until then (`Active::sound_from`, `early_sound`).
- **The E1 Pro's RTSP keeps its sound with Record audio off** (fw
  3.1.0.4417, 2026-10-17: `GetEnc` `audio` 0, the sub stream still sent
  AAC). The hub reads the setting (`CameraDriver::record_audio`, every 10
  minutes and from a `recordAudio` PATCH's answer) and leaves the sound out
  of its clips itself (`LocalRecording.audio.available` false).

## Traps: clips and manual recordings

- **Manual recording is separate from event recording.** It pins its chosen
  source, waits for a fresh keyframe, keeps the resulting clip (`manual`) and
  persists completed-fragment progress. Stop requests include the clip id so a
  delayed stop cannot cancel a newer recording. Since 2026-10-17 it keeps the
  camera's sound and runs up to 30 minutes and 2 GiB (it was video only, two
  minutes and 60 MiB, under the tunnel's 64 MiB); a full disk and privacy mode
  stop it too, announced as `recordingStopped`. Anything over 48 MiB is
  downloaded in `Range` parts.
- **A manual recording exists before its video** (2026-10-13). The clip is
  created at the press; capture begins at the stream's next keyframe (≤ 1 s on
  the E1 Pro's sub, ≤ 2 s on main, plus the connection for an idle stream).
  The app used to say "Recording" and count from the press, so a short
  recording looked cut. `Clip::capturing` is the truth: false until that
  keyframe (then `startedAt` moves to it) and while the camera sends nothing
  for 2 s (`CAPTURE_STALL`); each change is announced. The E1 Pro can stop its
  video for 5–25 s while it pans: one recording of a pan kept 1 s. The
  recorder can only keep what the camera sends; the app now says "Waiting for
  video". A lagging receiver (`Lagged`) used to mark the whole recording
  failed and delete it; now only the GOP with the lost frames is dropped.
- **The preroll can be stale.** After a camera drop the source keeps its last
  frames, and a clip built from them shows the past. The recorder only uses
  frames received in the last 5 s, starts the file at the first live keyframe,
  and deletes clips that never got a frame (`ClipDeleted` on the WebSocket).
- **Detections end based on what was active, not what the camera lists.** A
  generic RTSP camera lists no detection kinds. Until 2026-10-09, a simulated
  (or unlisted) kind started an event that could never end, so later
  detections merged into it. `apply_detections` now also walks the active
  kinds (test: `a_kind_the_camera_does_not_list_still_ends`).
- **Serve big files from disk in ranges** (2026-10-17): `serve_mp4` read the
  whole clip for every request; a 30-minute recording or an export fetched in
  32 MiB parts would have read gigabytes per part. It seeks and streams the
  range now.

## Traps: clip copies, cloud recording and the FTPS ingest

- **Not every S3 server honours `Range`.** rclone's `serve s3` answers a
  ranged GET with the whole object, and `object_store` refuses that
  ("non-partial response"). `Archive::read` reads whole objects without a
  range, and falls back to reading everything and cutting when a ranged
  read fails.
- **A trigger deletes clip copies.** Never delete a clip's copy by hand in a
  handler. Deleting the `clips` row queues it in `copy_deletions`, whatever
  deleted it, and the copier retries until the target answers.
- **A camera that serves one stream at a time must not have its sub
  stream held by cloud recording.** Acquiring sub (users > 0) while a
  phone watches HD keeps both streams up, which freezes the E1 family.
  A sub-stream plan on such a camera records what flows (sub pauses
  during HD); a main-stream plan acquires main as HD does.
- **rustls takes only X.509 v3 certificates** (2026-10-14): macOS's
  `openssl` (LibreSSL 3.3) makes a v1 certificate with
  `req -x509` and no extensions, and `camstead-ftps` then stops with
  "error initialising Rustls" (libunftp's `with_single_cert`). Add
  `-addext subjectAltName=IP:<address>` (or DNS:), which makes it v3.

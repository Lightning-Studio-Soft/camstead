# QA tools: test cameras and scripts
Read before writing or running a hub QA script, or using mediamtx, ffmpeg test patterns or headless Chrome. A brand's fakes: its section in `hub/agent-notes/lan-drivers.md` or `hub/agent-notes/cloud-drivers.md`; hub features and app journeys: the root's `agent-notes/qa.md`.

## A camera without a camera

From `hub/`:

| Goal | Command |
|---|---|
| A camera without a camera (QA) | `mediamtx`, plus `ffmpeg -re -f lavfi -i testsrc2=size=896x512:rate=10 -c:v libx264 -preset ultrafast -tune zerolatency -g 10 -pix_fmt yuv420p -f rtsp rtsp://127.0.0.1:8554/qa`, added as an `rtsp` camera; detections from the console (`POST /dev/cameras/{id}/simulate/person`) |

## Traps: a nearly full disk

- **A hub on a nearly full disk deletes its own recordings** (2026-10-17):
  Clip storage's default keeps 10 % free, so on a disk over 90 % full the disk
  guard deleted every continuous segment (and event clip) a minute after it
  was written: the first QA run found none. QA hubs set `keepFreePercent` to 1
  (`docs/qa/2026-10-17-hub-recording/lib.sh`). Tests pass `watch_disk: false`.
- **`make check` needs 10 % free where `TMPDIR` points** (2026-10-17): with
  `TMPDIR` under a home disk 95 % full,
  `exports_join_minutes_into_one_video_in_parts_through_the_tunnel` got `409
  disk_full` (exports keep Clip storage's free share). Point `TMPDIR` at a
  disk with room (the tmpfs, while it has some).

## Traps: mediamtx

- **Parallel mediamtx QA runs collide on more than RTSP**: RTP/RTCP (UDP
  8000/8001; mediamtx wants an even RTP port) and MoQ (TCP 8892) too.
  `docs/qa/2026-10-17-media-storage/pattern_qa.sh` sets its own
  `rtpAddress`/`rtcpAddress` and `moq: no`.
- **mediamtx's RTP ports clash between QA cameras**: each listens on
  8000/8001 for RTSP over UDP unless told, and a second one exits
  ("address already in use"). Give each its own `rtpAddress` and
  `rtcpAddress` (the G.711 and H.265 scripts do).

- **mediamtx ignores an RTSP URL's query**: `/cam/realmonitor?channel=1&subtype=0`
  and `…&subtype=1` are one path (`cam/realmonitor`), so a QA test pattern
  is both streams (in `docs/qa/2026-10-18-brand-presets` a Dahua's sub
  stream is the main pattern). The hub still asks for each, and its ingest
  takes the query fine there; a real Dahua's `Content-Base`
  (`…subtype=0/`, then `trackID=0`) isn't checked.

Its RTP-Info without a path's query, and Xiongmai's paths: `hub/agent-notes/media.md` "Traps: RTSP ingest and retina", `hub/agent-notes/lan-drivers.md` "Traps: Xiongmai DVRIP".

## Traps: test patterns and ffmpeg

- **ffmpeg's null output can invent duplicate-DTS warnings by rounding.**
  For timestamp checks on the camera's variable-duration frames, use
  `-c:v wrapped_avframe -enc_time_base demux -fps_mode passthrough -f null -`.
  Confirm actual packet DTS with ffprobe before changing the recorder.
- **ffmpeg reads stdin, even in a `while read` loop's body** (2026-10-17):
  it ate the next lines of the segment list, so every other minute was
  fetched by a cut-off id and "failed". QA scripts pass `-nostdin`. And
  websocat's `-H` takes several values: written before the URL it
  swallows it ("No URL specified"); put it after, as `-H="Name: value"`,
  and receive with `-u`, not `-U`.
- **The test pattern's beep isn't where ffmpeg put it** (2026-10-17): the
  same lavfi graph published over RTSP declares its sound 190–215 ms after
  the picture, and ffmpeg's own RTSP client sees exactly that. Sync in QA
  is measured against that reference (`pattern_qa.sh` records one), not
  against 0.
- **The test pattern's sound offset was AAC's own** (2026-10-18): with
  G.711, ffmpeg's RTSP client hears the beeps 0–1 ms after the flashes,
  not the 190–215 ms of ADR 0040's AAC runs (the encoder's priming).

## Traps: QA scripts and headless Chrome

- **In QA scripts, background the binary, not a shell function**: `fn &`
  gives `$!` of a subshell, `kill` leaves the child running, and a child
  holding the script's output pipe hangs the caller.
- **Headless Chrome's singleton socket must fit a Unix socket path**
  (107 bytes): in `nix develop` with `TMPDIR` under a worktree it aborted
  ("Socket path too long"). QA scripts start it with a short `TMPDIR`
  (`mktemp -d /dev/shm/…`).
- **The console's soak report puts `camera` before `second`** (since the
  G.711 change): a QA script grepping `report={"soak":"sub","second":`
  finds nothing although Chrome played. Match the camera too
  (`grep -oE 'report=[{]"soak":"sub",("camera":"[^"]*",)?"second":[^}]*[}]'`;
  the Dahua and macOS/Windows QA scripts were fixed so, 2026-10-21).

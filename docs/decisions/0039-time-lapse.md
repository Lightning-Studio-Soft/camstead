# Time lapse from keyframes, built by the hub

**Narrowed by ADR 0106 (2026-10-25):** for a camera with no picture of its
own, the hub decodes a single H.264 keyframe into a JPEG when a picture is
asked for. It still never decodes a stream and never encodes video; time
lapse is unchanged.

## Context

Reolink parity (docs/FEATURE_PARITY.md) asks for time lapse. Decided
(2026-10-05, ADR 0005): the hub provides it when a camera can't. The E1 Pro's
HTTP API has no time-lapse command (the 2026-10-05 probe), and nothing in
reolink_aio 0.21.17 (MIT) starts one, reads one or lists one on the card: no
command, no ability flag, no recording type (checked 2026-10-17). The hub
never re-encodes video (its own engine, ADR 0001; ffmpeg is never a runtime
dependency), runs on small machines and in the app, and the E1 family freezes
when it serves both streams.

## Decision

1. **Keyframes, not decoding.** A keyframe decodes on its own, so the hub
   keeps the first one at or after each interval (1 s to an hour) and writes
   it as one frame of a fragmented MP4 (the clip muxer; one fragment a frame,
   each `90000 / fps` ticks), played at 10–60 fps. A camera's keyframe
   interval bounds it: one frame every 4 s at most on the test E1 Pro's sub
   stream. After a hole it goes on from the next keyframe, never with a burst.
   A keyframe whose parameter sets differ from the file's (the other stream, a
   new encoder setting) is left out: it wouldn't decode with the file's.
2. **A clip.** The file is a kept clip with `timelapse`, so History lists it,
   it plays while it grows, the storage target copies it, deleting it works as
   for any clip; the timeline leaves it out (its length isn't the time it
   covers). At most 50,000 frames and 1 GiB.
3. **Per camera:** started and stopped by hand, or every day at a local time
   (DST-safe; a hub that was off at the time takes what's left of that day's
   span). Owners and admins. A run is kept in `meta`, so a restarted hub goes
   on with the same file.
4. **One stream at a time.** On a camera that serves one stream at a time a
   Standard time lapse holds nothing: it takes sub's keyframes while sub
   flows, so the minutes someone watches HD are missing. Anything else holds
   its stream, as HD does. Battery cameras can't (they'd stay awake).

## Consequences

- Any camera and driver gets time lapse, with no CPU for video.
- A frame's picture is a keyframe's: sharp, but the rate is the camera's
  keyframe interval at best (seconds), so it's for hours and days, not
  seconds.
- A day at one frame a minute of the E1 Pro's sub stream is about 1,440
  frames of ~30–60 KB: 40–90 MB, 48 s at 30 fps.
- Not done: a camera's own time lapse (Reolink's app may have one on some
  models; nothing documented reaches it), audio, a scheduled span over a
  day.

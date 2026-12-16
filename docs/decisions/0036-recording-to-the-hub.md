# Recording to the hub, and one timeline per day

## Context

Decided (2026-10-17): match the features of Reolink's app. The biggest recording gap: the hub kept
only event clips and manual recordings. Around-the-clock video went only to
Camstead cloud (ADR 0029, 60 s sealed segments) or to the camera's card
(ADR 0033). Reolink's NVRs and Home Hub record 24/7 or on a schedule to
their own disk, and show one timeline a day. Hubs run on small machines,
on the home network, sometimes in the app itself (Phone only, ADR 0018);
the E1 family freezes when it serves both streams at once.

## Decision

1. **Per camera: off, events, 24/7, or a schedule** (`LocalRecordingPlan`,
   `PUT /v1/cameras/{id}/local-recording`, owners and admins). Schedules are
   the cloud plans' own (hours on days, or while Away/Home) and are decided
   by the same `records_now`. Off means no clips at all (events keep their
   pictures); 24/7 and schedules record event clips too. One stream per
   camera; battery cameras record events only.
2. **Segments in the clip store.** Continuous video is one-minute
   fragmented MP4s written by the cloud recorder's segment writer
   (`segment.rs`, shared), as `clips` rows with `segment` = the stream. So
   the storage target copies them, `GET /v1/clips/{id}` plays them from the
   hub or the target, and every deletion removes the copy. History doesn't
   list them unless saved.
3. **Placed by the camera's clock.** A segment ends at the first keyframe
   past a minute and the next starts with it. Start times come from the
   camera's RTP timestamps anchored to the hub's clock, so a camera that
   pauses and catches up loses nothing and leaves no false gap; a camera
   clock that drifts (ahead by 0.3 s, or behind for a whole minute) is put
   right at the next cut.
4. **Gaps are stored with their reason** (`recording_gaps`): no video (3 s
   of silence, a timestamp jump, a reconnect), privacy mode, a full disk,
   the hub paused or behind. Logged, shown on the timeline, and in the
   status as "waiting since".
5. **Single-stream cameras:** a Standard plan never holds the sub stream;
   it records what flows, sub or main while HD is watched. The app offers
   Standard only there.
6. **Retention per camera** (1–365 days), pruned hourly. When the disk is
   full, "delete oldest" frees segments before any event clip.
7. **One timeline per camera and day** (`GET /v1/cameras/{id}/timeline`):
   the hub merges its clips, continuous runs, events without video, gaps,
   the SD card's recordings and cloud clips, each source reported as ok,
   off, unavailable or skipped. The app asks for the card on its own (a
   search pauses the E1 Pro's video ~10 s); the hub caches a card's day.
   Scrubbing plays the hub's own video first, then the cloud, then the card.
8. **Phone only records too**, but only while the app runs; the app says
   so, and a suspended app shows as "App not running" gaps. "Use as hub"
   (Android's foreground service) records like any hub.

## Consequences

- A minute of the test E1 Pro's Standard stream was 0.5 MB at a still
  scene (up to ~7.5 MB at its 1 Mbps cap): a week of Standard 24/7 is
  5–75 GB; HD at 3 Mbps is ~1 TB a month. Clip storage's keep-free rule and
  the target's `hubDays` decide what stays on the hub.
- Event clips duplicate a little of the continuous video; History stays as
  it was.
- Opening the timeline searches the card at most once per cache period,
  which can put a short `no_video` gap in an E1 Pro's 24/7 video.
- Not done: audio, HD SD files, thumbnails per segment, exporting a span of
  continuous video, a hub-off gap after a restart (the hole shows, with no
  reason).

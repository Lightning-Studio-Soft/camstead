# Privacy mode

## Context

Reolink cameras have a privacy mode ("sleep"): Baichuan cmd 574 reads it,
575 sets it, and the camera pushes cmd 623 to every subscriber when it
changes (also after a change from the hub, and once on each subscription).
The test E1 Pro also turns its lens away. The Reolink app or another
Camstead phone can switch it at any time.

## Decision

- The camera's word is the state. The hub reads privacy before a camera
  shows as online after every (re)connect, follows pushes, and after a
  switch reports what the camera reads back (`privacy_unchanged` if it kept
  its state).
- While private the hub keeps no video: it stops both streams and refuses
  to restart them, closes every viewer, drops the GOP cache, pre-roll and
  cached snapshots, ends open events and manual recordings (kept up to that
  point), and ignores detections. Snapshot, live, manual recording and PTZ
  answer `409 privacy`. The siren still works; it shows nothing.
- If the camera becomes unreachable while private, the hub keeps it private
  until the camera says otherwise. At hub start the state is unknown until
  the first read; the camera itself streams nothing while asleep.
- Any paired device may switch it, like Home/Away. Camera settings stay
  owner-only.
- Streams woken from privacy retry every second for ten attempts (the E1
  Pro answers RTSP with 404 for a few seconds), so live view comes back in
  about 6 s instead of 11 s and stays inside the app's 12 s first-frame
  limit.

## Consequences

`CameraStatus` gains `privacy` and `Capabilities` gains `privacy` (omitted
when false). The app shows the privacy panel instead of video and never an
old picture. Members can pause recording and alerts for everyone; per-device
permissions (`FEATURE_PARITY.md` → Share device) may restrict this later.
Privacy masks are a separate feature.

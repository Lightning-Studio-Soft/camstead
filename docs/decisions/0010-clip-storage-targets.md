# Clip storage targets: NAS folder or bucket

## Context

Phase 2 asks for recording to the owner's NAS or S3-compatible bucket, with
a week of clips playing back from there. The hub records event clips as
fMP4 to its own disk, and the app plays them through the hub's API (pinned
TLS, LAN or rendezvous). Hubs run on small machines with small disks, and
the target can be slow, full or briefly unreachable.

## Decision

1. **Record locally, copy after.** Recording never waits on the network. A
   background task (every 30 s) copies each finished clip and its thumbnail
   to `camstead/<camera>/<yyyy>/<mm>/<dd>/<clip>.mp4|.jpg` on the target.
2. **One library for both targets:** `object_store` (Apache Arrow, Apache-2.0)
   for a local folder (a NAS mounted on the hub machine, or Home Assistant's
   `/share`) and for any S3-compatible service. Path-style requests, so
   MinIO, Garage, R2, B2 and NAS apps work.
3. **The hub stays the only door.** The app never talks to the NAS or bucket.
   `GET /v1/clips/{id}` streams the copy (with `Range`) once the hub drops
   its own video (`hubDays` after copying; thumbnails stay on the hub).
   Credentials stay on the hub, like camera passwords: the secret is
   write-only in the API and never logged.
4. **Each copy remembers its target** (`clip_targets` / `clip_copies`).
   Switching targets never strands clips. A place keeps its id when its
   credentials change.
5. **Deletion has one path.** A SQLite trigger queues the copy of every
   deleted clip (delete, retention, event or camera removal). The copier
   removes queued files, retrying until the target answers.
6. **A target must prove itself before saving:** write, read back and
   delete a probe file.

## Consequences

No continuous (24/7) recording yet. Copies are whole clips, at most a few
tens of MB each. Playback from a bucket costs one hub hop, but the app's
transport, pinning and remote access stay as they are. Servers that ignore
`Range` (rclone's S3 server) still work: the hub reads the whole clip and
cuts it. A trim brings the video back to the hub first. Encryption at rest
is the target's job (bucket SSE or an encrypted NAS volume) for now.

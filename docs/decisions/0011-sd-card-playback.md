# SD card playback through the hub

## Context

Many cameras record to their own SD card, and the test E1 Pro holds
weeks of motion recordings there. Phase 2 asks for SD-card playback and a
timeline. The app must keep talking only to the hub: pinned TLS, the same
API on the LAN and remotely, and no camera credentials on phones.

## Decision

1. **Proxy, don't copy.** The hub lists a day's files on demand and streams
   a file through `GET /v1/cameras/{id}/recordings/{id}` with `Range`. The
   card stays the store, and the hub stores nothing.
2. **Driver trait methods** (`sd_days`, `sd_files`, `sd_download`), which
   are unsupported by default. Reolink implements them with `Search` and
   `Download`. A camera advertises `capabilities.sdCard` from `GetHddInfo`.
3. **UTC on the wire.** Cameras report local times. The hub derives the
   camera's offset from `GetTime` against its own clock, rounded to a
   quarter hour. It shifts recordings made in the other half of the year by
   the DST amount, using the `_DST` flag in Reolink file names.
4. **Ids are opaque** (base64url of the camera's path). The driver accepts
   only paths the camera could have given, so nothing else reaches a URL.
5. **One SD request at a time per camera,** held until a download's last
   byte. The E1 Pro garbles replies and stalls RTSP when requests overlap.
6. **Sub-stream files only** at first: about 0.9 MB per 30 s, and fast
   enough over the remote tunnel.

## Consequences

Playback needs the camera to be online and awake (privacy mode refuses).
A busy camera makes the first recording slow, from a few seconds up to
about 20. The app pauses live video while Recordings is open. HD files,
merged continuous playback and thumbnails per recording are later work.

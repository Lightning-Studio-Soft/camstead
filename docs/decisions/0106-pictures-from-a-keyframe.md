# Pictures from one H.264 keyframe for cameras with none of their own

Date: 2026-10-25. Status: accepted. Narrows ADR 0001
and ADR 0039, which said the hub never decodes or re-encodes video: it
now decodes a single keyframe when a picture is asked for. It still never
decodes a stream and never encodes video.

## Context

- Many cameras have no picture of their own:
  - RTSP cameras added through a brand preset without a `snapshot`
    address (53 of the 85 presets with no driver of their own, ADR 0052);
  - ONVIF cameras whose `GetSnapshotUri` gives nothing;
  - the plain RTSP brand.
- Those cameras got no thumbnail, no event picture and no alert picture.
  The app hides pictures whenever `capabilities.snapshot` is false (the
  camera tile, the grid, live view's placeholder, detection zones and
  privacy masks).
- Every one of them sends video the hub already receives. A keyframe
  decodes on its own (time lapse relies on it, ADR 0039).

## Decision

1. **The hub decodes one H.264 keyframe into a JPEG** for those cameras,
   only when a picture is asked for:
   - `GET /v1/cameras/{id}/snapshot` and `CameraManager::snapshot` (the
     thumbnails of clips, time lapses and automations go through it);
   - event pictures, which alerts, mail and the MQTT bridge take.

   H.265 cameras stay without pictures. Nothing else is decoded.
2. **Cisco's OpenH264, built from source**, through the `openh264` crate
   0.9.9 (BSD-2-Clause) with its `source` feature only. Its `libloading`
   feature, which loads Cisco's binary at runtime, is never on. The JPEG
   comes from `jpeg-encoder` 0.7.1 (pure Rust, "(MIT OR Apache-2.0) AND
   IJG"). Both live in a new crate, `camstead-picture` (MPL-2.0 like the
   hub).
   - The picture is the keyframe's size.
   - Its range and matrix come from the SPS's video signal type and are
     turned into JPEG's full-range BT.601.
   - A fresh decoder is made for each picture, on a blocking thread, at
     most two at once.
   - The SPS is read before anything is decoded. The crate refuses a side
     over 8192, more than 36,864 macroblocks (4096 × 2304, OpenH264's own
     limit) and units over 16 MiB.
   - Garbage, H.265 and a frame that isn't a keyframe are errors, never
     panics.
3. **Which cameras.** A camera gets pictures from its video when all of
   these hold:
   - its driver has no picture of its own (its `capabilities.snapshot` is
     false);
   - it has an H.264 stream the hub registered;
   - its video is on the LAN (no `capabilities.cloud_video`);
   - it isn't a battery camera, and its driver doesn't open streams only
     on demand (GoPro, Roborock, Matter). Opening a stream would wake the
     camera, or hold one of the few sessions it serves.

   A camera whose own picture works keeps using it, for events too.
4. **The effective capability.** The hub reports `capabilities.snapshot =
   true` for those cameras. It works this out each time it shows a camera
   (`Runtime::capabilities` in `cameras.rs`, behind the API, the WebSocket
   and the MQTT bridge), from what it stored: the driver's capabilities and
   each stream's codec.
   - It isn't stored. `info_json` keeps the driver's own answer, so a
     driver that reads the camera again doesn't undo it, and the hub can
     still tell the camera's own picture from its own.
   - A camera restored at start or from a backup has it at once, from its
     stored streams.
   - A stream that turns out to send H.265 turns it off with the next
     `camera` message.
5. **Which keyframe** (`camstead-hub/src/pictures.rs`):
   - The one that starts the asked stream's cached group of pictures (sub
     by default, then main).
   - None cached: the stream is held open (acquire, start) until its next
     keyframe, at most 8 s, then let go. Failing that, the other stream's
     cached one.
   - An event's picture waits up to 4 s for a keyframe from after the
     event began (1 s before it was reported). Failing that, it takes the
     newest one there is. Alerts wait 10 s for their picture.
   - The existing 2 s cache still applies.
6. **One stream at a time** (ADR 0039, as time lapse): on a camera that
   can't serve both streams, a picture holds nothing. It takes a keyframe
   from whichever stream flows: sub, or main while someone watches HD. So
   it never pauses a viewer's HD, never opens a second stream and never
   swaps them.
7. **Privacy mode refuses**, before the wait and after it:
   `ensure_not_private`, and a private source, which has dropped its frames
   and doesn't start.
8. **Builds:** the `keyframe-pictures` feature of `camstead-hub` (on by
   default) brings in `camstead-picture`. It's on in every build: the hub
   (Linux, macOS, Windows, Docker) and the hub inside the app (Android's
   three ABIs and iOS), which all build OpenH264 with their own C++
   compiler. Android links the NDK's libc++ statically (`c++_static` and
   `c++abi`): the app ships no `libc++_shared.so`. iOS links the system's
   libc++.
9. **Licences:** `NOTICE` carries OpenH264's BSD-2-Clause notice and
   jpeg-encoder's, with the IJG statement. The downloads take `NOTICE`
   from the root (`hub/release/package.sh`), and the app's Licenses screen
   lists both.

## Consequences

- Thumbnails, event pictures and alert pictures for every H.264 camera on
  the LAN, with no change in the app.
- A picture from the video is as old as the camera's last keyframe (1–4 s
  on most cameras, longer on some). A camera's own picture is the frame
  now.
- CPU only when a picture is asked for, at most one a stream every 2 s
  (the cache). The app refreshes each tile every 10 s. A release build on
  the dev machine (x86_64, OpenH264's C without assembly, the machine
  busy) took 3 ms for a 640×360 keyframe, 21 ms for 1080p and 84 ms for
  4K, JPEG included.
- The hub's downloads grow by about 0.6–0.7 MB a binary (Linux and macOS,
  against the build from `573bae9f`). The Linux ones now also link
  `libstdc++.so.6`, at its oldest symbol versions (`GLIBCXX_3.4`), which
  every glibc system and the distroless image have.
- OpenH264 is C++ (with assembly on ARM, and on x86 where NASM is
  installed) and reads the cameras' data. A crash there takes the hub
  down, since a release build aborts and a C fault is a fault. It only
  reads keyframes from cameras the owner added, after the SPS check and
  the size bounds. OpenH264 is fuzzed in OSS-Fuzz.
- **H.264 patents:** Cisco pays the royalties only for the OpenH264 binaries
  Cisco itself distributes, not for a build from source, as here.
- Windows wasn't built when this was decided. OpenH264 builds with MSVC
  there, and without NASM it skips its x86 assembly.
- Not done:
  - H.265 (no decoder);
  - MJPEG streams (refused when added);
  - a picture newer than the last keyframe (that would mean decoding
    the frames after it);
  - pictures for battery and maker-cloud cameras from their video.

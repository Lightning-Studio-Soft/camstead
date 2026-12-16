# Motion zones, sensitivity and privacy zones on every camera

Date: 2026-12-04. Status: built. Motion zones with sensitivity, and privacy
zones, on every camera (v1 items). Narrows ADR 0001 and ADR 0106 once more:
the hub may now decode a camera's sub stream, not only one keyframe. It still
never encodes video.

## Context

- Detection zones and privacy masks existed only as Reolink's own camera
  settings (`GET/PUT /v1/cameras/{id}/detection` and `…/privacy-masks`,
  `capabilities.detectionSettings` and `privacyMasks`). Every other driver
  returns "unsupported" (`camstead-core/src/driver.rs`), so a Tapo, an
  ONVIF camera or a plain RTSP camera can't be told where to look or what
  to hide.
- **Which drivers give positions.** None did: `DriverEvent::Detections` is
  a set of kinds. Checked by driver:
  - Dahua's IVS events (`CrossRegionDetection`, `CrossLineDetection`,
    Amcrest and the white labels) carry `Object.BoundingBox` (or
    `Objects[].BoundingBox`) as `[left, top, right, bottom]` on an
    8192 × 8192 grid. The driver read the object type and dropped the box.
  - ONVIF puts boxes in the analytics **metadata stream** (`tt:Frame`,
    `tt:Object/tt:Shape/tt:BoundingBox`), a separate RTSP track the hub
    doesn't take; ONVIF rule-engine events (ADR 0051) carry no box.
  - Frigate (a bridge) has boxes in its MQTT and API events; Hikvision's
    AcuSense `targetRect` exists on some firmware only. Neither is read
    today.
  - Reolink (Baichuan AI pushes), Tapo, the maker clouds and plain RTSP
    give none.
- **The hub already decodes H.264** with OpenH264 built from source
  (ADR 0106, `camstead-picture`), one keyframe at a time.
- **Costs, measured on a desktop** (2026-12-04, x86_64, 32 threads,
  OpenH264's C without NASM, release build, load average 80: every number
  is pessimistic; `cargo run --release -p camstead-picture --example
  zones_cost`, testsrc2 at 15 fps, a keyframe every 2 s):

  | Stream | Decode every frame | of which the 64 × 36 luma grid | Keyframes only | OpenH264 encode |
  |---|---|---|---|---|
  | 640 × 360 (a sub stream) | 2.65 ms a frame, **4.0 % of a core** | 0.29 ms | 2.35 ms each, **0.12 %** | 3.3 ms a frame, 5 % |
  | 1280 × 720 | 10.5 ms, 15.8 % | 1.1 ms | 8.6 ms, 0.43 % | 12.1 ms, 18 % |
  | 1920 × 1080 (a main stream) | 17.4 ms, 26.1 % | 1.8 ms | 16.0 ms, 0.88 % | 24.3 ms, 36 % |

  testsrc2 changes everywhere in every frame; a real camera's P frames decode
  faster.
- **The phone hub (armv7, estimated, not measured):** no armv7 phone was
  tried. OpenH264 has NEON assembly on ARM; a Cortex-A53/A55 core at 1.5–2 GHz
  is about 4–8 times slower than this machine's core on this work. A 640 × 360
  sub stream at 15 fps would then take about **16–32 % of one core** decoded
  in full, and about **0.5–1 %** keyframes only.

## Options weighed

### Zones

1. **The camera's own zones only** (as Reolink). Free, but only brands
   with a driver for their settings, which is the gap.
2. **Filter by position where the camera gives one.** Free (a box test per
   event). Covers Dahua and its white labels now, ONVIF analytics and
   Frigate later. Most cameras give none.
3. **The hub's own motion detection, every frame of the sub stream
   decoded.** Works on every H.264 camera the hub receives. 4 % of a core a
   camera here; 16–32 % on a phone.
4. **The hub's own motion detection on keyframes only.** Almost free
   (0.12 %), every camera and the phone too, but it sees only one picture
   every 1–4 s: short movements are missed and an event starts up to one
   keyframe interval late.
5. **Object detection (a neural network) on the hub.** Would filter people
   by place on every camera. Tens of milliseconds a frame on a CPU and a
   model to ship: not v1.

### Privacy zones without a camera-side mask

A. **Mask the hub's pictures, draw the mask over video in the app.** The
   hub blacks out the areas in every JPEG it makes or passes on (snapshots,
   event and alert pictures, clip thumbnails); the app draws them over live
   and recorded video. No CPU on the hub beyond a JPEG (a few ms a
   picture). The video itself, live and recorded, still holds the area: a
   download, an export, the hub console, Home Assistant or a changed app
   shows it.
B. **Re-encode everything with the mask burnt in.** Live view, clips and
   24/7: decode and encode both streams. About 4 + 5 = 9 % of a core for a
   sub stream and 26 + 36 = 62 % for a 1080p main stream, per camera,
   all the time, here; several cores per camera on a phone, so impossible
   there. Every recording loses quality, live view gains latency, and it
   ends ADR 0001's "never encodes video".
C. **Re-encode only the sub stream** (event clips and grid tiles). 9 % of
   a core a camera here. HD live view and 24/7 recordings (main stream)
   would still show the area: a partial promise, harder to explain than A.

## Decision

1. **Zones are the hub's, per camera, stored by the hub** (the `cameras`
   table's `hub_zones` column, JSON, in backups with the camera):
   - `GET`/`PUT /v1/cameras/{id}/hub-zones` (`contracts/hub-api.md` →
     "Hub zones"; owner writes, admins read; revisions as every settings
     editor). `motion`: on or off, a sensitivity 1–10 (5 by default) and a
     32 × 18 grid of cells, the whole picture by default. `privacy`: on or
     off and up to 8 rectangles in fractions of the picture.
   - A read-only `status` says how each works on this camera: motion
     `positions` (the camera gives boxes), `pixels` (the hub decodes every
     frame), `keyframes` (the hub decodes keyframes only), `off`, or
     `unavailable` with a reason (H.265, battery, on demand, the maker's
     cloud, no stream); the detector's measured CPU share.
   - The camera's own zones and masks stay the camera's. The app opens the
     camera's page where the driver has one (`capabilities.detectionSettings`,
     `privacyMasks`: Reolink now, Tapo later) and the hub's page otherwise:
     a driver that gains them moves its cameras to the camera's page, with no
     app change.
2. **Positions first.** `DriverEvent::Positions` carries a camera's boxes
   (fractions of the picture, 0–10,000). With motion zones on, a kind with
   a box seen in the last 2 s counts only while a box of that kind touches
   the zone: its bottom centre (where a person stands) inside a zone cell,
   or a quarter of the box over zone cells. The Dahua driver sends them.
3. **The hub's motion detection where there are no positions**
   (`camstead-picture::motion` decodes, `camstead_core::motion` decides):
   - The sub stream's luma averaged into a 64 × 36 grid; each block against
     a slowly updated background; a block changed when it differs by more
     than the sensitivity's threshold (sensitivity 10: 5 levels, 1: 32);
     motion when enough changed blocks lie in the zone (10: 1 block, 1: 12)
     in two analysed pictures in a row; it ends 3 s after the last.
     A change over most of the picture (lights, infrared switching, the
     camera's exposure) is light, not motion: the background is reset.
   - Analysed at most 5 times a second however fast the camera sends.
   - Blocks under a privacy zone never count.
   - With the detector running, motion events are the hub's (the camera's
     own motion can't be placed), and a person, vehicle or pet with no box
     counts only if the hub saw motion in the zone within 3 s. A doorbell
     press and crying are never filtered.
   - **Only where the hub can afford it.** Each detector measures its own
     decode time. The detectors together may use a quarter of the hub's
     cores (at least half a core), and a quarter of one core on a phone
     (Android, iOS). A camera whose full decode doesn't fit falls back to
     keyframes only, and back when there's room again. Never on H.265,
     battery, on-demand or maker-cloud cameras (as ADR 0106's pictures);
     there the status says why and detections pass unfiltered.
4. **Privacy zones: A, the camera's own mask first.**
   - Where the driver has a mask (Reolink now, Tapo later), the app's
     Privacy zones page is the camera's: the camera blacks the area out of
     its video, recordings included.
   - Otherwise the hub's own zones: every JPEG of the camera's picture the
     hub serves or keeps goes through `camstead_picture::mask_jpeg` (decoded,
     the areas painted black, encoded again) at the hub's two choke points,
     `CameraManager::snapshot` and the event picture, so thumbnails, alert
     pictures, mail, MQTT and automations' thumbnails are masked. **A
     picture that can't be masked isn't served** (an error), never served
     unmasked.
   - The `Camera` the hub sends carries `privacyZones` (the areas, when on),
     and the app draws them, black, over live view, the grid and History's
     player, in the video's own rectangle.
   - **Said plainly**, in the app's helper text ("Recordings still show
     it.") and in `docs/cameras.md`: without a camera-side mask the video
     itself, live and recorded, still holds the area. Downloads, exports,
     time lapses (keyframes as they came), the hub console and Home
     Assistant show it; another app or a changed one can too.
   - **Why not B or C:** B costs most of a core per HD camera here and is
     impossible on the phone hub, lowers every recording's quality and
     makes the hub an encoder; C leaves HD and 24/7 unmasked, so its promise
     would be as partial as A's at 9 % of a core a camera. A is honest,
     free, and the camera's own mask, where there is one, is the real
     guarantee. If guests must never receive the area, C for guests' live view is the follow-up to weigh.

## Consequences

- Every H.264 camera on the LAN gets motion zones and a sensitivity, and
  plain RTSP cameras, which had no events at all, get motion detection.
- CPU: about 4 % of a core per camera here for full decoding of a 640 × 360
  sub stream, measured live by each detector and shown in the app; on a
  phone most cameras run keyframes only, which sees movements later and can
  miss short ones.
- OpenH264 now reads P frames too: a larger surface than ADR 0106's single
  keyframes (still bounded by the SPS check; OpenH264 is fuzzed in
  OSS-Fuzz). A crash takes the hub down.
- Positions are only Dahua's so far; ONVIF's metadata stream, Frigate and
  Hikvision's boxes are follow-ups.
- Privacy zones without a camera-side mask hide the area from people using
  the app as intended, not from the files.
- Detection on keyframes only and the armv7 numbers are estimates until
  measured on a phone.

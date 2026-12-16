# A native Tapo driver, and streams that aren't RTSP

Date: 2026-10-21. Status: built.
Builds on ADR 0017 (camera code in the hub), 0024 (channels), 0044
(secrets sealed in Phone only), 0050 (G.711) and 0052 (brand presets).

## Context

Wired Tapo cameras give RTSP and ONVIF after a Camera Account is made. Battery
cameras, the cameras behind an H200 or H500 hub, presets, privacy, the light,
the siren and talk need Tapo's own local protocols: the local API on HTTPS 443
and an encrypted stream on TCP 8800. Both log in with the owner's TP-Link
account password, which the camera checks itself on the home network
(go2rtc's `pkg/tapo` and pytapo, both MIT). **Decided (2026-10-21)
to support it although the hub must keep that password.**

## Decision

1. **The cloud password, kept like a camera password.** `cloudPassword` on
   `POST /v1/cameras` and `PUT /v1/cameras/{id}/password`;
   `cameras.cloud_password`, sealed with the phone's key in Phone only
   (place `camera-cloud-password`), lost with it, carried by backups and by
   "Move to a hub"; kept only for brands that take it (`tapo`). A driver gets
   it as `extra.cloudPassword` at restore and `options.cloudPassword` when
   added, never returns it in `extra`, and the hub strips it from anything it
   stores. It's never logged and never leaves for anything but the camera:
   the secure and TPAP logins prove it without sending it; the old plain
   login sends its MD5 over the pinned TLS; the stream sends a Digest of its
   hash. No email: the local user is always `admin`.
2. **One try, then 30 minutes.** A refused password is held per address and
   password for the API and the stream alike; a camera that says it's blocked
   (`-40404`, `sec_left`) holds every login to it, `LockedOut`. The login kind
   (plain, secure, TPAP) is asked once and kept, so a restart sends only the
   login itself. TPAP's SPAKE2+ is checked against pytapo's own numbers.
3. **Streams that aren't RTSP** (`camstead_core::frames`). A `FrameSource`
   has `scheme()` and `open(stream, &StreamSource)`: one connection, logged
   in, as a stream of `MediaUnit`s: `Video { codec: H264|H265, data: Annex B
   access unit, ts90k }` and `Audio { format: Pcma|Pcmu|Aac + rate (8–48 kHz),
   channels, ASC; data; ts90k }`, on one 90 kHz clock that only goes forward
   within an open (`MediaUnit::ms_to_90k` for millisecond clocks). The engine
   takes one two ways: **by scheme**, from `DriverFactory::frame_sources()`
   (`MediaEngine::add_frame_source` at start; Tapo's `tapo://…`), or **by
   camera**, from `CameraDriver::frame_source()`, which wins over the link
   (`MediaEngine::set_source_with`; per-camera state such as a maker's
   account). It gives an open 20 s. `FrameError::Refused` and `LockedOut`
   hold the next try 30 minutes like an RTSP 401, and so does `Unsupported`
   (a model the driver doesn't speak); `Failed` takes the usual backoff. The
   engine feeds each NAL unit through the RTSP depacketizers, so the SPS's
   parameters, keyframes, the GOP cache, the 8 s stall, `retry_now`,
   privacy, single-stream mode, Opus for live view and the camera's own
   frames for clips are RTSP's; live view, recording, exports and time lapse
   need nothing new. The cloud-key brands (ADR 0060) use it by camera:
   `camstead_cloudkeys::FeedFrames` wraps a driver's `FeedOpener`, and their
   loopback RTSP bridge is gone. Ring (ADR 0061) joins the same way.
4. **`camstead-tapo`, brand `tapo`,** after ONVIF, before RTSP (an address
   added without a brand stays ONVIF's), in the hub and the hub inside the
   app. The `tapo` and `tapo-doorbell` presets name it `native` with
   `cloudPassword: optional` (tried only when it's given; ONVIF and RTSP as
   before otherwise); `tapo-battery` ("Battery cameras and hubs") is the
   driver's own with `cloudPassword: only`. A hub answers `choose_channel`
   with its cameras (by device id, kept in `extra`).
5. **Video:** with a Camera Account, RTSP and ONVIF through the ONVIF driver
   (its detections, person, vehicle and pet); otherwise the 8800 stream, HD or
   VGA, MPEG-TS with H.264 or H.265 and G.711. Battery cameras keep no warm
   stream: they stream while watched or recorded, each picture wakes them,
   and nothing asks them anything to see they're there (their hub is asked).
6. **Controls** over the local API: PTZ by steps while held, presets (no
   rename), privacy, the white light, the siren (the manual alarm), a picture
   now and talk in A-law over the stream. Doorbell presses are UDP broadcasts
   on 20005 (Tapo Control, Apache-2.0).

## Consequences

- Battery cameras, H200/H500 cameras and talk work locally with nothing sent
  to TP-Link while watching. The camera still needs "Third-Party
  Compatibility" on, and the owner's TP-Link password changes reach it only
  through TP-Link's cloud.
- Battery cameras and hub cameras have no detections here: they send them to
  TP-Link's cloud only. Doorbell presses work.
- Verified against a fake camera and a fake H200 (`tests/fake`) and a fresh
  hub with a headless viewer (`docs/qa/2026-10-21-tapo`). **Not verified on a
  real Tapo camera or hub**: the reply shapes beyond pytapo's reading, the
  child list's fields, the lock's counting, old firmware's TLS (rustls offers
  no RSA key exchange or CBC suites), PTZ step sizes, the picture request.
- Not done: dual-lens cameras' second lens, the floodlight models' own light
  API, the hub's own siren, detection logs, recordings on the card.

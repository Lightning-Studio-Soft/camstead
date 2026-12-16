# Frigate's cameras, through its API, restream and WebSocket

Date: 2026-10-23. Status: built.
Builds on ADR 0074 (bridges) and 0059 (frame sources).

## Context

Frigate is a widely used open-source NVR (MIT) with object detection. It
restreams every camera through its bundled go2rtc, publishes tracked
objects, sounds and motion on MQTT and, without a broker, on its own
WebSocket, and has a documented HTTP API with a login on its
authenticated port (8971, its own certificate) and none on its internal
one (5000).

## Decision

1. **`camstead-frigate`, brand `frigate`**, after Synology in the hub and
   the hub inside the app, through the catalog's `frigate` preset (a user
   and password; none for port 5000). Never probed.
2. **The address**: HTTPS on 8971 first, plain HTTP on 5000 at home only,
   each checked with `/api/version` (public). Frigate's certificate is
   pinned when its first camera is added.
3. **One try**: `POST /api/login`; `401` holds the password 30 minutes
   for that server and user. Its JWT goes as a bearer token and is never
   kept; Frigate doesn't refresh a bearer, so a `401` on a call or the
   WebSocket logs in again once (the password was taken). A `404` on the
   login (auth off) or no password sends nothing.
4. **Its cameras are channels** (`DeviceKind::Nvr`, by name, shown as
   "Front door" for `front_door`); one turned off, or without a go2rtc
   restream, is refused. Detections offered: motion, and what its
   `objects.track` lists (person, vehicles, animals).
5. **Live video from go2rtc's restream**
   (`rtsp://<frigate>:<go2rtc.rtsp.listen>/<stream>`): main is the
   camera's own stream, sub its `<camera>_sub` or other live stream (main
   again otherwise). go2rtc's RTSP login is read from `/api/config` (any
   signed-in user can) and kept in memory only, so the driver reads the
   restream itself as the camera's frame source (`frigate://…` links,
   `camstead_bridge::rtsp`): no stored link carries it. One DESCRIBE of
   each when a camera is added.
6. **Events from Frigate's WebSocket** (`/ws`, one per server, shared):
   `events` (`new`, `update`, `end` by id: person and face → person;
   cars, trucks, buses, motorcycles, bicycles, boats, plates → vehicle;
   animals and barks → pet; crying → cry; anything else → motion) and
   `<camera>/motion` (`ON`/`OFF`). No MQTT broker is needed.
7. **Snapshots** from `/api/<camera>/latest.jpg`. No PTZ (Frigate's
   onvif PTZ isn't used yet), siren or talk.

## Consequences

- Frigate's own detections become Camstead's events, with Frigate's
  object labels; recordings stay Frigate's.
- A viewer role is enough; a camera outside its role's list is a `403`
  (shown as offline).
- Checked against a fake only, with mediamtx as go2rtc's restream
  (`docs/qa/2026-10-23-bridges`); Frigate from nixpkgs needs its NixOS
  module (nginx, go2rtc, a detector) and wasn't run. Unverified: a real
  WebSocket's message order and `update` payloads, go2rtc's Digest on a
  real restream.

# Blue Iris's cameras, through its JSON interface and RTSP server

Date: 2026-10-23. Status: built.
Builds on ADR 0074 (bridges).

## Context

Blue Iris is a popular Windows NVR. Its web server has a documented JSON
interface (a two-step login, the camera list, alerts with its AI's
labels, pictures, PTZ) and its own RTSP server for every camera, both
behind its users. It can ban an address after failed logins, and bans
short User-Agents from outside the LAN.

## Decision

1. **`camstead-blueiris`, brand `blueiris`**, after Frigate in the hub and
   the hub inside the app, through the catalog's `blue-iris` preset (a
   Blue Iris user and password). Never probed.
2. **The address**: the web server's (81 by default): HTTPS first, plain
   HTTP at home only, each checked with the login's first step (a
   session; nothing secret sent). Every request carries a real
   User-Agent.
3. **One try**: the second step sends `MD5("user:session:password")`; a
   refusal holds the password 30 minutes for that server and user. A
   `403` (its auto-ban) is `locked_out`. An ended session logs in again
   once.
4. **Its cameras are channels** (`DeviceKind::Nvr`, by short name; groups
   and their cycles left out, a disabled camera refused).
5. **Live video from its RTSP server** on the web server's port,
   `rtsp://<server>:<port>/<camera>`, with the same user (Digest), as the
   camera's own stream source (no secret in the link). Main and sub are
   that one stream (`single_stream`). `CAMSTEAD_BLUEIRIS_RTSP_PORT`
   moves the RTSP port for QA, where a fake serves the JSON interface and
   mediamtx the streams.
6. **Events read every 2 s** while the hub watches: `camlist`'s
   `isMotion` or `isTriggered` as motion while on; each new `alertlist`
   alert as a pulse of what its AI saw (person, vehicle, animal from its
   memo and flags; motion otherwise; cancelled alerts left out). Alerts
   from before the subscription aren't news.
7. **Snapshots** from `/image/<camera>?session=`; **PTZ presets** 1–20
   (`ptz` buttons 101–120) on cameras Blue Iris says have PTZ.

## Consequences

- Every camera Blue Iris records reaches Camstead with one Blue Iris
  user (one with only view rights is enough for live, pictures and
  alerts; PTZ needs Blue Iris's PTZ right).
- Events come up to 2 s late (polling); Blue Iris's push (its alert
  actions' web requests and MQTT) isn't used.
- Blue Iris re-encodes unless "direct-to-wire" is on: H.264 and AAC by
  default, the camera's own codec otherwise.
- The hub's RTSP sound now goes off only after three PLAYs in a row whose
  RTP-Info leaves a track's start out (mediamtx does now and then over
  TCP), not after the first.
- Checked against a fake only, with mediamtx as its RTSP server
  (`docs/qa/2026-10-23-bridges`). Unverified: the wrong password's exact
  answer, the RTSP sub-stream syntax (not used), alertlist's order.

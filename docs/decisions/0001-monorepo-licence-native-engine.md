# 0001 — Monorepo, Apache-2.0, native Rust media engine

Date: 2026-10-04

**Back in force (2026-10-12, ADR 0026):** everything is open source in
this one repository. (ADR 0017 had planned a hub-only split; it was
reverted.) **The licence is superseded by ADR 0105 (2026-10-25):**
MPL-2.0 for the hub and the app, AGPL-3.0-only for the cloud, no CLA; the
driver SDK, driver kit, sample driver and contracts stay Apache-2.0 (ADR
0104, AGPL everywhere with a CLA, lasted a day).

**The engine's "no decoding" is narrowed by ADR 0106 (2026-10-25):** for a
camera with no picture of its own, the hub decodes one H.264 keyframe into
a JPEG (OpenH264, built from source) when a picture is asked for. It never
decodes a stream and never encodes video.

## Context

The research (docs/research/2026-10-camlink-research.md §4–§6) planned a hub
(Rust), a Flutter app, optional cloud helpers and shared contracts, and
recommended Apache-2.0. Phase 0 used go2rtc as a stand-in media server; it
can't keep the last GOP for instant live view and treats camera reboots as
errors. Decided on 2026-10-04: build our own engine in Rust, no go2rtc, and
our own auth.

## Decision

- One git repository with `hub/` (Rust workspace), `cloud/` (Rust workspace),
  `app/` (Flutter) and `contracts/` (API specs + fixtures asserted from Rust
  and Dart). Two Rust workspaces because the hub ships as a native/Docker
  binary and the cloud as arm64 Lambdas.
- Licence Apache-2.0 for everything. Code ported from MIT projects keeps
  attribution in `NOTICE`. No AGPL code (neolink).
- Media engine: retina (RTSP in) + str0m (WebRTC out), in-process, one camera
  connection per stream shared by every viewer, last GOP cached.
- Hub API: HTTPS with a self-signed certificate pinned at pairing, bearer
  device tokens, JSON (contracts/hub-api.md).

## Consequences

- No external media process to supervise; one binary to ship.
- We own WebRTC/RTSP edge cases (reconnects, timestamp jumps); a soak test
  is part of the hub's checks.
- Audio isn't sent in v1 (cameras send AAC; WebRTC needs Opus/G.711), so
  talk/listen waits for a transcoder or the ONVIF backchannel work.

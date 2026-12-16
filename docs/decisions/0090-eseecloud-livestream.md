# ESeeCloud's newer stream, beside bubble

Date: 2026-10-23. Status: built.

## Context

ADR 0081 reached ESeeCloud and dvr163 devices over their "bubble"
stream. go2rtc has a second source for the same apps' devices,
`eseecloud` (MIT, `pkg/eseecloud`, from its issue 1690): newer ESeeCloud
cameras (4K, H.265) don't answer `/bubble/live` but `GET /livestream/11`
(main) and `/12` (sub) with the device's login as HTTP Basic auth (`401`
without it). The answer's body is a description of the tracks
(`m=video 96 H265/90000`, `m=audio 97 G711/8000`) ending in an empty
line, then packets: `$`, three bytes, a 32-bit size and an RTP packet
whose payload is a whole Annex B frame or A-law, stamped in microseconds.
The same issue shows the camera's picture at `/snapshot?auth=<base64 of
user:password>`, RTSP at `/ch0_0.264` and ONVIF on 8888.

## Decision

1. **In `camstead-bubble`, brand `bubble`, the `eseecloud` preset**: one
   driver for both streams, so the owner picks ESeeCloud and the hub finds
   which. Bubble first on its ports (80, 34567, or the one typed); where
   nothing there speaks bubble, the newer stream on the port typed or 80.
   A login longer than bubble's 20 characters goes to the newer stream
   only.
2. **One try for the login, as ADR 0081**: a `401` on `/livestream/11`
   holds that device and login 30 minutes. A device that speaks neither is
   `unsupported`.
3. **Live video and sound as a frame source** (ADR 0059): main from
   `/livestream/11`, sub from `/12` (when it answers; else one stream),
   chunked or not, stamps unwrapped past 32 bits. `extra.proto` says
   which stream a camera plays.
4. **Pictures** from `/snapshot` (its own page's `auth`, with the same
   Basic header). Still no events or PTZ.

## Consequences

- Newer ESeeCloud cameras play without their maker's cloud, H.265 too.
- The login travels as Basic auth on the home network, as the device's
  own page sends it.
- Checked against the fake only (`docs/qa/2026-10-23-more-sources`).
  Unverified: a recorder's channel numbering on the newer stream (`/21`?),
  whether `/snapshot` takes the Basic header alone, audio other than
  A-law, the three bytes after `$`.

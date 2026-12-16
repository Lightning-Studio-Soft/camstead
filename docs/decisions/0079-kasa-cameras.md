# TP-Link Kasa cameras on the home network

Date: 2026-10-23. Status: built.

## Context

Kasa is TP-Link's older camera line (KC100 to KC420WS, EC60, EC70, the
KD110 doorbell). The catalog listed "Kasa" as an alias of Tapo, but Kasa
cameras speak neither Tapo's API nor RTSP or ONVIF. What they do keep
local (go2rtc's `kasa`, MIT): an HTTPS stream on 19443 (a self-signed
certificate), `GET /https/stream/mixed` with Basic auth of the TP-Link
account's email and its password in base64, multipart parts of H.264
access units and µ-law at 8 kHz; one client at a time (`503` for the
next). `get_sysinfo` on TCP 9999 (Kasa's XOR protocol) names the model.
Their detections go to TP-Link's cloud only.

## Decision

1. **`camstead-kasa`, brand `kasa`**, after Blue Iris in the hub and the
   hub inside the app, through its own catalog line (`kasa`, "TP-Link
   Kasa", alias "Kasa"; Tapo's alias list loses it). The TP-Link email
   and password are the camera's user and password, kept as any camera's
   (sealed in Phone only). The camera checks them itself; nothing goes to
   TP-Link.
2. **Adding**: `get_sysinfo` (best effort: model, name, MAC, firmware),
   then the stream once: the login's one try (`401` holds it 30 minutes
   for that camera and login), its first keyframe for the size, and
   whether sound comes. The certificate is pinned on first use.
3. **Live video and sound as a frame source** (ADR 0059): the stream's
   parts as units; main and sub are that one stream (`single_stream`).
   A `503` right after the last client closed is asked again twice,
   700 ms apart.
4. **No events, pictures, PTZ or siren**: Kasa keeps them in TP-Link's
   cloud. Health comes from the video.
5. `CAMSTEAD_KASA_PORTS` (`stream=…,info=…`) moves the fixed ports for
   QA's fakes, never the host.

## Consequences

- Kasa cameras reach Camstead with no cloud and no subscription, video
  and sound only.
- The EC71 (and maybe other older firmware) offers only RSA key exchange,
  which rustls doesn't: such a camera is refused as `unsupported` with
  that reason.
- Watching from Camstead holds the camera's one stream: the Kasa app's
  live view waits while the hub watches.
- python-kasa (GPL-3.0) wasn't read for code. Checked against a fake
  only (`docs/qa/2026-10-23-bridges/kasa_qa.sh`). Unverified on a real
  camera: the exact answer to a wrong login, the KD110's sound, the
  sysinfo fields' names on every model.

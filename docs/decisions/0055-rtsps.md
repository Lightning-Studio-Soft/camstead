# RTSPS: RTSP over TLS

Date: 2026-10-19. Status: accepted. Builds on ADR 0049 (H.265), 0052
(brand presets), 0053 (pinned certificates).

## Context

Some cameras serve RTSP only, or by default, over TLS: Wyze Cam v3 and
Pan v3 (RTSPS on 322 is the default), Bosch INTEOX from firmware 8.90
(554 off, RTSPS on 9554), Bosch Smart Home Gen 2 (RTSPS only), and
UniFi Protect hands out `rtsps://…:7441` links. The hub's RTSP client,
retina 0.4.21 (the latest; its master too), refuses any scheme but
`rtsp` and dials its own TCP socket: there's no way to give it a
connection. The RTSPS pull request (scottlamb/retina#78) is open since
2023. The presets hid these lines, or told owners to turn TLS off.

## Decision

1. **A loopback bridge, in our own crate** (`camstead-rtsps`), not a
   retina fork. For an `rtsps://` stream the hub connects to the camera
   (port 322 unless named) and does the TLS handshake itself (rustls on
   aws-lc-rs, as the rest of the hub; Apache-2.0/MIT/ISC), then gives
   retina `rtsp://127.0.0.1:<port>/<token>/<path>`: a listener that takes
   one connection from loopback and carries it over the TLS one. retina is
   unchanged and stays a drop-in upgrade.
2. **Each side sees its own URL.** RTSP messages are cut apart from
   interleaved data and renamed: requests get the camera's URI (request
   line and headers), answers retina's (`Content-Base`,
   `Content-Location`, `RTP-Info`, the SDP's `a=control`; `Content-Length`
   follows). Digest answers are signed again for the camera's URI (the
   `uri` is checked by servers such as mediamtx), but only an answer that
   checks out with the camera's login: the bridge is no signing oracle.
   The token (128 random bits) must start the first request, else the
   connection closes, so nothing else on the machine (another app on a
   phone) can use it. RTP and RTCP pass as they came.
3. **Interleaved TCP only.** RTSPS over UDP would be SRTP; the hub sets
   up TCP anyway. UniFi's `?enableSrtp` is dropped from pasted links.
   retina's keepalives and its `TEARDOWN` after a session pass through;
   the bridge ends when either side closes, not with the session (the
   teardown runs after it).
4. **Trust on first use, then the pin.** Cameras' certificates are
   self-signed (Bosch Smart Home's chain to Bosch's own root), so the
   platform verifier is off. The certificate's SHA-256 seen when the
   camera is added is kept with it (`info_json.tlsPin`, the hub's, not the
   driver's), shared by its streams, and every later handshake must show
   it (its signature still checked). Another one is refused before any
   login goes out; the camera says `certificateChanged {pinned, offered}`,
   live view answers `409 certificate_changed`, and the owner accepts the
   offered one with `POST /v1/cameras/{id}/certificate` (sending back the
   fingerprint they were shown). Cameras behind the same TLS server (one
   UniFi console) are accepted together.
5. **Logins as before.** A 401 inside TLS is retina's 401: the source's
   30-minute hold after a refused login applies (Hikvision and Dahua lock
   out; Bosch has a strict lockout too).
6. **Presets.** A line's RTSPS addresses go in `rtsp.tls`, tried first
   where their port answers (or on a port given with the address that
   isn't a plain one), then plain RTSP when TLS finds nothing to play (a
   refused login stops): Wyze (322, then 554), Bosch INTEOX (9554
   `rtsp_tunnel`, then 554). UniFi links stay on 7441 and fall back to
   7447 only where the console's TLS doesn't answer. Bosch Smart Home
   plays but stays unlisted until Bosch's API terms are cleared.

## Consequences

- RTSPS cameras play live (H.264 and H.265), record (clips, manual,
  24/7, time lapse) and keep their sound like plain RTSP ones; the
  hub's ONVIF and brand drivers can hand over `rtsps://` links too.
- TLS costs the hub one decryption per stream, and a camera one
  handshake per connection (seconds on small CPUs: 12 s limit).
- rustls speaks TLS 1.2 and 1.3 with ECDHE suites only: a camera with
  only TLS 1.0/1.1 or RSA key exchange fails with a clear TLS error.
- Talk: the generic RTSP driver's ONVIF back-channel (ADR 0050) opens
  its own RTSP connection; for an `rtsps://` camera it goes over TLS
  (`camstead_rtsps::connect`) to the pinned certificate only, which
  drivers hear through `CameraDriver::tls_pinned`. UniFi's talk-back is
  its own API, not RTSP.
- None of this has met a real Wyze, UniFi console or Bosch camera yet;
  the tests and QA use a fake camera and mediamtx over TLS.

# Vivint: logins from Vivint's cloud, video on the home network

Date: 2026-10-23. Status: accepted, under the decision on maker clouds
(2026-10-22: support as many brands as can be reached, each maker cloud an
opt-in exception; ADR 0060 for keys with video on the LAN). ADR 0060's
exception to rules 1 and 2, as Xiaomi's and eufy's.

## Context

Vivint is a monitored alarm system with cameras and doorbells. Its cameras
stream RTSP on the home network: from the camera itself
(`rtsp://<camera>:554/stream1`, a login of its own) and through the
panel's proxy (`rtsp://<panel>:8554/Video-<id>`, the panel's login). But
nobody outside Vivint knows those logins: Vivint's cloud hands them out to
a signed-in account, as vivintpy (MIT, behind Home Assistant's Vivint
integration) reads them. That is ADR 0060's case: keys from the maker's
cloud, video on the LAN. Vivint also offers its relay
(`livevid.vivint.com`), which this doesn't use.

## Decision

1. **ADR 0060's opt-in**, in Vivint's name: the add asks for the account's
   email and password with the switch "Uses Vivint's servers to connect",
   off; off, the hub answers `maker_cloud_off` before anything is sent,
   and a stored camera without it never connects. The `vivint` preset is a
   sign-in (`signIn`, no address: the account's cameras are its channels)
   that carries the opt-in (`makerCloud`), the only such preset.
2. **The sign-in, as Vivint's iPhone app** (vivintpy): OAuth 2.0 with PKCE
   at id.vivint.com, the password, then the code Vivint texts or emails
   (`validate`) or an authenticator's (`mfa`), through ADR 0060's
   `makerCode`. A refused password is sent once, then held 30 minutes.
   The signed-in account is kept 15 minutes for the other cameras; a code
   waits 10. Vivint's other hosts never get the password; the account's
   token goes only to Vivint's API.
3. **Kept: only Vivint's refresh token** (`vivint1.` + base64url JSON), as
   each camera's password, sealed with the phone's key in Phone only
   (ADR 0044), never logged; the newest when Vivint turns it over; and the
   opt-in in the camera's details. **Not kept**: the password, the access
   token, the cameras' and the panel's RTSP logins, their addresses, the
   account's PubNub channel. Those live in memory, read from Vivint at
   start and again when a login is refused or Vivint says one changed.
4. **Video and sound only on the LAN**: the camera's own stream first,
   then the panel's proxy; **only private, link-local or loopback
   addresses are opened**, so Vivint's relay is never reached. The camera's
   frame source opens RTSP itself (retina, the media engine's
   depacketizers) with the login of the moment, because the engine's RTSP
   ingest drops Opus and holds a refused login 30 minutes while Vivint
   turns logins over; Opus sound becomes G.711 (`camstead_cloudkeys::sound`).
   Once read, the links serve while the hub runs: live video goes on with
   Vivint's cloud down. Main is HD, sub SD; sub is kept warm as any LAN
   camera's.
5. **Events from Vivint's PubNub channel** (PubNub's public REST
   protocol; its SDK's licence isn't open): motion, a person in view
   (`piv`), a doorbell's press (a 5 s `visitor`), the privacy switch in
   Vivint's app (`status` `privacy`), a camera offline. The system is read
   again every 5 minutes (Vivint's events stop without API calls); that is
   also when a revoked sign-in shows, as "Sign in to Vivint again".
6. **The picture is Vivint's newest thumbnail**; the camera is never asked
   for a new one.
7. **Never the alarm.** No call arms, disarms or sounds it, or touches the
   locks, the panel or Vivint's gRPC; the driver's `siren` refuses. The
   fake has no alarm and counts any such request (always 0 in the QA).
8. **Rate**: Vivint's 403, 429 and 503 hold every call for 60 s (its
   Cloudflare blocks a client that keeps going); the camera list is shared
   by an account's cameras for 20 s.
9. **Not built:** talk, PTZ, deter mode, the chime extender, Vivint's
   recordings, standalone cameras without a panel (`smarthomesystem`
   accounts: no panel login is known).

## Consequences

- **Vivint's terms** (Terms of Use, 2025-01-29: §1.7 forbids applications
  or integrations Vivint doesn't support, §3.3 reverse engineering) don't
  sanction this, as with vivintpy and Homebridge, which do the same.
  Vivint may change or block it, and may suspend an account for a breach
  (§1.4).
- The hub needs Vivint's cloud to start a camera (the logins), not to keep
  it playing; a restart while Vivint is down leaves its video waiting.
- A camera on the panel's own Wi-Fi may not be reachable from the LAN;
  then the panel's proxy serves it (if the panel is on the LAN).
- Verified only against a fake Vivint cloud and its RTSP servers
  (`docs/qa/2026-10-23-vivint-verkada`), shaped from vivintpy; never a
  real account, panel or camera. Unverified: the sign-in's content type
  and its answer without a code, the access token's lifetime and whether
  Vivint turns refresh tokens over, whether its panel and cameras ask
  Digest or Basic, the real audio codecs, and that `piv` means a person.

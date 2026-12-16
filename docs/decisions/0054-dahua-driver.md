# A native Dahua driver over Dahua's HTTP API

Date: 2026-10-18. Status: built.
Builds on ADR 0017 (camera code in the hub), 0024 (recorder channels),
0049 (H.265) and 0051 (the shared codec switch).

## Context

Dahua's firmware runs Dahua, Amcrest, the Dahua-made Lorex lines
(2018–2025), EmpireTech / Loryta, IC Realtime's Dahua-made models and the
Imou models that kept their CGI. ONVIF reaches them (ADR 0051) but needs a
separate ONVIF user, misses the object in most events, and has no light,
siren, lens mask or doorbell press. Their HTTP API (CGI under `/cgi-bin/`,
"API of HTTP Protocol Specification" V3.26) is public through Amcrest. It
locks the hub's address out for about 30 minutes after a few failed logins
(`General.LockLoginTimes` 3, `LoginFailLockTime` 1800 in the spec's
example), and every camera on that device goes dark with it.

## Decision

1. **A crate of its own, `camstead-dahua`, brand `dahua`,** registered
   after Reolink and before ONVIF in the hub and the hub inside the app.
   `probe`: an unauthenticated `magicBox.cgi` answered with Dahua's realm
   (`Login to …`, `Device_…`). Discovery scans TCP 37777 (DVRIP).
2. **One try per login.** HTTP Digest (MD5, SHA-256, `-sess`; Basic only
   when asked). A `401` to a nonce this request just got, or to a kept
   nonce the camera says is still good, is the password; a `403` to a
   login's first call is too. A refusal is held 30 minutes for that host,
   user and password (a new password is tried); an answer that says
   "locked" holds every login to the address. One short request at a
   time per device keeps nonce counts in order.
3. **A recorder is one device:** `ChannelTitle` lists its channels
   (`choose_channel`, online from `getCameraState`), and its channels share
   one login and one `eventManager` attach, each keeping its `index`.
4. **Streams** are `/cam/realmonitor?channel=N&subtype=0` and the first
   switched-on extra stream that's H.264, else H.265 (never MJPEG, never
   `mjpg/video.cgi`). Codecs come from `Encode`, read again on every
   reconnect. The switch is ADR 0051's: every H.265 encoder that takes
   H.264 (`getConfigCaps`) gets H.264 Main in one `setConfig`, read back.
5. **Events:** `eventManager.cgi?action=attach&codes=[All]&heartbeat=5`,
   multipart framed as rroller/dahua measured (MIT, ported with
   attribution), closed after 20 s of silence so the hub attaches again.
   `VideoMotion` → motion; `SmartMotionHuman`, `FaceDetection` → person;
   `SmartMotionVehicle` → vehicle; `CrossLineDetection` and
   `CrossRegionDetection` → their `Object(s).ObjectType` (Human, Vehicle,
   Animal; else motion); `_DoTalkAction_` Invite, `CallNoAnswered` and a
   VTO's `BackKeyLight` 1/2 → visitor. A `Pulse` counts for 5 s; one Stop
   ends its code. `VideoBlind` (tampering) is logged: the hub has no kind.
6. **The rest behind the existing capabilities:** PTZ moves and stops
   (`ptz.cgi`, speed 1–8), presets listed, saved in the first free slot,
   renamed, gone to and deleted, read back; snapshots with the VTO trailer
   and a lying comment segment repaired; white light and siren over
   `coaxialControlIO` (never sounded in tests); privacy as `LeLensMask`;
   talk as G.711 A-law over `audio.cgi` (one `Content-Length: 9999999`
   upload, open only while someone talks).

## Consequences

- Dahua-family cameras get events with the object, presets, light, siren
  and talk without an ONVIF user; Imou without CGI and Lorex Connect stay
  ONVIF or RTSP.
- A wrong password costs one failed login, two only when a camera that
  reissues nonces changed its password behind the hub. The hub's RTSP
  source waits 30 minutes after a refused login since 2026-10-19
  (`camstead-media`), so it never keeps a Dahua's lock going.
- Verified against a fake device and a test pattern only. Not against any
  real Dahua, Amcrest or Lorex, so these are unverified: lock wording, the
  preset rename keeping its position, talk on a doorbell, `getCameraState`
  on a recorder, events through a recorder.
- Not done: PTZ home or guard (`PtzAutoMovement`), privacy masks
  (`PrivacyMasking.cgi`), Dahua's cloud off (`VSP_PaaS`), talk through a
  recorder, VTO events over DHIP (TCP 5000), RPC2-only devices.

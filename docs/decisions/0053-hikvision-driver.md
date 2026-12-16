# A native Hikvision driver over ISAPI

Date: 2026-10-18. Status: built against a fake device; no real Hikvision tried
yet.

## Context

Hikvision is the largest camera maker, and HiWatch, HiLook, Annke's
Hikvision-made models and LTS Platinum run its firmware. Their RTSP works
through the generic drivers, but ONVIF is off by default since V5.5 and
needs a separate user, and it carries no people or vehicles. ISAPI, the
HTTP + XML API the web page uses, has all of it: AcuSense targets, PTZ
presets, the supplement light, privacy masks, two-way audio, NVR channels.
Its guides are partner-only, so the driver is built from open-source code
(pyHik and go2rtc, MIT, ported with attribution; Scrypted, hikvision_next
and Home Assistant's docs for facts only) and the brand research
(`docs/research`, 2026-10-18). Five wrong passwords lock the client's
address out of ISAPI, RTSP and ONVIF for 30 minutes.

## Decision

1. **A crate, `camstead-hikvision`**, brand `hikvision`, registered after
   Reolink and before external drivers and ONVIF (the hub and the hub
   inside the app). Its probe asks `/ISAPI/System/deviceInfo` without a
   login and looks for Hikvision's server names, realm or XML. SADP stays
   the preset catalog's.
2. **Logins**: anonymous first, then the answer to the device's own
   challenge (Digest MD5 or SHA-256, Basic only where it's all there is,
   with a warning over plain HTTP). HTTPS is preferred; the device's
   certificate is pinned when the camera is added (`extra.pin`) and a
   changed one is refused. **A refused login is tried once and held for
   30 minutes** by the factory's `Guard`, by host, user and password (the
   Dahua driver's approach, ADR 0054): nothing is sent with it, from any
   channel or restore, until then; a new password is tried at once. The
   device's `userCheck` reply says when it locked the address: every login
   there is held that long, and the new core
   `DriverError::LockedOut(seconds)` answers `429 rate_limited` (the app's
   "Too many tries"). An empty password is refused without a request (no
   factory login since activation). Old firmware with known-exploited
   flaws (CVE-2021-36260, CVE-2017-7921) is named in the log.
3. **Streams** `/Streaming/Channels/{ch}01` and `{ch}02` on the RTSP port
   `adminAccesses` gives; each one's codec, size and rates from its
   `StreamingChannel`. The codec switch is ADR 0051's (`codecSwitch`,
   `PUT …/codec`): `videoCodecType` H.264 with Smart Codec and SVC off,
   the rest of the document as it came (XML is edited by splicing, never
   rebuilt), read back until the camera shows it.
4. **Events** from one alert stream per device, shared by an NVR's
   channels (each filters by `channelID`; legacy alerts number IP cameras
   from 33). Motion, line crossing, intrusion, region entrance and exit are
   motion, or person, vehicle or pet from AcuSense's target; tampering is
   left out, as ONVIF (ADR 0051) and Dahua do (Camstead has no kind for it,
   and "motion" would mislead); faces are people; doorbells are visitors. An event that isn't
   renewed for 5 s ends. The stream reconnects by itself (1 s, 3 s; a
   minute of silence counts as a drop) before its cameras' events end.
   Adding a camera adds "Notify Surveillance Center" to those events'
   linkages, without which nothing reaches the stream.
5. **The rest behind existing capabilities**: PTZ moves, the motor
   position and presets (a rename goes to the preset first, since saving
   stores the position; a dome's function presets 33-46 and 92-105, 94 is
   a reboot, are never listed or gone to); talk (`TwoWayAudio`: close,
   open, `audioData` with `Content-Length: 0` and raw G.711 after it);
   the white supplement light as `light`; privacy mode as a mask over the
   whole picture in a free slot, the owner's own masks kept. No siren:
   Active Deterrence models sound it as an event linkage, and the hub
   never would without the owner. No guard: the park action is left.

## Consequences

- Hikvision cameras and NVRs use the existing screens; no new API.
- Unverified on hardware: the fake device (`tests/fake`) is built from the
  documentation's shapes, so field names a real firmware spells otherwise,
  the light's modes, the privacy mask's coordinates, NVR PTZ and
  per-channel capabilities need a real G2 AcuSense camera and a small NVR.
- One wrong try every 30 minutes, from ISAPI and from RTSP (the media
  engine waits as long after a refused RTSP login, 751f12c), stays under
  the device's five. Camera sound: G.711 plays since ADR 0050
  (`capabilities.audio` with it).
- Ezviz answers ISAPI on few models; the others stay an RTSP preset.

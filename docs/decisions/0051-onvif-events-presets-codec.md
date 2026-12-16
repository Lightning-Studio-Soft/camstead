# ONVIF v2: events from items, presets, the codec switch

Date: 2026-10-18. Status: built.

## Context

The ONVIF driver (ADR 0020) is how most cameras that aren't Reolinks reach
Camstead: Tapo, Hikvision, Dahua, Uniview, Axis and the white labels. The
brand research (2026-10-18) found where it falls short. Tapo, Axis, Hanwha
and i-PRO put the kind of object in the message's items, not its topic.
Hikvision's zones and lines (`FieldDetector`, `LineDetector`) were missed.
Presets were only reachable by number. Many cameras ship with H.265, which
the driver refused. Most list H.265 only on Media 2. And Hikvision and Dahua
lock the hub's address out after a few failed logins.

## Decision

1. **Events are read three ways, first match wins:** item names that name a
   kind (`IsPeople`, `IsVehicle`, `IsPet`, `IsMotion`; never `IsNot…`),
   class items (`ClassTypes`, `ObjectType`: `Human` → person, `Vehicle`
   and `Bicycle` → vehicle, `Animal` → pet), then topic words with the
   message's own state. Zones, lines, intrusion, loitering, VMD and PIR
   are motion; tampering, parcels and the picture's health are none of
   the hub's kinds. A message with no state (a line crossed) is a moment:
   on for 5 s. The topic names and items come from onvif-parsers and Home
   Assistant's ONVIF integration (Apache-2.0, in `NOTICE`), not their code.
   `GetEventProperties` adds the kinds a camera can report, and a pull
   point is tried even when the camera says it has none (Axis, Bosch).
2. **Presets over ONVIF** behind the API the Reolink driver serves. A token
   that is a plain number is that number; another gets a stable number
   from its hash, 2³¹ or more. A rename turns to the preset first
   (`SetPreset` saves where the camera points). The home position is the
   guard where `HomeSupported`, with no return by itself (`returnAfter` 0
   to 0; the app hides that switch).
3. **Media 2 first, H.264 first.** The driver streams from Media 2 when the
   camera has it, else Media 1, and from H.264 profiles when there are any.
   A camera with only H.265 streams it, and `capabilities.codecSwitch` offers
   H.264: `GetVideoEncoderConfigurationOptions`, then
   `SetVideoEncoderConfiguration` with the same configuration in H.264 at
   the nearest size, rate and keyframe interval it takes, read back. Owner
   only (`PUT /v1/cameras/{id}/codec`); the hub reads the camera again 5 s
   later, as its streams can come from other profiles.
4. **Logins**: WS-Security signed on the camera's clock (read first, also
   by a restored driver before its first call), and HTTP Digest (MD5 or
   SHA-256) as well once a camera challenges. A refused login is final for
   10 minutes: no call goes out, so no lockout. A refused write is the
   login's rights, not its password, and holds nothing back.
5. **Discovery** names the maker from the scopes (`mfr`, or a maker at the
   start of the name or model). It sends cameras nothing more: on some, an
   unanswered login counts as a failure. Port 888 (Foscam) joins the ones
   tried.
6. **Talk** uses the ONVIF back-channel the Reolink driver already has
   (`camstead-rtsp/src/talk.rs`, G.711), checked with one `DESCRIBE`.

## Consequences

- Tapo's people, vehicles and pets, Hikvision's zones and lines, and
  i-PRO's and Ajax's classes reach the hub. Package detection does not:
  the hub has no such kind.
- Checked against recorded and hand-written replies in the specs' shapes,
  a fake SOAP camera (tests, and a hub QA run) and the virtual ONVIF
  device. Not on a real camera of any of these brands.
- Until the switch, an H.265 camera plays at its H.264 profile's size, or
  streams H.265 where it has none, which plays where the media engine
  does H.265 (separate work).
- The codec's stream may still be H.265 after a switch on a camera whose
  Media 1 says H.264 for an H.265 stream; nothing here checks the RTSP SDP.

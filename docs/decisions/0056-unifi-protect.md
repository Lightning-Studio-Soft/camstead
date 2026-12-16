# UniFi Protect through the console's Integration API

Date: 2026-10-19. Status: built.
Builds on ADR 0017 (camera code in the hub), 0024 (recorder channels),
0049 (H.265) and 0052 (brand presets).

## Context

UniFi cameras have no ONVIF, and current models no standalone mode: the
only local way in is the console that adopted them (UDM, UCG, UNVR, Cloud
Key). Ubiquiti documents its **Protect Integration API** on the console
(`/proxy/protect/integration/v1`, OpenAPI 7.3.70) with a local API key in
`X-API-KEY`. The private API (a UniFi OS user, cookies) has more but
changes between releases. Until now Camstead took one camera's RTSP link,
pasted from Protect (ADR 0052): live view only.

## Decision

1. **A crate of its own, `camstead-unifi`, brand `unifi`,** registered
   after Dahua in the hub and the hub inside the app. It never probes an
   address: it's added through the catalog's `unifi-protect` preset
   (`driver: unifi`, `apiKey: true` on the wire). The pasted link stays
   as `unifi-protect-link`.
2. **The official API only.** The key goes as the camera's password (the
   user name isn't read). Nothing uses the private API; what only it has
   (preset names, moves, codec settings, privacy mode, siren and
   floodlight on cameras) is left out.
3. **TLS pinned** when a camera is added (the console's self-signed
   certificate's SHA-256, kept in `extra`), for REST and WebSockets alike.
4. **A refused key** (`401`/`403`) is sent once, then held 30 minutes for
   that console and key: `auth_failed`, no retry loop. Requests are
   spaced 125 ms apart (the API answers about 10 a second per key).
5. **The console's cameras are its channels** (`choose_channel`, by
   Protect id so later adoptions come last). A camera's `high` and
   `medium` RTSP links are turned on through `POST …/rtsps-stream` if they
   weren't, and played as **plain RTSP on 7447** at the console's address
   (the links may name another of its networks). Each is DESCRIBEd once
   for its codec and size (H.264, or H.265 with "Enhanced" encoding). The
   alias is a credential: it's kept in memory only, read again on every
   subscription and every 10 minutes, never logged.
6. **One events and one devices WebSocket per console,** shared by its
   cameras: pings every 30 s, closed after 75 s of silence, so the hub
   subscribes again. Events are kept by id and merged (updates carry only
   `end` or more types). `motion` → motion; `smartDetectZone`, `…Line`,
   `…LoiterZone`: person and face → person, vehicle and plate → vehicle,
   animal → pet, package → motion; `smartAudioDetect`: baby cry → cry,
   bark → pet; `ring` → visitor for 5 s. An event whose end never comes
   ends after 5 minutes. A camera Protect says isn't `CONNECTED` ends its
   stream.
7. **Snapshots** from `…/snapshot` (`highQuality` for main). **PTZ** on
   models named PTZ: the home position and slots 1–8 by number
   (`ptz/goto`); no moves, no names. **Talk-back** from
   `…/talkback-session`: Opus over RTP (payload 97, 48 kHz clock) to the
   address it names; another codec answers `unsupported`.

## Consequences

- UniFi cameras get events, rings, snapshots and talk-back with one key
  for the whole console; recording modes stay the console's.
- The key is a console-wide admin key (Protect has no read-only keys),
  stored like a camera password.
- A console whose certificate changes (an owner-installed one renewed)
  is refused until its cameras are added again.
- Verified against a fake console and a test pattern only, not a real
  console. Unverified: Protect's RTSP answering an alias on 7447 as
  mediamtx does, the event frames' exact shapes, PTZ slot numbering, and
  the talk-back packets reaching a camera's speaker.
- Not done: RTSPS (7441, when the hub plays it), the package camera's
  stream, patrols, AAC or Vorbis talk-back, lights and sirens as devices
  of their own, UDP 10001 discovery.

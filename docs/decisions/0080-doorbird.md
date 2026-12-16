# DoorBird door stations, through their LAN API

Date: 2026-10-23. Status: built.

## Context

DoorBird (Bird Home Automation) makes IP video door stations with a
documented LAN API: `info.cgi`, `image.cgi`, `monitor.cgi` (a multipart
stream of doorbell presses and motion), the microphone and speaker
(`audio-receive.cgi`, `audio-transmit.cgi`, µ-law at 8 kHz), and RTSP
(H.264, no sound) on 554. It answers a DoorBird user made in its app,
locks the API for a minute after wrong logins (`423`), says `204` for a
right the user lacks, and takes about one connection a second. It also
opens the door (`open-door.cgi`), restarts, and runs SIP. The catalog had
no DoorBird entry; it has no ONVIF.

## Decision

1. **`camstead-doorbird`, brand `doorbird`**, after Kasa in the hub and
   the hub inside the app, through the catalog's `doorbird` preset (a
   doorbell; one setup line: a user with the API-Operator right). Never
   probed. The DoorBird user and password are the camera's.
2. **The API**: HTTPS first, plain HTTP on the home network (port 80),
   found without a login; `info.cgi` is the login's one try (`401` held
   30 minutes for that door station and login; `423` said apart as a
   lock). Connections to one door station are a second apart.
3. **Video**: the best RTSP path that answers (1080p, 720p, then
   `/mpeg/media.amp`, which is also the sub stream), with the same user.
   **Sound**: `audio-receive.cgi`'s µ-law merged with RTSP's video into
   one feed for the hub's frame source (ADR 0059), timed from the video.
4. **Events**: `monitor.cgi` while the hub watches: a press is a visitor
   (a ring, ADR 0023), the motion sensor is motion. **Pictures**:
   `image.cgi`. **Talk**: `audio-transmit.cgi`, one long upload.
5. **Never**: `open-door.cgi`, the relays' schedules, `restart.cgi`,
   `sip.cgi`, or any call outside the five above (the crate lists them;
   its fake records anything else, and the tests and QA require none).
   `history.cgi` needs DoorBird's cloud and isn't used.

## Consequences

- A DoorBird works with no cloud: live video and sound, presses that
  ring, motion, pictures and talk. Opening the door stays in DoorBird's
  app.
- The DoorBird user needs the rights to watch and, for presses and
  motion, the API-Operator right; without them the add or events say so.
- The API's sound arrives without timestamps: it follows the video's
  clock, restarted when it drifts over two seconds.
- doorbirdpy (MIT) and go2rtc's DoorBird back-channel (MIT) were read for
  how the calls are made; DoorBird's API document for facts. Checked
  against a fake and mediamtx only (`docs/qa/2026-10-23-bridges`).
  Unverified on a real DoorBird: Basic login on every firmware, whether
  the main and sub streams can each take `audio-receive.cgi`, the
  monitor's initial states, HTTPS on the API.

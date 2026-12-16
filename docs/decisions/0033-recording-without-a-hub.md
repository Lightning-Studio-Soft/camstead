# Recording without a hub

## Context

Decided (2026-10-14): Phone only should record too, without a hub. Reolink's own answer to 24/7 recording without a hub is the camera's
microSD card, the Reolink Client on a computer, FTP to a server, or other
software that records the stream. Build 8 marked cloud recording and clip
storage "Needs a hub at home" and didn't offer the card.

The test E1 Pro (fw 3.1.0.4417), read 2026-10-14: `GetRecV20` has a
week of hours per trigger (`MD`, `AI_PEOPLE`, `AI_DOG_CAT` and `TIMING`,
the continuous one), with motion and AI on and continuous off. `GetFtpV20`
offers FTP with TLS only (`onlyFtps`) on the same kind of week, continuous
included.

## Decision

1. **The camera's card records around the clock with no hub.** The driver
   exposes `TIMING` as one switch, "Record around the clock", in the
   camera's Camera recording settings. On sets all 168 hours and off
   clears them, and event recording is left as it is. A week set hour by
   hour in Reolink's app shows as "Custom schedule" and isn't changed from
   here. Playback is the existing SD card recordings (ADR 0011). This works
   in Phone only and with a hub alike.
2. **Phone only says so where recording needs a hub.** The needs-a-hub
   sheet for cloud recording and clip storage first offers "The camera's
   own card", then the hub options. From a camera's settings it opens that
   camera's recording settings; elsewhere it opens the cameras list.
3. **Cloud recording without a hub** is the camera uploading over FTPS to
   our ingest (`camstead-ftps`, ADR 0029 §7). It is built but not
   deployed: it needs an always-on host (about $5–8 a month). Then the app can set the camera's FTPS upload and its week.
   Those clips are plain, not sealed, since there's no hub to hold the key.
4. **What still needs something always on at home:**
   - Live view and control away from home. Reolink's terms forbid our
     client on their P2P servers (STATUS, 2026-10-11), so nothing can
     reach a camera at home without a device there.
   - Recording a camera that has no card.
   - Sealed cloud clips, automatic Home & Away, the activity log, MQTT.
   Alerts away from home don't need one: the camera's webhook or email go
   to our cloud (ADR 0012).

## Consequences

Recording without a hub works: 24/7 on the card today, cloud 24/7 once the
FTPS ingest runs. The switch is checked on the test E1 Pro (`controls_probe
--record-always`: off, on, back to off, with event recording untouched). The
card has to be in the camera. Reolink's "Smart recording" and per-hour weeks
stay in Reolink's app for now.
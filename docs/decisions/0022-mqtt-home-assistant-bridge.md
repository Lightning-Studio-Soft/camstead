# MQTT and Home Assistant

Date: 2026-10-12. Status: built.

## Context

Many owners run Home Assistant. They want the cameras' detections in their
automations, a picture of the last event, and Home/Away that follows their
alarm or their phones. Home Assistant finds devices on an MQTT broker by
itself (MQTT discovery), and most installs already run Mosquitto. A Home
Assistant integration of our own would mean Python code in another project's
release cycle; MQTT is a plain protocol the hub can speak today.

## Decision

1. **The hub speaks MQTT, off by default.** `--mqtt-url`
   (`mqtt://[user:pass@]host[:port]`, `mqtts://` for TLS), `--mqtt-prefix`
   (`camstead`), `--mqtt-discovery-prefix` (`homeassistant`), the same as
   add-on options. The password may come on its own (`--mqtt-password`, the
   add-on's masked field). It is never logged, and errors never repeat the URL.
2. **A crate of its own, `camstead-mqtt`**, that sees the hub only through a
   small trait and a stream of updates. rumqttc is the client (MQTT 3.1.1, QoS
   1). It reconnects by itself, 1 s doubling to 60 s, and never waits on the
   broker, so a broker that's down never holds the hub up.
3. **What it publishes** (`contracts/mqtt.md`): the hub's availability (its
   last will says `offline`) and mode, and per camera its availability, one
   binary sensor per detection kind, the last event's picture, and privacy,
   floodlight and siren where the camera has them. Everything is retained,
   so Home Assistant has it after a restart. Each camera is a Home Assistant
   device under the hub. Its address and serial number are never published.
4. **The broker is kept in step by comparison.** From what it knows, the
   bridge builds every message that should be on the broker. It publishes
   what differs from what it sent on this connection and clears what's gone
   (a removed camera, a lost capability). After a reconnect or Home
   Assistant's birth message it sends everything again. On each connection
   it reads back this hub's configs and clears the ones the hub no longer
   has.
5. **Commands go through the API's own calls** (`set_mode`, `set_privacy`,
   `set_light`, `siren`) with the same camera checks. The activity log shows
   them as "Home Assistant (MQTT)". A retained command is ignored: it would
   run again on every reconnect.

## Consequences

- **Anyone who can publish on the broker controls the hub**: Away off,
  privacy off, floodlights, sirens. The broker has no Camstead roles. The
  contract, the add-on docs and the hub's log say so; owners must keep the
  broker behind passwords.
- Event pictures and detections leave the hub for the owner's broker. That
  broker is the owner's choice, but it may not be on the home network.
- Floodlight changes made in the app reach Home Assistant within 2 minutes
  (a read-back), and a siren sounded from the app doesn't show: the hub has
  no event for either.
- rumqttc's TLS feature brings `rustls-pemfile`, archived since 2025
  (RUSTSEC-2025-0134, unmaintained, no flaw known). The bridge never calls
  it: it hands rumqttc its own rustls config. Revisit when rumqttc drops it.
- Verified with mosquitto 2.1 and Home Assistant 2026.9
  (`docs/qa/2026-10-12-mqtt`). Supervisor's MQTT service discovery (no URL
  to type in the add-on) is left for later.

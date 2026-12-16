# Home Assistant's cameras, through its own API

Date: 2026-10-23. Status: built.
Builds on ADR 0074 (bridges), 0059 (frame sources), 0060 (feeds) and
0050 (G.711).

## Context

Home Assistant reaches cameras of almost every brand, some through their
maker's cloud, and many homes run one. Its official APIs give everything
a camera source needs: a long-lived access token, the WebSocket API for
states, registries and subscriptions, WebRTC for live video since 2024.11
(`camera/webrtc/offer`, through its own go2rtc for any camera with a
stream), and `camera_proxy` for pictures. go2rtc's `hass` source (MIT)
used the older `camera/web_rtc_offer`, gone since 2024.11.

## Decision

1. **`camstead-homeassistant`, brand `homeassistant`**, after UniFi in the
   hub and the hub inside the app, added by brand through the catalog's
   `home-assistant` preset (`apiKey` with the new `token` flag: the form
   asks for the server's address and an access token). Never probed.
2. **The address**: what the owner typed, `host[:port]`, local or the
   owner's remote address (Nabu Casa). HTTPS is tried first on 8123, then
   plain HTTP on the home network only, then HTTPS on 443; each checked
   without the token (the WebSocket's `auth_required`, which is no failed
   login). The token goes as the camera's password, sealed in Phone only.
3. **One try**: the token is sent once, as the WebSocket's login;
   `auth_invalid` (or REST `401`) holds it 30 minutes for that server and
   token. A banned address (`403`) is `locked_out`.
4. **Its cameras are channels** (`DeviceKind::Hub`, sorted by entity id).
   One without `STREAM`, or without `web_rtc` in `camera/capabilities`,
   is listed offline and refused when added.
5. **Live video over Home Assistant's WebRTC**: str0m offers H.264 and
   H.265 (passed through by go2rtc), G.711 and Opus, receive only, with an
   `app` data channel and every candidate (no trickle from the hub); Home
   Assistant's candidates come as events after its answer. The session
   lives with the subscription; one per camera, shared by main and sub
   (the same stream), kept while the hub keeps the camera's stream (as an
   RTSP camera's), and closed 10 s after its last user goes. Opus becomes
   G.711 A-law; G.711 passes through. The camera's frame source (ADR
   0059) is `homeassistant://host:port/<stream>`.
6. **Detections from the camera's sensors**: the binary sensors and event
   entities on the camera's device (entity and device registries), else
   those named `binary_sensor.<camera>_…`; the kind from the translation
   key and name (person, vehicle, pet, visitor, cry), else the device
   class (motion, occupancy, presence, moving). `subscribe_entities` (no
   admin needed) watches them; an event entity's new state is one press.
   The camera going unavailable ends the stream (the hub marks it
   offline).
7. **Snapshots** from `/api/camera_proxy/<entity>`. No PTZ, siren, light,
   talk or privacy: Home Assistant has no standard camera service for
   them.

## Consequences

- Every camera Home Assistant can stream reaches Camstead, with its sensors as
  events; a camera Home Assistant reaches through a maker's cloud comes
  through that cloud as before (Home Assistant's choice, not Camstead's).
- Needs Home Assistant's go2rtc (HA OS and the container ship it; a core
  install sets `go2rtc: url:`). HLS (`camera/stream`) isn't built: a camera
  without WebRTC isn't played.
- The token is an admin's or a user's: the hub reads every entity's state. A
  dedicated Home Assistant user for Camstead is advised.
- Home Assistant logs a failed WebSocket login only when the client waits for
  its address lookup; the hub closes at once, so a refused token may leave no
  "Login attempt failed" notice.
- Checked against a fake and against Home Assistant 2026.9.4 (nixpkgs) with
  go2rtc 1.9.14 and a `generic` camera, in a private network namespace
  (`docs/qa/2026-10-23-bridges`); not against a Home Assistant in use in a
  home, or a remote (Nabu Casa) address.
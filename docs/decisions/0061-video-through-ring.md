# Ring: video through the maker's cloud, only when the owner says

Date: 2026-10-21. Status: accepted. An exception to rules 1 and 2, stronger than ADR 0060's.

## Context

Ring is the US market leader, and its cameras and doorbells have no local
video at all: no RTSP, ONVIF, local API, HomeKit or Matter
(`docs/research/2026-10-18-camera-brands.md`, Ring). Every client
(Ring's app, ring-client-api behind Homebridge and Scrypted, go2rtc) gets
live video from Ring's cloud over WebRTC. ADR 0060 lets a maker's cloud
hand out keys while video stays on the LAN; with Ring **the video itself
travels through Ring's servers**.

## Decision

1. **Per camera, off by default, asked once.** A Ring camera's
   `cloudVideo` starts `ask`. The first time an owner or admin opens its
   live view, before any video is fetched, the app asks: "Video through
   Ring", one line "Live video goes through Ring's servers", Turn on / Not
   now. "Not now" keeps it `off`, shows a calm state pointing at the
   camera's settings, and isn't asked again; the settings have the switch
   with the same line. Stored on the hub per camera
   (`PUT /v1/cameras/{id}/cloud-video`).
2. **Nothing reaches Ring's video servers while it isn't on**: the hub
   registers no stream for the camera, live view and manual recording
   answer `409 cloud_video_off`, and the driver refuses to start a
   session whoever asks. Off again closes its viewers at once.
3. **Recording to the hub, 24/7, event clips and time lapses** take Ring
   video only while it's on. What stays local: Camstead's own restream
   (one Ring session per camera for every viewer and recording, ended
   ~15 s after the last leaves), the recordings, the events.
4. **The Ring account.** Signed in from the add flow (email, password,
   Ring's two-step code, through ADR 0060's `makerCode` and
   `maker_code_needed`); its cameras are channels. Kept: only Ring's
   refresh token and the hub's random hardware id, as each camera's
   password (sealed in Phone only, ADR 0044), never logged, never the
   password. Ring turns the token over on refresh; the hub stores the
   newest. A revoked token shows "Sign in to Ring again"
   (`PUT /v1/cameras/{id}/password` with the code). Snapshots, dings and
   motion come from Ring's cloud from the start (they're what a Ring
   camera is); siren and floodlight where the device has them.
5. **With a hub and in Phone only, at home and away** (it's cloud video).
   Ring's cloud down: the camera is offline within ~15 s
   (`maker_cloud_down`), never a spinner.
6. **Built:** `camstead-ring`, ported from ring-client-api (MIT) with
   go2rtc's `ring` (MIT) for reference: OAuth, the device list, the event
   history polled per location (not Ring's Firebase pushes), and the hub as
   str0m WebRTC client of Ring's media server, frames given to the media
   engine through ADR 0060's `camstead-cloudkeys` feed as the camera's own
   frame source (ADR 0059). The engine stops a cloud camera's unwatched
   stream after 5 s instead of 60.
7. **Two-way talk** (2026-10-22) through the hub's usual talk path
   (`/v1/live/{id}/talk`) for every Ring-made camera and doorbell
   (`capabilities.talk`; a third-party camera Ring shows, `onvif_camera`,
   has no speaker Ring reaches). Only while video through Ring is on: the
   hub answers `409 cloud_video_off`, and the driver refuses, whoever
   asks; off again cuts talk at the next packet. The phone's voice (8 kHz
   PCM, as the talk path hands it over) goes back on the camera's one Ring
   session, on its audio track: Opus (20 ms, mono, the 48 kHz clock) when
   Ring's answer has Opus, else G.711 µ-law, as ring-client-api decides.
   Ring's speaker is switched on with `camera_options`
   `{stealth_mode: false}` once Ring said `camera_connected`
   (ring-client-api, go2rtc), and off with `stealth_mode: true` when the
   last talker stops (our own: neither reference sends it, their speaker
   stays on until the call ends; it puts the session back as it began). A
   talker holds the session as a viewer does, so its lifetime is
   unchanged.

## Consequences

- **Ring's terms don't sanction third-party clients**, as with Homebridge
  and Scrypted, which do the same. Ring may change or block this at any
  time; E2EE devices can't be reached.
- Ring sees every session, and a battery camera drains while watched.
- Dings come within ~5 s (a poll), later than Ring's own pushes.
- Talk is the phone's voice through Ring's servers too, under the same
  opt-in; its sound is narrowband (the talk path's 8 kHz), as with every
  other camera.
- Verified only against a fake Ring cloud shaped from ring-client-api's
  code; never a real Ring account or device. For talk that leaves open
  which codec Ring's real answer picks (our offer lists G.711 first),
  whether `stealth_mode: true` switches the speaker off as its name says,
  and whether a real device plays mono Opus (ring-client-api sends
  stereo).

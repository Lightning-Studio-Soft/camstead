# go2rtc's sources, and which Camstead reaches

Date: 2026-10-23. Status: built. Updated the same day: Ivideon built (ADR
0101), Yandex built and then removed (ADR 0100, withdrawn),
SwitchBot re-checked (below).

## Context

go2rtc (MIT, `pkg/` and `internal/` at c245815, 2026-07-13) is the widest
open-source list of camera sources. The goal is as many camera brands as can
be reached, with live view. This records where each of its camera sources
stands in Camstead after ADR 0090 to 0096, so the list is read once.

## Decision

| go2rtc source | In Camstead |
|---|---|
| `rtsp`, `onvif` | the RTSP (RTSPS too) and ONVIF drivers |
| `bubble`, `eseecloud` | `camstead-bubble` (ADR 0081, 0090) |
| `dvrip`, `isapi`, `kasa`, `tapo`, `vigi`, `doorbird`, `homekit` | their drivers (ADR 0057, 0053, 0079, 0059, 0080, 0062); VIGI's video through ONVIF, its talk over Tapo's protocol not built |
| `hass` | the Home Assistant bridge (ADR 0075), which plays its cameras rather than reading its config files |
| `ring`, `nest`, `tuya`, `xiaomi` | ADR 0061, 0064, 0067, 0060 |
| `wyze` (TUTK), Xiaomi's TUTK | ADR 0082 |
| `gopro` | `camstead-gopro` (ADR 0091) |
| `flussonic` | `camstead-flussonic` (ADR 0092) |
| `webrtc` `creality` | `camstead-creality` (ADR 0093) |
| `roborock` | `camstead-roborock` (ADR 0094) |
| `ivideon` | `camstead-ivideon` (ADR 0101, superseding ADR 0095): the owner's cameras with Ivideon's web sign-in, live view through its cloud |
| `yandex` | not built (decided 2026-10-23); ADR 0100, which superseded ADR 0096, withdrawn |
| `webrtc` `switchbot` | not built (re-checked 2026-10-23, below): every camera go2rtc plays this way has SwitchBot's documented Camera Account, RTSP and ONVIF on the LAN (the `switchbot` and `switchbot-doorbell` presets); the cloud route rests on values taken from SwitchBot's app |
| `webrtc` `kinesis` | the Kinesis viewer serves makers that sign a channel (SimpliSafe, Wyze); alone it needs an address only a maker's private API gives |
| `webrtc` `milestone` | reachable, not built yet: Milestone XProtect's own WebRTC through its REST API (its IDP token, `/REST/v1/WebRTC/Session`), a bridge for a later ADR |
| `webrtc` `openipc`, `whep`, `go2rtc` | OpenIPC plays over RTSP and ONVIF (the `openipc` preset); WHEP and go2rtc-to-go2rtc aren't cameras' own protocols |
| `multitrans` | not built: talk for TP-Link's Chinese cameras only |
| `mpjpeg`, `mjpeg` | not taken: the hub doesn't transcode, and WebRTC has no MJPEG (ADR 0049) |
| `rtmp`, `flv`, `hls`, `mpegts`, `h264`, `hevc` over HTTP | not built as sources of their own: cameras pushing or serving them are rare; HLS is read where a maker serves it (Verkada) |
| `v4l2`, `alsa` | not built: a USB webcam on the hub's own machine (Linux only), not a camera brand |
| `echo`, `exec`, `expr`, `ffmpeg`, `webtorrent` | not camera sources (scripts and go2rtc's own transports) |

## Consequences

- Five sources added (ESeeCloud's newer stream, GoPro, Flussonic,
  Creality, Roborock), two decided not reachable (Ivideon, Yandex), one
  reachable left for later (Milestone), and the rest covered or out of
  scope, each with its reason here and in `docs/cameras.md`.
- *2026-10-23, later:* Milestone built (ADR 0098); Yandex (ADR 0100) and
  Ivideon (ADR 0101) built after all, superseding ADR 0096 and 0095.
- *2026-10-23, later still:* Yandex removed (ADR 0100 withdrawn): not offered.

## SwitchBot, re-checked (2026-10-23)

From current sources, no SwitchBot account used:

- **On the LAN, documented**: the Pan/Tilt Cam Plus 2K and 3K, the
  Outdoor Pan/Tilt Cam 3K and the Smart Video Doorbell take a Camera
  Account in SwitchBot's app, then RTSP (`/live0`, `/live1`; the
  doorbell's `/{MAC}/live1`, only after an event or a press) and ONVIF on
  2020 (SwitchBot's help articles 31984833990423, 40965007131415): the
  `switchbot` and `switchbot-doorbell` presets. These are the very models
  go2rtc's `switchbot` source plays through Kinesis, so the cloud adds no
  camera.
- **Not reachable**: SwitchBot's OpenAPI v1.1 lists its cameras with no
  stream, picture or live-view call; no SwitchBot camera is a Matter
  camera; the AI Hub takes RTSP in, gives none out. The Kinesis route's
  only open client (ha-switchbot-kvs-camera, MIT) signs in with a client
  id pySwitchbot says came from SwitchBot's Android app's assets, a
  certificate password and identifiers built as the app's obfuscated code
  builds them: decompiled material, not used. The older Indoor Cam,
  Pan/Tilt Cam, Pan/Tilt Cam 2K and Outdoor Spotlight Cam run Tuya's SDK
  inside SwitchBot's app, have no RTSP (article 13677807305879), and no
  documented way out; moved into Tuya's own apps (undocumented by
  SwitchBot) they would be Tuya's (ADR 0067).

# Yandex's camera: not built, its sign-in rests on Yandex's app keys

Date: 2026-10-23. Status: **superseded by ADR 0100** (the same day:
YandexStation's QR sign-in and its client, MIT, could be ported, and Yandex
was built). Kept for its findings. ADR 0100 was then withdrawn (2026-10-23):
Yandex was removed from Camstead and is not built.

## Context

Yandex sells an IP camera (YNDX-00582, 2025) for its "Дом с Алисой"
smart home. It has no RTSP, ONVIF or other local access that anyone
reports; video is through Yandex's cloud only. Findings, from public pages
and open-source code (no Yandex account, call or app was used):

- **go2rtc's `yandex` source (MIT)** takes an `x_token` the owner brings,
  turns it into Yandex web session cookies
  (`mobileproxy.passport.yandex.net/1/bundle/auth/x_token/`), reads the
  devices from `iot.quasar.yandex.ru` (Yandex's private web API), creates
  a room (`…/webrtc/create-room`, a CSRF token scraped from a page) and
  joins Yandex's video-call server ("goloom") over a WebSocket, which
  offers WebRTC. Every one of these is an undocumented private endpoint.
- **An `x_token` is minted only by a sign-in with Yandex's own apps'
  OAuth client id and secret.** go2rtc's README says to copy one out of
  the YandexStation integration's storage; YandexStation (MIT) mints it
  with a client id and secret written in its code that weren't issued to
  it and are said to come from Yandex's apps. Camstead would need those
  keys, or ask owners to run a tool that uses them.
- **Yandex's official smart home API** (`api.iot.yandex.net`, with an
  OAuth app the owner registers) lists devices and capabilities but no
  camera stream or picture for Yandex's own camera; its `video_stream`
  capability is for other makers' cameras that Yandex shows.
- A QR sign-in on Yandex's web passport (YandexStation's flow, without
  its last step) gives web cookies without app keys, but it scrapes
  Yandex's sign-in pages, its cookies can't be renewed without an
  `x_token`, and nothing documents it.

## Decision

1. **No Yandex driver, preset or app flow.** The only working route
   rests on Yandex's own apps' private keys (directly, or through a tool
   the owner would run), then on private web and video-call endpoints.
2. **Yandex stays in "Not reachable"** in `docs/cameras.md`, with this
   ADR's reason.
3. **What would change it:** Yandex exposing its camera's stream or
   picture in its official smart home API (an OAuth app the owner makes,
   as Google Nest's, ADR 0064), or a decision that a pasted
   `x_token` (go2rtc's way) or the web QR sign-in is acceptable. Then a
   new ADR with Ring's opt-in; the WebRTC side would be
   `camstead_cloudkeys::webrtc`'s answerer.

## Consequences

- Yandex camera owners can't add it; nothing about Yandex was sent
  anywhere or kept.
- An `x_token` gives its holder the whole Yandex account (mail, disk,
  payments): asking owners to paste one would put far more than a camera
  in the hub's keeping.

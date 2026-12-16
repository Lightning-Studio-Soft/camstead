# Flussonic Media Server's streams, a bridge

Date: 2026-10-23. Status: built.

## Context

Flussonic Media Server is a media server owners run for their cameras (a
bridge, ADR 0074). go2rtc's `flussonic` source (MIT) plays a stream over
MSE-LD: a WebSocket to `/<stream>/mse_ld`, a first JSON message naming
the tracks with their init segments in base64, `resume`, then one fMP4
fragment per binary message (flussonic-mse-player, MIT, reads the same).
Flussonic's API reference (read for facts) lists the streams at
`/streamer/api/v3/streams` behind Basic auth with the login its config
names (`view_auth` reads), episodes (motion, faces, vehicles) at
`/streamer/api/v3/episodes` with a long poll, and previews at
`/<stream>/preview.jpg`. Playback takes no Basic login; a stream behind
an authorization backend (`on_play`) wants that backend's token.

## Decision

1. **`camstead-flussonic`, brand `flussonic`, the `flussonic` preset**
   (the server's address and login): HTTPS on 443 first, plain HTTP on 80
   or 8080 at home only (`camstead_bridge::endpoint`); the stream list
   without the login is the probe (`401`), then the login's one try (a
   refusal held 30 minutes).
2. **Its streams are channels** (kind `nvr`, by name, a page of 100 at a
   time); a disabled one is refused. A camera keeps its stream's name.
3. **Live video and sound over MSE-LD** as a frame source: the tracks'
   init segments merged under the message's ids, fragments through
   `camstead_cloudkeys::fmp4`; H.264 or H.265 with AAC. A stream that
   starts again (a new init) or goes unavailable ends the feed, and the
   hub connects again. One stream: main and sub are the same.
4. **Pictures** from `preview.jpg`; **events** from the stream's episodes,
   long-polled (motion; a face as a person; a vehicle).
5. **Not built**: Flussonic Watcher's client API, playback tokens.

## Consequences

- Every stream a Flussonic serves (cameras of any brand it pulls) plays
  in Camstead with one login.
- A stream behind an `on_play` backend isn't played: the hub has no
  token for it (it says so).
- Checked against the fake only (`docs/qa/2026-10-23-more-sources`).
  Unverified: a real server's answer without a login on every version,
  whether MSE-LD carries H.265 or other sound, the episodes' long poll's
  real shape, servers whose API is on another port.

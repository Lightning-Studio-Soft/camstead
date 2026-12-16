# Live grid: several cameras live at once

Date: 2026-10-18. Status: accepted for the app (Reolink parity); no hub or
contract change.

## Context

Reolink's app shows four cameras live in a 2 × 2 grid, more on a tablet.
Camstead's cameras tab shows pictures refreshed every 10 s, and live view
is one camera. The hub already serves many viewers per camera: one RTSP
ingest per stream, a GOP cache, one WebRTC session per viewer. On Android,
flutter_webrtc disposes a connection's transceivers each time it lists
them; `PeerCalls` (2026-10-18) runs a connection's plugin calls one at a
time, and `setRemoteDescription` and getUserMedia through `PeerCalls.app`.

## Decision

- **App only.** Each tile is its own `LiveConnection` on the sub stream,
  with a video-only offer: no audio transceiver, so no sound and no talk
  (hub-api.md already asks for "recvonly video, and optionally audio").
- **Size:** 2 × 2 on a phone (shortest side under 600 dp), 3 × 3 on a
  tablet; tiles 16:9, as large as fit. The pick and its order are kept per
  hub on the phone (`liveGrid.<hubId>`); until then, the hub's first
  cameras.
- **Sessions start two at a time at home, one away.** A tile fails on its
  own: "No video", two more tries 10 s apart, then it stays calm (the full
  view has Retry). Each try ends at the 12 s first-frame timeout, so no
  spinner is endless. A frozen tile (no new frame for 6 s) connects again.
  Offline, privacy on, live view off or not shared, the relay limit: each
  says so in one or two words, and no session is opened. A failed tile
  reads its camera again: a removed one leaves the grid.
- **Off screen, nothing runs.** In the background or under another page
  (a tile's live view, an answered ring) every session ends and the tiles
  keep their pictures; back in front they start again. A sheet over the
  grid (Pick cameras) leaves it playing.
- **Relay allowance (ADR 0015):** away over Camstead's metered relay, the
  first tile plays; if it goes through TURN, the others wait for "Play
  all", asked once per hub while the app runs. After `relay_limit` the
  tiles not playing stop trying, and one card says when it resets. P2P,
  home and the owner's own TURN ask nothing.
- **WebRTC:** an answer without msid gets a stream of our own; adding the
  track to it looks the track up in every connection (`getTrackForId(id,
  null)` in the plugin), so it goes through `PeerCalls.app` too.
- **Demo mode** uses the demo engine's pictures; **Phone only** serves the
  four sessions from the hub inside the app, on loopback.

## Consequences

- Four sub streams cost about four times a single view's data and
  decoding; that is why the relay asks first.
- A camera nobody watched starts its stream when its tile asks: its first
  frame takes a second or two longer than a warm one.
- Not done: HD tiles, other layouts (1 + 5), paging through more cameras
  than tiles, sound from a tile, an iOS or real-phone run.

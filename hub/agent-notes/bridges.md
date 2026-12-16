# Bridges: servers that hold cameras
Read before working on the bridges (ADR 0074): Home Assistant, Synology Surveillance Station, Frigate, Blue Iris, Flussonic, Milestone XProtect, and `camstead-bridge`, what they share. Each crate's files: `hub/agent-notes/crates.md`; brand rules and QA commands: the root's `agent-notes/brands.md` "Bridges: Home Assistant, Synology, Frigate, Blue Iris, Flussonic and XProtect".

## What bridges share

- **`camstead-bridge`** (ADR 0074): `endpoint.rs` (what the owner typed,
  `Typed`; `candidates` with a brand's `Ports`: HTTPS first, plain HTTP
  only for an address `at_home`; `pick` checks each without a login),
  `tls.rs` (`Trust`: a certificate the web's roots vouch for is checked
  and never pinned, `Pin::Web`; a self-signed one is pinned on first use,
  `Pin::Cert`; kept as `extra.pin`, `"web"` or the SHA-256), `guard.rs`
  (a refused login held 30 minutes by server and a hash of the login),
  `shared.rs` (one server per address and login, held weakly by its
  cameras), `tracker.rs` (events by id, on/off states and pulses as the
  detections active now; 5 s at least, a TTL for ends that never come),
  `redact.rs`; feature `testing`: a DESCRIBE-only RTSP server, a
  self-signed HTTPS listener for axum (`serve`).
- A bridge's camera **host is `host:port`** (`Endpoint::keep`): the hub
  refuses a `/` in a host, so the scheme rides in `extra` (`tls`), and
  two servers on one machine stay apart for "already added".
- The login is the camera's password; `extra` never holds a token, a
  password or a server's stream key (tests assert it).

## Home Assistant

Files: `hub/agent-notes/crates.md` "camstead-homeassistant".

- **Home Assistant** (ADR 0075, `camstead-homeassistant`, brand
  `homeassistant`): after UniFi in the hub and `camstead-embed`, added by
  the `home-assistant` preset (`apiKey` + `token`), never probed.
  `connect`: `pick` over 8123 (HTTPS, then HTTP at home) and 443 with
  `ws::hello` (reads `auth_required`, closes: no failed login), then the
  token's one try as the WebSocket's login (`Server::conn`), `get_config`,
  `entities::read` (`get_states`, both registries, `camera/capabilities`
  per streaming camera); no channel answers `ChooseChannel` (kind `hub`).
  A camera without `STREAM` or `web_rtc` is listed offline and refused.
- **Live**: `webrtc::start` per session (str0m: H.264, H.265, PCMA, PCMU,
  Opus; audio and video receive only, an `app` data channel, the hub's
  host candidate toward Home Assistant's address in the offer);
  `camera/webrtc/offer` is a subscription: `session`, `answer` (no
  candidates from go2rtc), `candidate`s, `error`; dropping the
  `ws::Subscription` unsubscribes, which ends Home Assistant's session.
  `live::LiveVideo` shares one session per camera (main and sub);
  `HaFeeds` is the `FeedOpener` behind `FeedFrames` (`homeassistant://`
  links). Not `on_demand`: the hub keeps the sub stream, so the session
  runs while the camera does.
- **Events**: each `events()` reads the listing again and subscribes
  (`subscribe_entities`) to the camera and its sensors; `events::Reader`
  turns the snapshot and diffs into `Change`s (an event entity's state at
  the snapshot isn't an event); the camera unavailable or removed, or the
  WebSocket closing, ends the stream.

QA, from `hub/`:

| Goal | Command |
|---|---|
| The fake Home Assistant by itself / a long-lived token from a QA Home Assistant (never anyone's real one) | `cargo run -p camstead-homeassistant --features fake --example fake_ha -- --port 19700 [--token …] [--tls] [--pcma]` (controls: `POST /_fake/state/{entity}/{state}`, `/_fake/ring/{entity}`, `/_fake/drop`, `GET /_fake/state`) / `HA_TOKEN=<short-lived> cargo run -p camstead-homeassistant --example ha_token -- ws://10.79.0.1:19720` |

## Traps: Home Assistant

- **Home Assistant logs a failed WebSocket login only if the client
  waits**: `process_wrong_login` looks the address up after sending
  `auth_invalid`, and a client that closes at once (the hub does) cancels
  it, so no "Login attempt failed" notice or ban count follows. Count the
  hub's own "refused the access token" lines in QA, not Home Assistant's.
- **Home Assistant starts its own go2rtc only in a container**
  (`is_docker_env`): on NixOS or a core install it needs `go2rtc: url:`
  and a go2rtc of its own. go2rtc's `ffmpeg:` sources (every `generic`
  camera's) come back through its own RTSP server on `127.0.0.1`: listen
  on all addresses (`rtsp: listen: ":port"`), or every WebRTC offer fails
  with `go2rtc_webrtc_offer_failed … exec/rtsp … Connection refused`.
- **In `unshare -rn`, give no default route** unless something needs one:
  with a route into a dummy link, Home Assistant's reverse lookups wait
  for a DNS server they can't reach.

## Synology Surveillance Station

Files: `hub/agent-notes/crates.md` "camstead-synology".

- **Synology** (ADR 0076, `camstead-synology`, brand `synology`): after
  Home Assistant in the hub and `camstead-embed`, added by the
  `synology-surveillance` preset (user and password; a camera line,
  since a recorder line needs a channel range and its channels come from
  `choose_channel`), never
  probed. `connect`: `pick` over 5001 (HTTPS) and 5000 (HTTP at home)
  with `api::info` (`SYNO.API.Info`, no login), `Nas::login` (the
  password's one try), `Nas::cameras`, `choose_channel` (kind `nvr`), one
  `camstead_rtsp::describe` of a fresh live path for codec and size.
- **Live**: `KeyedFeeds` (the `FeedOpener` behind `FeedFrames`,
  `synology://` links) asks `GetLiveViewPath` at each open, `LivePath`
  takes the account and stream key out and puts the typed host in, and
  `camstead_bridge::rtsp::RtspStream` reads it. A refused key is
  `FeedError::Camera` (retried), never held. `single_stream`: main and
  sub are one stream.
- **Events**: `events()` reads `Recording` `List` every `Timing::poll`;
  `Watch` turns open event recordings into begins, ended ones into ends,
  and skips what had ended before the first read.

QA, from `hub/`:

| Goal | Command |
|---|---|
| The fake Surveillance Station by itself | `cargo run -p camstead-synology --features fake --example fake_synology -- --port 19740 --rtsp-port 19741 [--password …] [--tls] [--key-ttl 60] [--path-form 'Sms_{id}.unicast']` (controls: `POST /_fake/motion/{camera}/{on\|off}`, `/_fake/expire`, `/_fake/rtsp-auth` for mediamtx, `GET /_fake/state`) |

## Traps: Synology

- **mediamtx takes no `=` in a path**: a publisher to `Sms=1.unicast` gets
  `400 Bad Request`. The QA's fake hands out `Sms_<id>.unicast`
  (`--path-form`); the crate's tests play Surveillance Station's own form
  from `camstead_rtsps`' fake camera.
- **Headless Chrome on Linux may have no H.265 over WebRTC**: a soak of
  an H.265 camera ends `closed` with no frames. Check H.265 with the hub's
  `live_probe` offering `h265` (`probe_check` in the QA's `lib.sh`).
- **mediamtx's HTTP auth asks first without a login** (`user` empty) and
  only then with the client's: count only the refusals that carried one.

## Frigate

Files: `hub/agent-notes/crates.md` "camstead-frigate".

- **Frigate** (ADR 0077, `camstead-frigate`, brand `frigate`): after
  Synology in the hub and `camstead-embed`, added by the `frigate` preset
  (user and password; none for port 5000), never probed. `connect`:
  `pick` over 8971 (HTTPS) and 5000 (HTTP at home) with `api::version`,
  `Server::check_login` (the one try; skipped while a token is held, so a
  second camera's add sends nothing), `Server::config`, `choose_channel`
  (kind `nvr`), one DESCRIBE of each restream.
- **Live**: `FrigateFeeds` reads `/api/config` (cached a minute) at each
  open for the camera's restream name and go2rtc's login, then
  `camstead_bridge::rtsp::RtspStream` at go2rtc's port; `frigate://`
  links carry nothing.
- **Events**: `Feed` (one `/ws` per server) broadcasts `Said`; a camera's
  `events()` filters its own. A WebSocket refused for its token forgets
  it and logs in again once.

QA, from `hub/`:

| Goal | Command |
|---|---|
| The fake Frigate by itself | `cargo run -p camstead-frigate --features fake --example fake_frigate -- --port 19750 --rtsp-port 19751 [--password …] [--rtsp-password …] [--tls] [--open]` (controls: `POST /_fake/event` with `{"camera","label","type"}`, `/_fake/motion/{camera}/{ON\|OFF}`, `/_fake/drop`, `/_fake/rtsp-auth`, `GET /_fake/state`) |

## Traps: Frigate

- **A bridge preset is a camera line, not a recorder**: a `recorder`
  preset must have a channel range (`catalog.rs`), and the app then asks
  for a channel; a bridge's channels come from `choose_channel`.
- **mediamtx's HTTP auth can't trust a fake's own certificate**: the QA
  relays it over plain HTTP with socat (`frigate_qa.sh`).
- **Frigate's `audio.enabled` is its sound detection**, not whether the
  restream has sound: the driver says every camera may have sound.

## Blue Iris

Files: `hub/agent-notes/crates.md` "camstead-blueiris".

- **Blue Iris** (ADR 0078, `camstead-blueiris`, brand `blueiris`): after
  Frigate in the hub and `camstead-embed`, added by the `blue-iris`
  preset (user and password), never probed. `connect`: `pick` over 81
  (HTTPS, then HTTP at home) and 443 with `api::hello` (the login's first
  step), `Server::login` (the MD5 answer, the one try), `cameras`,
  `choose_channel` (kind `nvr`), one DESCRIBE at the RTSP port (the web
  server's, or `CAMSTEAD_BLUEIRIS_RTSP_PORT`).
- **Live**: the plain stream source, `rtsp://<server>:<port>/<camera>`
  with the Blue Iris user; the hub's own RTSP ingest (Digest), main and
  sub one stream.
- **Events**: `events()` polls `cameras()` (motion or triggered) and
  `alerts()` since the newest it saw; alerts listed when it began aren't
  news.

QA, from `hub/`:

| Goal | Command |
|---|---|
| The fake Blue Iris by itself | `cargo run -p camstead-blueiris --features fake --example fake_blueiris -- --port 19770 [--password …] [--tls]` (controls: `POST /_fake/motion/{camera}/{on\|off}`, `/_fake/alert/{camera}` with a memo as the body, `/_fake/expire`, `GET /_fake/state`) |

## Traps: Blue Iris

- **Blue Iris serves RTSP on its web server's port**; a fake can't, so QA
  hubs run with `CAMSTEAD_BLUEIRIS_RTSP_PORT` (mediamtx's port).
- **mediamtx's RTP-Info over TCP sometimes leaves a track's `rtptime`
  out** (just after a packet), and retina refuses such a PLAY when sound
  is set up: the hub's RTSP ingest now turns sound off only at the third
  in a row (`source.rs::note_unaligned`), so a QA stream keeps its sound.

## Flussonic Media Server

Files: `hub/agent-notes/crates.md` "camstead-flussonic".

- **Flussonic** (ADR 0092, `camstead-flussonic`, brand `flussonic`):
  after Blue Iris in the hub and `camstead-embed`, added by the
  `flussonic` preset (the login its config names), never probed.
  `connect`: `pick` over 443, 80 and 8080 with `api::hello`, the login
  as the one try (`Guard`), `streams` page by page, `choose_channel`
  (kind `nvr`; a disabled stream is listed offline and refused).
  `extra`: `stream`, `tls`, `port`, `pin`.
- **Live**: a frame source, not RTSP: MSE-LD on a WebSocket
  (`/{stream}/mse_ld?tracks=v1a1`, Basic auth), the first message's
  tracks into `fmp4::parse_init`, then `resume`, then fragments through
  `Fmp4Units`. H.264 or H.265 with AAC.
- **Events**: the server's episodes long-polled (25 s) through the
  bridge's `Tracker`: motion, faces as people, vehicles. Snapshots are
  the stream's preview (its thumbnails on).

QA, from `hub/`:

| Goal | Command |
|---|---|
| The fake Flussonic by itself | `cargo run -p camstead-flussonic --features fake --example fake_flussonic -- --bind 127.0.0.1 --port 20020 [--password …] [--tls]` (controls: `POST /_fake/motion/{stream}/{on\|off}?type=`, `/_fake/drop`, `GET /_fake/state`) / through a fresh hub: `cd .. && nix develop .#rust -c docs/qa/2026-10-23-more-sources/flussonic_qa.sh <out>` (README there) |

## Traps: Flussonic

- **MSE-LD sends one init segment per track**, and the fragments' `tfhd`
  carry the first message's track ids, not the init segments' own:
  `live::tracks` merges the inits into one and gives each track the
  message's id before `Fmp4Units` reads a fragment.
- **The episodes' cursor is `updated_at_gt`, in milliseconds**: a change
  stamped in the millisecond the driver last read is never returned. The
  fake stamps each change at least 1 ms after the last (a test that closed
  an episode right after its open event failed about 1 run in 6). The
  driver's test shortens `pulse` too: an ended episode shows for `pulse`
  from its start, and the default 5 s left its 10 s wait little room under
  load.

## Milestone XProtect

Files: `hub/agent-notes/crates.md` "camstead-xprotect".

- **XProtect** (ADR 0098, `camstead-xprotect`, brand `xprotect`): after
  Flussonic in the hub and `camstead-embed`, added by the `xprotect`
  preset under Milestone (an XProtect user and its password), never
  probed. `connect`: `pick` over 443 (HTTPS) and 80 (HTTP at home) with
  `api::hello` (the identity provider's OpenID configuration, no login),
  `Server::cameras` (the token's one try), `choose_channel` (kind `nvr`;
  a disabled camera listed off and refused), `streams` (main the default
  live stream, sub another), a look at each stream over WebRTC (codec,
  size, whether sound came), the hardware's model.
- **Logins**: a user with a backslash is a Windows user (`User::of`):
  NTLMv2 at `/IDP/connect/token`, the identity provider itself, since the
  gateway doesn't pass NTLM through; any other a basic user through
  `/API/IDP/connect/token`. `Server::token` keeps the token in memory and
  logs in again `renew_before` ahead of its end; a REST `401` drops it and
  asks once more.
- **Live**: `live::start` per session: `POST /webRTC/session` (`deviceId`,
  else `cameraId` on a server that refuses it, remembered in
  `extra.form`), the gateway's offer into `rtc::start(Role::Answer)`, the
  answer `PATCH`ed as `RTCSessionDescription` JSON, the hub's candidates
  posted, the server's polled every `candidates_every` for
  `candidates_for`, the token `PATCH`ed before it runs out. A
  `SharedSession` per stream (one for a camera with one stream), lingering
  10 s; not `on_demand` (the sub stays warm), not `single_stream`.
- **Events**: one WebSocket per camera (`/api/ws/events/v1`, the token in
  the upgrade), `startSession` resumed with the last session and event id
  (`Resume`), a subscription for the camera alone; event types named by
  `GET /eventTypes` (`events::kind_of`) through the bridge's `Tracker`.

QA, from `hub/`:

| Goal | Command |
|---|---|
| The fake XProtect by itself | `cargo run -p camstead-xprotect --features fake --example fake_xprotect -- --bind 127.0.0.1 --port 20200 [--password …] [--tls] [--old] [--token-secs 3600]` (controls: `POST /_fake/event` with `{"camera","type"}`, `/_fake/drop`, `GET /_fake/state`) / through a fresh hub: `cd .. && nix develop .#rust -c docs/qa/2026-10-23-xprotect/xprotect_qa.sh <out>` (README there) |

## Traps: Milestone XProtect

- **`rtc::start` drops its signalling sender once it has answered**: a
  signalling task that ends on that `None` stops polling candidates and
  renewing the token (the fake's offer carried its candidates, so the
  video still played). `live.rs` turns that branch off and lasts until
  the stream's goodbye or drop. The fake leaves candidates out of its
  offer, so only the poll can connect.
- **NTLM authenticates a connection**: both legs must go on the same one.
  `Server` uses HTTP/1.1 with one idle connection and reads each 401's
  body before the next request; unverified against IIS.
- **HD's session ends only after the engine's minute, the session's
  linger and the gateway's own timeout**: a QA check that HD stopped
  waits 150 s.
- **`capabilities.audio: false` is left out of the camera's JSON**: QA
  checks read it as `.capabilities.audio // false`.

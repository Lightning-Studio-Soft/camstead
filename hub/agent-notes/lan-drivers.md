# Drivers for cameras on the LAN
Read before working on brand presets and discovery, the ONVIF, Hikvision, Dahua, Xiongmai, UniFi Protect, Tapo, HomeKit, Matter, Kasa, DoorBird, ESeeCloud, GoPro or Creality drivers, or talk. Each driver's files: `hub/agent-notes/crates.md`; brand rules and which brands work: the root's `agent-notes/brands.md`, `docs/cameras.md`.

## Brand presets and discovery

- **Brand presets** (2026-10-18, ADR 0052; `src/presets.rs`,
  `camstead-presets`). `GET /v1/catalog` is `catalog().wire(all)`.
  `POST /v1/cameras` with `preset`: `add_with` splits pasted links' logins
  (`split_links`), then `presets::resolve` answers `Request` (a `driver`
  preset as that brand, a link preset as `rtsp` with the link) or
  `Connected`: the `native` driver if registered and its `probe` answers
  (channel from 1 → 0), else ONVIF for `onvif_first` presets whose
  service answers without a login (links with a login inside aren't
  kept), else one `camstead_rtsp::describe` per address. Any refused login
  returns `camera_auth_failed` at once. "Already added": a non-RTSP camera
  on its own at the host (`driver_camera_at`), else the filled main link
  (`has_stream_url`). `GET /v1/discovery` is `presets::discover`: the
  drivers' search and `camstead_presets::scan` side by side, merged with a
  `suggest` per device; the scan looks only on `reach.interfaces().lan`
  (loopback-only hubs skip it; `CAMSTEAD_BRAND_SCAN=off`).

QA, from `hub/`:

| Goal | Command |
|---|---|
| Brand presets against test patterns at brands' paths (mediamtx behind a digest login, a fresh hub, a headless viewer) / the catalog's wire form | `cd .. && nix develop .#rust -c docs/qa/2026-10-18-brand-presets/presets_qa.sh camera start`, then `… hub <out>` (README there) / `cargo run -q -p camstead-presets --example catalog_wire` |

## Traps: brand presets and discovery

- **`net::lan_ips()` is the machine's own network, even in tests** (2026-10-18):
  the first brand scan took it from the discovery route, so `make check`'s
  API tests swept the real network they ran on (TCP connects, no
  login). Anything that sends probes takes the hub's own
  interfaces (`s.reach.interfaces().lan`: loopback in tests), and QA hubs
  next to real cameras run with `CAMSTEAD_BRAND_SCAN=off`.
- **Tell retina's failures apart by `Error::status_code()`**, not its
  message: 401 is the login, 404/400/454 no stream at that path, none with
  "Unable to connect" an unreachable port (`camstead_rtsp::describe`).
  retina answers one digest challenge per DESCRIBE, so one call is one
  login try.
- **A stream of futures over a borrowed iterator isn't Send enough for an
  axum handler** ("implementation of `FnOnce` is not general enough" at
  the route): `scan::sweep` collects its (address, port) pairs into a
  `Vec` before `stream::iter`.
- **An address added without a brand: probes at once, guesses after**
  (`cameras.rs::detect_brand`, 2026-12-04). Every factory's `probe` runs
  together and the first in `main.rs`'s order that says yes wins (Reolink
  9000, Hikvision ISAPI 2.5 s, Dahua 5 s, DVRIP its own port 34567 only,
  ONVIF 8 s, Tapo 8800, RTSP an `OPTIONS` answer on a typed port, 2 s): the
  wait is ONVIF's 8 s, not the sum. Only if none says yes is `guess` asked:
  DVRIP's typed port merely opening (1.5 s), since DVRIP sends nothing
  before its login (a stray request can count as a failed one). Before,
  DVRIP's probe was "the port opens" in the list ahead of ONVIF, so any
  `host:port` (an ONVIF web port, an RTSP server, a Tapo) became DVRIP and
  failed its login: the v1 QA's "Camera is offline" on Linux and macOS.
  Nothing recognised and a typed port: `camera_offline`; no port: Reolink
  (its own error). The RTSP driver given no link takes the server's root.
  `tests/brand_detection.rs` adds each fake by `127.0.0.1:<port>` alone.
- **A Tapo with no TP-Link password goes through its Camera Account**
  (`cameras.rs::add_with`, 2026-12-05). An address alone made Tapo's probe
  (port 8800) win, and discovery hands the app `brand: "tapo"`; both reached
  Tapo's own driver, which needs the TP-Link password, so a C100
  (Camera Account only) couldn't be added. Now, with no `cloudPassword`, the
  brand is told apart first and a brand whose factory has a
  `camera_account_onvif` (Tapo) is added through its own preset (`tapo`):
  ONVIF at the factory's ONVIF port (2020, or `CAMSTEAD_TAPO_PORTS`'s), then
  RTSP, stored as `onvif` or `rtsp`. `tests/brand_detection.rs`
  `a_tapo_with_only_a_camera_account_*`.
- **A driver's catalog preset takes one setup line at most** (`catalog.rs`:
  `0..=1` with a `driver`, `1..=2` without): the second line of the
  `tuya-cloud` preset failed `tests/catalog.rs` and went to the app's own
  form instead.

mediamtx serving brands' paths: `hub/agent-notes/qa-tools.md` "Traps: mediamtx".

## ONVIF

Files: `hub/agent-notes/crates.md` "camstead-onvif". When `GetSnapshotUri`
gives nothing, `camstead-onvif` tries the brand preset's HTTP snapshot URL
once (`options["snapshotUrl"]` from `presets::try_onvif`, or matched from
ONVIF `Manufacturer`/`Model` in `camstead_presets::catalog()`), keeping
`{user}`/`{pass}` as placeholders in `extra.snapshotUrl` and filling them
only per request.

QA, from `hub/`:

| Goal | Command |
|---|---|
| An ONVIF camera through the driver alone / WS-Discovery | `CAM_USER=… CAM_PASS=… cargo run -p camstead-onvif --example onvif_probe -- <camera> [--pan] [--events 25]` / `… -- --discover [<host>]` (never a siren) |
| ONVIF through a fresh hub (real camera) | `CAM_USER=… CAM_PASS=… ../docs/qa/2026-10-12-onvif/onvif_qa.sh <camera> <out>` (README there) |
| A fake ONVIF camera (H.265 on Media 2, Digest, a clock an hour ahead, presets, a vehicle every 30 s) / through a fresh hub: the codec switch, presets, the home position, events, a restart (ADR 0051) | `cargo run -p camstead-onvif --example fake_onvif_camera -- 127.0.0.1:18095 --h265 --digest --rtsp rtsp://127.0.0.1:8574 --events 30` (login `camstead` / `fake-camera-pw`) / `cd .. && nix develop .#rust -c docs/qa/2026-10-18-onvif-v2/fake_camera_qa.sh <out>` (README there) |

## Traps: ONVIF

- **ONVIF puts the kind in the item's name, not always the topic**: Tapo's
  `TPSmartEvent` says only `IsVehicle` or `IsPet`, and Ajax, i-PRO and
  Axis put `ClassTypes` (`Human Vehicle`) in the data. `events.rs` reads
  item names first, then classes, then topic words. `IsNot…` is never a
  kind, and `IsTamper` or `IsPackageDeliver` isn't movement even on a
  `CellMotionDetector` topic.
- **A line crossed never turns off**: `LineDetector/Crossed` carries an
  `ObjectId`, no state. It's a moment the driver ends after 5 s
  (`Activity::expire`; the next pull waits no longer than that).
- **A refused ONVIF login must not be tried again**: Hikvision and Dahua
  lock the hub's address out after a few (30 minutes on Hikvision). A
  `Session` answers `AuthFailed` without calling for 10 minutes after a
  refusal, and a restored driver reads the camera's clock before its first
  signed call: signed with ours on a camera an hour off, that call was a
  failed login. A refused write is the login's rights (an Operator), not
  its password, and holds nothing back. Discovery sends cameras nothing
  but the probe.
- **ONVIF `SetPreset` with a token saves where the camera points**: a
  rename turns to the preset first and waits for `GetStatus` to say
  `IDLE` twice. Some cameras make no token themselves: the driver then
  sends the lowest free number.
- **Most cameras list H.265 only on Media 2**: Media 1's `GetProfiles`
  shows H.264 (often only the small profile). Codec reads and switches go
  to Media 2 whenever the camera has it (`Saved::codec_media`).
- **A codec switch can change which streams a camera has** (one H.264
  profile becomes main and sub): `apply_info` doesn't add media sources,
  so the hub starts the camera again (`restart_with`) when the stream ids
  change.
- **HTTP Digest on a pull point signs its path and query**
  (`/onvif/pull?Idx=1`); `request_uri` keeps both.
- **The E1 Pro's ONVIF server misreads a second request on a kept
  connection** (2026-10-12). A `GetStreamUri` sent on the connection
  `GetProfiles` used waited ~9 s and answered `ter:NoProfile`. The SOAP
  client opens a connection per call (`pool_max_idle_per_host(0)`); the
  snapshot client keeps its connections (TLS is the slow part there).
- **A busy E1 Pro answers ONVIF in 10 s or more, or with a bogus fault**
  (2026-10-12). While another hub streams from it, calls swing between
  50 ms and 15 s, and `GetStreamUri` / `GetSnapshotUri` sometimes fault
  (`NoProfile`, `InvalidArgVal`) for a token it just listed, then answer
  the next time. Calls wait 15 s and are asked once more after a timeout;
  the two address calls also after a fault. Adding took 3 to 96 s on the
  same day. Don't read a slow add as a driver bug before timing the same
  call with curl (`docs/qa/2026-10-12-onvif/README.md`).
- **The E1 Pro's ONVIF snapshot address is `http://`, and port 80 redirects
  to the bare HTTPS host** (`https://<ip>`, no path). Following it as sent
  gets the web page; reqwest's automatic redirect also drops the login (a
  403). `snapshot::fetch` follows one redirect by hand, keeping the path,
  logging in again, and the driver saves where the picture came from.
- **WS-Discovery answers don't come back through a firewall** (NixOS's, a
  sandbox namespace's pasta): a camera answers a multicast probe by unicast,
  which connection tracking doesn't link to it. The driver also probes each
  address of the hub's /24s directly; those answers get through.
- **ONVIF pull points route by WS-Addressing** (gSOAP, the E1 Pro):
  `PullMessages`, `Renew` and `Unsubscribe` need `Action` and `To` headers
  or they fault.

## Traps: talk

- **The E1 Pro rejects an unadvertised Digest `algorithm=MD5`.** Its ONVIF
  talk backchannel accepts PCMU/8000 over interleaved RTSP, but authentication
  fails if the client adds that optional field. Include it only when present
  in the challenge; never log the Authorization header. `talk_probe` sends
  200 ms of silence and closes the session, so it can check the speaker path
  without playing speech or an alarm.
- **A `TalkSink` must say 8 kHz**: the hub's talk path (`talk.rs`) hands
  every speaker 8 kHz PCM and answers `409 unsupported` for any other
  `sample_rate()`. HomeKit's first talker said its session's 16 kHz, and
  its driver test passed, since it called `send_pcm` itself; the hub's
  test (`talk_not_ready`, after the rate check) and the QA's talking
  viewer go through the hub. The `Talker` encodes Opus from 8 kHz and
  draws G.711 out to the session's rate.

## Hikvision

Files: `hub/agent-notes/crates.md` "camstead-hikvision".

- **Hikvision** (ADR 0053, `camstead-hikvision`): `main.rs` and the hub
  inside the app put it after Reolink, before external drivers and ONVIF.
  Adding: the address asked anonymously over HTTPS and HTTP, the login
  sent once (`deviceInfo`), then everything else; an NVR answers
  `ChooseChannel` (its channel `n` is the device's `n + 1`). `extra` keeps
  the transport, port, pin, RTSP port, channel and what the channel has
  (PTZ caps, talk channel, light modes, privacy), so a restart contacts
  nothing. The factory's `Guard` holds a refused login for 30 minutes (by
  host, user and password, every channel and restore with it; a new
  password is tried) and a reported lock for as long as the device said,
  as the Dahua driver's does. One `Device` per address and login: its
  `Isapi` and one alert reader, started by the first
  `events()` and stopped once nobody listens; it reconnects twice (1 s,
  3 s) while up, then its cameras' streams end (`Feed::Down`) and the hub
  subscribes again. `refresh_info` reads everything again (after each
  subscription and a codec switch). Not yet run on real Hikvision hardware.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake Hikvision device (ISAPI over HTTP and HTTPS, Digest, the lock, PTZ, talk, light, masks, the alert stream; `--nvr` for two channels) / through a fresh hub in front of a test pattern (ADR 0053) | `cargo run -p camstead-hikvision --example fake_isapi -- --http-port 18970 --https-port 18971 --rtsp-port <test pattern> [--nvr]` (login `admin` / `Camstead-QA-2026`; `POST /qa/person?seconds=4`, `POST /qa/drop`, `GET /qa/state` without a login) / `cd .. && nix develop .#rust -c docs/qa/2026-10-18-hikvision/hikvision_qa.sh <out>` (README there) |

## Traps: Hikvision

- **Hikvision locks the client's address after five wrong passwords** (30
  minutes, ISAPI, RTSP and ONVIF alike). The driver sends a refused login
  once, then answers it itself for 30 minutes (`client.rs`'s `Guard`;
  `network_changed` leaves it), and sends an anonymous request first,
  whose `userCheck` already says `lockStatus` `lock`: then no login goes
  out at all. The RTSP source waits 30 minutes after a refused RTSP login
  too (751f12c; it retried every 10 s, which kept a camera whose password
  changed locked). The app's automatic factory login (admin, no password)
  is refused by the driver without a request.
- **Hikvision's two-way audio is raw bytes after a request**:
  `PUT …/audioData` with `Content-Length: 0`, a 200, then G.711 on the same
  connection (go2rtc and Scrypted do the same). reqwest and hyper can't:
  `Isapi::raw_put` writes the request by hand (Digest answered on the same
  connection), and the fake device's hand-rolled HTTP reads the audio after
  its 200.
  `close` before `open`: a device refuses a new session while one is open.
- **Saving a Hikvision preset stores where the camera points**, like
  Reolink's: a rename goes to the preset first, waits for two equal motor
  positions, then saves the name. And speed domes use preset numbers 33-46
  and 92-105 for their own functions (94 reboots): never listed, chosen
  or gone to (`ptz::special`).
- **Splice ISAPI documents, never rebuild them.** A `PUT` takes the whole
  document back; rebuilding it from what the hub understood would drop
  fields it doesn't know. `xml::Edits` changes text in place, so the codec
  switch, the light and privacy write the device's own document with only
  their fields changed (the tests compare byte for byte).

## Dahua

Files: `hub/agent-notes/crates.md` "camstead-dahua".

- **Dahua** (ADR 0054, `camstead-dahua`): after Reolink, before external
  drivers and ONVIF (`main.rs::drivers`, and in `camstead-embed`). Its
  probe is an unauthenticated `magicBox.cgi` answered with Dahua's realm.
  A device's cameras share one `DahuaDevice` (`Devices`, by host, port and
  login): one request at a time, one `eventManager` attach whose events
  each channel filters by `index`. `refresh_info` (after every `events()`)
  reads `Encode` again, so a codec changed elsewhere shows. The `Guard`
  is the factory's, so a refused login stays held across restores.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake Dahua device (Digest, a lock after 3 wrong logins, H.265 main, presets, light, lens mask, talk; `POST /_fake/event` with an event line, `/_fake/drop`, `GET /_fake/state`) / through a fresh hub with a test pattern (ADR 0054) | `cargo run -p camstead-dahua --example fake_dahua -- --port 18680 --rtsp-port 18682 [--password …] [--main-codec H.264] [--channels 4] [--snapshot <jpeg>]` (login `admin` / `fake-dahua-pass`) / `cd .. && nix develop .#rust -c docs/qa/2026-10-18-dahua/dahua_qa.sh <out>` (README there) |

## Traps: Dahua

- **Every loop that retries a camera is a failed login on a Dahua**: the
  event loop asks again every 60 s after `AuthFailed`, the owner retries the
  add, and the address is locked for 30 minutes after 3 (the HTTP API's
  example), every camera of that device with it. `camstead-dahua`'s `Guard`
  answers a refused login itself for 30 minutes (a new password is tried).
  The hub's RTSP source waits 30 minutes after a refused login
  (`AUTH_HOLD` in `camstead-media`, 2026-10-19): a network change can't
  shorten the first minute, a retry after it can, new credentials restart it.
- **A Dahua's `403` means two things**: the HTTP API answers a wrong digest
  with it, and rroller/dahua measured it as "this account may not" on a
  login that works (`Authority:check failure.`). Only a login's first call
  (`Opts::verify`, the identity read) takes a `403` as a refusal.
- **Sign the URI that goes on the wire**: the url crate leaves `[` and `]`
  raw in a query, and Dahua's `Encode[0].MainFormat[0]…` must be signed as
  sent (rroller/dahua found a client that encoded them and signed them
  raw: `403`). `client.rs::wire_uri` signs `path?query` of the parsed URL.
- **An upload with a `Content-Length` it never reaches loses its tail**
  (2026-10-18): hyper honours the header on a streamed body (talk's
  `9999999`, checked against the fake: `length`, not `chunked`), and the
  body ending short closes the connection before the last piece was
  written (8000 bytes sent, 7168 arrived). `DahuaTalk::close` waits for
  its queue to drain, then 100 ms, before it ends the body.

mediamtx serving Dahua's paths: `hub/agent-notes/qa-tools.md` "Traps: mediamtx".

## Xiongmai DVRIP

Files: `hub/agent-notes/crates.md` "camstead-dvrip".

- **Xiongmai DVRIP** (ADR 0057, `camstead-dvrip`): after Dahua, before
  external drivers and ONVIF (`main.rs::drivers`, and in `camstead-embed`);
  the `xiongmai` preset's `native`. Its probe connects to 34567 (another
  typed port only as a `guess`, after every probe: "Traps: brand presets
  and discovery") and sends
  nothing. A device's cameras share one `Device` (`Devices`, by address
  and login) and its one session: requests in turn, keepalives, one
  `AlarmSet` whose `AlarmInfo` each channel filters by `Channel`. A
  session that misses an answer, a keepalive or its connection ends, and
  the next call logs in again (the `Guard` first); a camera's `close`
  logs out once none holds the device. `refresh_info` (after every
  `events()`) reads `Simplify.Encode` again; `OPSNAP` is tried once when
  added (`extra.snapshot`). Not yet run on real Xiongmai hardware.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake Xiongmai DVRIP device (the Sofia hash checked, keepalives, alarms, presets, `OPSNAP`, `--channels 4` for a kit) with its RTSP server checking the login in the path and relaying to mediamtx (`xm_main`, `xm_main265`, `xm_sub`) / through a fresh hub (ADR 0057) | `cargo run -p camstead-dvrip --example fake_dvrip -- --port 34567 --rtsp-port 18712 --upstream <mediamtx port> --control 18711 [--password …] [--main-codec H.265] [--snapshot <jpeg>]` (login `admin` / `fake-xm-pass`; `POST /qa/alarm?channel=0&event=HumanDetect&status=Start`, `POST /qa/drop`, `GET /qa/state` on the control port) / `cd .. && nix develop .#rust -c docs/qa/2026-10-19-dvrip/dvrip_qa.sh <out>` (README there) |

## Traps: Xiongmai DVRIP

- **mediamtx can't serve Xiongmai's RTSP path** (2026-10-21): path names
  allow only letters, digits, `_`, `.`, `-` and `/`, so
  `/user=admin&password=…&channel=1&stream=0.sdp` answers `400` ("invalid
  path name"). The DVRIP QA's fake device has an RTSP front of its own
  (`tests/fake/rtsp.rs`) that checks the login in the path and relays to
  mediamtx at a plain path, rewriting addresses both ways.
- **A DVRIP login's answer spells `DeviceType ` with a trailing space**
  (python-dvr reads it so); and its JSON ends with `\n\0`, sometimes more
  NULs, with titles in GBK. `frame::parse_json` trims and replaces rather
  than refusing.

Retina's errors quote links, which carry Xiongmai's password: `hub/agent-notes/media.md` "Traps: RTSP ingest and retina".

## UniFi Protect

Files: `hub/agent-notes/crates.md` "camstead-unifi".

- **UniFi Protect** (ADR 0056, `camstead-unifi`): after Dahua, before
  external drivers and ONVIF (and in `camstead-embed`); no `probe` (it's
  added by brand or the `unifi-protect` preset, whose `apiKey` makes the
  app ask for the console and the key). The camera's password is the
  console's API key. `connect`: `GET /v1/meta/info` (the key's one try),
  `/v1/cameras` sorted by id; no channel answers `ChooseChannel` (even
  one camera, so "already added" stays per channel); a channel: the
  camera `CONNECTED`, `Console::streams` (high and medium turned on with
  `POST …/rtsps-stream`), one DESCRIBE each on 7447 for codec and size (a
  medium that doesn't play makes sub the high one). `extra` keeps the
  Protect id, the port and the pin, never an alias: a restored camera's
  `stream_source` is `rtsp://<console>:7447/` until its first `events()`
  reads the links, and `refresh_sources` then applies them. `events()`
  subscribes to the console's feed first, then reads the camera and its
  links (`sync`); its stream ends when Protect says the camera isn't
  `CONNECTED` or removed it, when the feed ends, or when a 10-minute
  re-read finds new links. `refresh_info` reuses that read (10 s) and
  re-DESCRIBEs only new links; the camera's index in the console's list
  updates `channel`. A console is shared by its cameras (`Consoles`, by
  address and a hash of the key), and with it one events and one devices
  WebSocket (the `X-API-KEY` header on the upgrade; a devices socket that
  answers 404 is left out after once).

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake UniFi Protect console (the official Integration API over HTTPS with a certificate made per run, `X-API-KEY`, both WebSockets, a G4 Bullet and a G4 Doorbell Pro, `--ptz` a G5 PTZ; no RTSP of its own: serve its aliases on 7447) / through a fresh hub with mediamtx test patterns at the aliases (ADR 0056) | `cargo run -p camstead-unifi --example fake_protect -- --port 18700 [--key …] [--snapshot <jpeg>] [--ptz] [--talk-port 18706]` (key `fake-protect-api-key-0001`; `POST /_fake/event` with a frame, `/_fake/drop`, `/_fake/state/{camera}/{state}`, `/_fake/rotate/{camera}`, `GET /_fake/state`) / `cd .. && nix develop .#rust -c docs/qa/2026-10-19-unifi/unifi_qa.sh <out>` (README there) |

## Traps: UniFi Protect

- **A UniFi stream link's path is the credential**: `rtsp://console:7447/<alias>`
  plays for anyone who has it. `camstead_rtsp::link::redact` only takes a
  login out, so the hub's "stream address changed" line logged the whole
  link; it now logs `link::origin` (scheme, host, port). The driver never
  stores aliases in `extra` (the app's database isn't sealed outside
  Phone only's secrets) and logs `protect::redact`.
- **Protect's links may name another of the console's addresses** (a
  console on several networks; uiprotect, MIT, rewrites them the same
  way): the driver builds `rtsp://<the address the owner typed>:7447/<alias>`
  and never follows the link's host.
- **Protect's event updates are partial**: an `update` carries only what
  changed (`end`, more `smartDetectTypes`), ends are sent more than once,
  and an `update` can be the first frame of an event (born open or
  already ended). The tracker keeps events by id and remembers the last
  128 that ended.
- **The integration API's WebSockets go quiet for 10 minutes** (the
  devices socket) and UniFi OS's proxy closes an idle one then: the feed
  pings both every 30 s and ends after 75 s with nothing back.

## Tapo

Files: `hub/agent-notes/crates.md` "camstead-tapo".

- **Tapo** (ADR 0059, `camstead-tapo`): after ONVIF, before RTSP (an
  address added without a brand stays ONVIF's), in the hub and in
  `camstead-embed`; its factory's `frame_sources()` gives `TapoStreams`
  for `tapo://` links. The `tapo` and `tapo-doorbell` presets try it only
  with a `cloudPassword` (`presets.rs::try_native`); `tapo-battery` is its
  own. The hub keeps the TP-Link password in `cameras.cloud_password`
  (sealed in Phone only, `Place::CameraCloudPassword`, carried by backups)
  for `CLOUD_PASSWORD_BRANDS` only, hands it as `options.cloudPassword` /
  `extra.cloudPassword` (`camstead_core::driver::with_cloud_password`) and
  strips it from what it stores. `connect`: `discover` (no password), the
  login (one try), basic info; a hub answers `ChooseChannel` with its
  children; a channel is a child (`controlChild`, by device id). With a
  Camera Account (the request's user and password), the ONVIF driver
  inside connects at `ports.onvif` for video and detections; without one,
  `look()` opens the stream once for its codec and Digest hash, kept in
  `extra`. A picture is the stream's download request (each one wakes a
  battery camera). Battery cameras keep no warm sub, and their health
  comes from their hub's child list. Doorbell
  presses: one UDP listener on 20005 (`SO_REUSEADDR`), each packet matched
  to a camera by the sender's address. `CAMSTEAD_TAPO_PORTS`
  (`api=…,stream=…,onvif=…,doorbell=…`) moves the ports for QA.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake Tapo camera or H200 hub (the local API's secure, plain or TPAP login, a lock after 5 wrong passwords, the encrypted 8800 stream from the fixtures' test pattern, H.264 or H.265 with A-law, presets, privacy, light, the alarm, talk, the picture; `--onvif-port` with `--rtsp`: the Camera Account's ONVIF over a given RTSP server) / through a fresh hub (ADR 0059) | `cargo run -p camstead-tapo --example fake_tapo -- --bind 127.0.0.2 --control 18444 [--api-port 18443] [--stream-port 8800] [--hub] [--h265] [--login secure\|plain\|tpap] [--password …] [--snapshot <jpeg>] [--onvif-port 2020 --rtsp rtsp://127.0.0.1:18614]` (one loopback address each; `POST /qa/ring`, `/qa/person?seconds=4`, `GET /qa/state`), with the hub's `CAMSTEAD_TAPO_PORTS=api=18443,stream=8800,onvif=2020` / `cd .. && nix develop .#rust -c docs/qa/2026-10-21-tapo/tapo_qa.sh <out>` (README there) |

## Traps: Tapo

- **Move a fake's ports with the factory's `Ports`, never the host**
  (2026-10-21): the hub stores a camera's host bare, and `already_added`
  compares it, so `127.0.0.1:18443` as a host never matched. Tapo's
  devices answer on fixed ports, so each QA fake gets its own loopback
  address (127.0.0.2, .3, .4) and the hub `CAMSTEAD_TAPO_PORTS`.
- **MPEG-TS video PES packets have length 0** (unbounded): a keyframe
  is larger than the 16-bit length. The fakes' muxer writes 0 for video,
  the demuxer ends a PES at the next unit start.
- **Some Tapo firmware asks the 8800 stream for SHA-256 Digest and takes
  MD5 only** (pytapo): one MD5 retry after the 401 while the link names no
  hash yet, which the `Guard` counts as the same try; a second 401 is the
  refusal. The hash that worked is kept in the link (`&hash=`).

## HomeKit

Files: `hub/agent-notes/crates.md` "camstead-homekit".

- **HomeKit** (ADR 0062, `camstead-homekit`): after Ring (and in
  `camstead-embed`); no `probe`, added by brand or a `setupCode` preset.
  Discovery is mDNS on the hub's LAN interfaces (`CAMSTEAD_HOMEKIT_MDNS`
  sends the queries to given responders instead: QA fakes). `connect`:
  the accessory looked up by its id (the user name) or address, then a
  pairing: the password when it's a kept one (`hk1.`, a camera moved
  from Phone only), else one the factory holds for that accessory (a
  bridge's other cameras), else pair-setup with the code (the `Guard`
  first; an accessory mDNS says is paired answers `PairedElsewhere`, `409
  already_paired`, without a try). A held pairing the accessory refuses
  (it was reset) gives way to the code. `extra[KEEP_AS_PASSWORD]` hands
  the hub the pairing; `extra` keeps the id, the port, the `aid` and how
  many stream services it has (`single_stream` under 2). One `Device`
  per accessory and pairing holds one connection for events, snapshots
  and streams; when it fails, mDNS finds the accessory again by its id.
  Each stream the engine opens is one HAP stream session through the
  camera's own `FeedFrames` (`homekit://`), ended when dropped; a closed
  connection ends its streams (HAP does) and its events. Talk (a Speaker
  service, Opus or G.711 agreed) sends into the newest stream session's
  sound port with the hub's keys (HAP has no other way in); with none
  running, the `Talker` opens one and holds it while it lasts. `forget`
  (`CameraManager::remove`, never a restart) removes the hub's pairing
  when it's the accessory's last camera on the hub, waiting 20 s at most.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake HAP camera (pair-setup with its code, a lock after `max_tries`, the database, events, `/resource`, SRTP from the test pattern with an Opus tone, an mDNS responder; `--mdns <addr>:5353` joins the group) / HAP-python's camera and the fake through a fresh hub, in a network namespace of the script's own (ADR 0062) | `cargo run -p camstead-homekit --features fake --example fake_hap -- --bind 127.0.0.1 --port 51826 --mdns 127.0.0.1:15353 --control 18930 [--doorbell] [--cameras 2] [--audio opus\|pcma\|aac-eld]` (code `031-45-154`; `POST /qa/motion?aid=1&on=1`, `/qa/ring?aid=1`, `/qa/drop`, `GET /qa/state`), with the hub's `CAMSTEAD_HOMEKIT_MDNS=127.0.0.1:15353` / `cd .. && nix develop .#homekit-qa -c docs/qa/2026-10-22-homekit/homekit_qa.sh <out>` (README there) |

## Traps: HomeKit

- **SRP values with a leading zero byte are where HAP implementations
  differ**: Apple's ADK pads `A` in `M2` and strips it in `M1`; HAP-python
  hashes `A` as sent and drops a leading zero of `K` (so 1 pairing in 256
  would fail as a wrong code). The client draws its secret again until
  `A` and `K` have none (`srp::client`); every reading then agrees.
- **Never browse mDNS by multicast in tests**: `make check` would ask the
  real network it runs on (and see its HomeKit accessories). Tests send their
  queries to the fake's responder (`Options::unicast`); the QA runs in a
  network namespace of its own (`unshare -rn`, a dummy `qa0`). Nothing
  but the QA's fakes ever gets a pair-setup.
- **HAP-python echoes the controller's SRTP keys as its own**, and its
  ffmpeg sends from the hub's own address when both run on one host (the
  hub told it `10.77.0.1`; Linux sends a local packet from the
  destination's address). The stream takes SRTP from any address (the tag
  says it's the camera's) and filters by the camera's address only
  without SRTP.
- **ffmpeg's `localrtcpport` binds the hub's port number** on the camera's
  side (HAP-python's `FFMPEG_CMD`): on one host it collides with the hub's
  own socket. The QA's camera leaves it out.
- **HAP-python 5.0's `driver.start()` dies on Python 3.14**
  (`asyncio.SafeChildWatcher` is gone): `fake_camera.py` runs
  `driver.async_start()` on `driver.loop` itself.
- **The stream asks for a keyframe only until it has one** (`stream.rs`
  `reports`: a PLI on every second report). When the fake opened on a
  keyframe, a loaded machine ran the first report after that keyframe
  had come, so no PLI went out and "a keyframe asked for at the start"
  failed. The fake (`fake/media.rs`) now starts mid picture group and
  sends its first keyframe only when asked: no picture without the
  hub's PLI, however late the first report.
- **A request just after an accessory drops its connections can go out
  on the old one**: the driver reuses its connection until its reader
  has seen the close, so that request is answered or fails with "the
  connection to the camera closed" (reset by peer). Only the next one
  connects again. Tests wait for the outcome they expect (the reset
  test retries until the pairing is refused), never a fixed sleep.
- **Short TLV8 items of one type can come back to back with no
  separator** (HAP-python's supported sizes): `tlv8::Tlv` joins a fragment
  to the one before only when that one was 255 bytes long.
- **HomeKit accessories change port when they restart**, and may change
  address: a connection that fails is retried where mDNS says the
  accessory's id is now (`Device::connection`).

## Matter

Files: `hub/agent-notes/crates.md` "camstead-matter".

- **Matter** (ADR 0063, `camstead-matter`): after Ring (and in
  `camstead-embed`, but not for iOS: ADR 0102, `hub/agent-notes/platforms.md`
  "Traps: the hub inside the app and iOS"); no `probe`, added by the `matter` preset
  (`setupCode`) or brand with `matterCode` (`options.matterCode`; the
  user name may be empty, `NO_LOGIN_BRANDS`). An empty `host`: `api.rs`'s
  add asks `DriverFactory::locate` (mDNS `_matterc._udp` by the code's
  discriminator on `reach.interfaces().lan`), then the usual add.
  `MatterFactory` starts the hub's Matter node on first use
  (`node::Node`: rs-matter on a thread of its own, jobs sent as closures
  over `Ctx`, the hub's Camera Controller endpoint 1 with the WebRTC
  Transport Requestor, `Inbound` routing each camera's answer, candidates
  and end by fabric index, node and session; rs-matter's operational
  resolves answered from `Ctx::set_peer`, never from mDNS). `connect`:
  PASE and AddNOC on a throwaway node (`ops::commission_pase`), CASE and
  `CommissioningComplete` on the hub's (`ops::commission_case`, TCP then
  UDP), the label, `ops::describe` (endpoints by server list, CamAV's
  features). `extra[KEEP_AS_PASSWORD]` is the `Login` (`matter1:…`: the
  hub's `Fabric` with the camera's node and fabric index); the factory
  learns fabrics from restores and adds new cameras to the first.
  Video: `CameraDriver::on_demand` (no warm sub, quick stop),
  `frame_source` = `live::MatterFrames` over `live::Live` (one
  `peer::start` call per camera, shared, `EndSession` 10 s after the last
  hold). Events: `ops::read_events` every second from the last number
  (`events::Tracker`). `forget` (on `DELETE`): `Live::stop_and_wait`,
  then `RemoveFabric`.
- **From the iPhone** (ADR 0102): the same add comes from the app's Matter
  extension, with the code Apple's MatterSupport sheet hands it (its
  commissioning window, about 5 minutes) and usually the camera's
  address, found over Bonjour. Nothing in the hub changed. Only a paired
  hub takes it: the hub inside the iPhone app has no Matter until rs-matter
  is CSA-certified (ADR 0102).

QA, from `hub/`:

| Goal | Command |
|---|---|
| A virtual Matter camera (another admin's fabric first, the spec's test code `34970112332`, a test pattern and an Opus tone over WebRTC, motion and a doorbell button) / with rs-matter's own camera example through a fresh hub in a private network namespace (ADR 0063) | `cargo run -p camstead-matter --features fake --example fake_matter_camera -- --bind 127.0.0.1 --port 5540 --control 18930 [--passcode …] [--alone]` (`POST /qa/motion?on=1`, `/qa/ring`, `/qa/window`; `GET /qa/state`) / `cd .. && nix develop .#rust -c docs/qa/2026-10-22-matter/matter_qa.sh <out> <rs-matter checkout>` (README there) |

## Traps: Matter

- **rs-matter 0.4.1 reuses a finished PASE session by the peer's
  address** (2026-10-22): after the reference camera was commissioned and
  removed, the next camera at 10.77.0.1:5540 got the old session's
  messages, answered `SessionNotFound`, and the add failed after MRP's
  retries. The sessions table is private, so the driver runs the PASE
  half on a throwaway node (`Node::start`, dropped after AddNOC); fixed
  upstream after 0.4.1 (rs-matter #603, #605).
- **An existing session is reused whatever it runs over**: rs-matter's
  `initiate_with_transport` asks for TCP only when it makes a new CASE
  session, and a UDP one can't carry a 4 KB SDP offer (the hub's offer
  with H.264 and Opus is ~4.2 KB). Commissioning's CASE goes over TCP
  first, so the session the hub keeps is a TCP one; rs-matter prefers TCP
  sessions when it picks one.
- **A Matter session with data waiting that it never reads** (no live
  view, no events, a snapshot that times out; mostly on Windows with few
  cores) was async-io's `poll_readable` missing every event. Fixed in our
  copy, `hub/vendor/async-io` (2026-12-24; `hub/vendor/README.md`). Keep the
  copy until `camstead-matter`'s `tests/async_io.rs` passes without it.
- **A camera ending its session doesn't hear `EndSession` after
  `RemoveFabric`**: removing the fabric drops every session on it, so the
  removal ends the WebRTC session first (`Live::stop_and_wait`).
- **rs-matter's controller node needs a whole `Matter` on the heap**
  (its packet buffers are 1 MiB each with `large-buffers`): `Box::<Matter>::new_uninit()` and
  `init_with`, not `Box::<MaybeUninit<Matter>>` (that's a box of a
  `MaybeUninit<MaybeUninit<…>>`); its futures run on a 32 MiB stack.
- **`gen` is a keyword in edition 2024**: rs-matter's `cert::gen` module
  is `cert::r#gen`.
- **rs-matter's camera example needs a route to anywhere** to pick its
  host candidate (it connects a UDP socket to 198.51.100.1): the QA's
  network namespace adds `ip route add default dev d0`. Its builtin mDNS
  picks an interface with BROADCAST (never the loopback) and an IPv6
  address: the namespace's dummy link has both.

rs-matter and iOS (nix 0.31): `hub/agent-notes/platforms.md` "Traps: the hub inside the app and iOS".

## TP-Link Kasa

Files: `hub/agent-notes/crates.md` "camstead-kasa".

- **Kasa** (ADR 0079, `camstead-kasa`, brand `kasa`): after Blue Iris in
  the hub and in `camstead-embed`, through the catalog's `kasa` preset
  (never probed: the brand scan only names it from ports 9999 and
  19443). The TP-Link email and password are the camera's user and
  password. `connect`: `get_sysinfo` on 9999 (best effort, 2 s), then the
  stream on 19443 once (the `Guard`: a `401` held 30 minutes), its first
  keyframe's SPS for the size and whether µ-law comes; the certificate
  pinned on first use (`extra`: `port`, `pin`). Live video is a frame
  source (`KasaFeeds` → `FeedFrames`): `stream::open` and its parts as
  units; a `503` (another client) asked again twice, 700 ms apart. One
  stream: `single_stream`. No events or snapshots (`Unsupported`), so
  health comes from video. `CAMSTEAD_KASA_PORTS` (`stream=…,info=…`)
  moves the fixed ports for QA.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake Kasa camera (the HTTPS stream with a certificate of its own, chunked or `--plain`, the fixtures' H.264 and a µ-law tone, `401` and `503`; `get_sysinfo` on the info port) / through a fresh hub (ADR 0079) | `cargo run -p camstead-kasa --features fake --example fake_kasa -- --bind 127.0.0.2 --stream-port 19790 --info-port 19791 [--password …] [--plain]`, with the hub's `CAMSTEAD_KASA_PORTS=stream=19790,info=19791` / `cd .. && nix develop .#rust -c docs/qa/2026-10-23-bridges/kasa_qa.sh <out>` (README there) |

## Traps: TP-Link Kasa

- **Some Kasa firmware answers HTTP/1.0 with `Transfer-Encoding:
  chunked` and a `Content-Length` that isn't one** (go2rtc): an HTTP
  client library refuses or truncates it, so `stream.rs` reads the
  response itself over `tokio-rustls`, de-chunking only a body that
  doesn't start with `--`. The delimiter `--data-boundary--` looks like a
  multipart end: parts are read line by line. The fake serves both
  (`--plain`).
- **The camera holds its one stream a moment after the client left**
  (until its next write fails): a stream opened right after `connect`'s
  look got `503`. `KasaFeeds` asks again twice; QA's "another client"
  check expects `503` while the hub watches.
- **The Basic login is the email and the password in base64**, the
  whole pair in base64 again: `stream::authorization`. A plain password
  there is a `401`, which the `Guard` then holds.

## DoorBird

Files: `hub/agent-notes/crates.md` "camstead-doorbird".

- **DoorBird** (ADR 0080, `camstead-doorbird`, brand `doorbird`): after
  Kasa in the hub and in `camstead-embed`, through the catalog's
  `doorbird` preset (kind doorbell); never probed. `connect`: the API's
  endpoint (HTTPS on `ports.https`, then HTTP on `ports.http` at home,
  `hello` without a login), `info.cgi` as the one try (`Guard`; `423` is
  `LockedOut(60)`), `describe_first` over `MAIN_PATHS` for main and
  `SUB_PATH` for sub, then `audio-receive.cgi` once for whether sound
  comes. `extra`: `tls`, `port`, `pin`, `rtspPort`, `main`, `sub`,
  `sound`. Live video is a frame source (`DoorbirdFeeds` → `Live`):
  `camstead_bridge::rtsp::RtspStream` with the API's µ-law. Events:
  `monitor.cgi` while watched (a press pulses `visitor`, motion is set
  and cleared). Talk: `DoorbirdTalk`. Every request (RTSP's DESCRIBEs
  too) waits for the door station's `Pace`. `CAMSTEAD_DOORBIRD_PORTS`
  (`http=…,https=…,rtsp=…`) moves the fixed ports for QA.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake DoorBird (the LAN API with a user, `423` after five wrong logins, the monitor, a µ-law tone, the speaker measured, other calls listed; no RTSP) / through a fresh hub with mediamtx as its RTSP (ADR 0080) | `cargo run -p camstead-doorbird --features fake --example fake_doorbird -- --bind 127.0.0.1 --port 19810 [--password …] [--tls]` (`POST /_fake/ring`, `/_fake/motion/{on\|off}`, `GET /_fake/state`), with the hub's `CAMSTEAD_DOORBIRD_PORTS=http=19810,rtsp=19811` / `cd .. && nix develop .#rust -c docs/qa/2026-10-23-bridges/doorbird_qa.sh <out>` (README there) |

## Traps: DoorBird

- **Never add a call outside `api::USED`**: the door station opens the
  door, restarts and reconfigures SIP through the same API with the same
  login. The fake answers anything else `404` and lists it in `others`;
  the crate's tests and the QA script require it empty.
- **A locked API answers `423` even to the probe without a login**: the
  fake does too, so a test counting `423`s sees the probe's as well.
- **The API's sound has no timestamps**: `Live` stamps it from the
  video's latest time and counts samples; a test of lip sync needs a
  real door station.

## ESeeCloud and dvr163 (bubble)

Files: `hub/agent-notes/crates.md` "camstead-bubble".

- **Bubble** (ADR 0081, `camstead-bubble`, brand `bubble`): after
  DoorBird in the hub and in `camstead-embed`, through the catalog's
  `eseecloud` preset (default user admin); never probed (34567 is also
  DVRIP's, and the first thing sent is the login). `connect`: a session
  on the typed port, else `Options::ports` (80, 34567), opened on the
  chosen input (0 first): its XML gives the inputs, its login is the one
  try (`Guard`). More than one input without a channel: `ChooseChannel`.
  `look` waits for a keyframe and sound. `extra`: `port`, `channel`,
  `streams`. The host is kept as typed (with its port). Each stream is a
  session of its own through `BubbleFeeds` → `FeedFrames`.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake bubble device (a recorder by default, `--inputs 1` a camera; `--h265` for the first input's main, `--plain-xml` for an unpadded XML) / through a fresh hub (ADR 0081) | `cargo run -p camstead-bubble --features fake --example fake_bubble -- --bind 127.0.0.1 --port 19830 [--password …] [--inputs 4] [--h265] [--plain-xml]` / `cd .. && nix develop .#rust -c docs/qa/2026-10-23-bridges/bubble_qa.sh <out>` (README there) |

## Traps: ESeeCloud and dvr163 (bubble)

- **"Too many viewers" comes after the login, not instead of it**: the
  fake (as go2rtc reads devices) answers the login, then sends kind 8.
  `client::open` waits for the first media before it returns, so a full
  device is `Busy` there, not a stream that ends at once.
- **A device counts a viewer that just left** until its next write
  fails: a stream opened right after `connect`'s look met "too many".
  `BubbleFeeds` asks again twice, 700 ms apart.
- **The XML is not well formed** (`<vin0>` closes `<vin0 …>`) and is
  padded with `#` by some devices and not by others: `proto::layout`
  reads tags by hand, and the frame reader skips to the sync byte.
- **Newer ESeeCloud cameras speak `/livestream`, not bubble** (ADR 0090):
  the driver tries bubble on every port first and the newer stream only
  when nothing answers bubble, so an older device never meets a Basic
  header. A login longer than 20 characters goes to the newer stream
  only (bubble's login field holds 20). Its body may come chunked, and
  its stamps are µs in 32 bits, which wrap after about 71 minutes.

## GoPro (ADR 0091)

Files: `hub/agent-notes/crates.md` "camstead-gopro".

- **GoPro** (`camstead-gopro`, brand `gopro`, preset `gopro` with
  `noLogin`): no login; the hub's add flow lets it through with an empty
  password (`NO_LOGIN_BRANDS` in `camstead-hub/src/cameras.rs`).
  `discover` finds a camera on the hub's USB networks (`172.2X.1YZ.51`
  for a hub at `172.2X.1YZ.*`); on the camera's own Wi-Fi it is
  `10.5.5.9:8080`. `connect`: status, info, then the webcam or, where
  it fails (501, HERO13's 500, or no picture), the preview; `look` waits
  for a keyframe. The
  stream comes as MPEG-TS over UDP (8554; `CAMSTEAD_GOPRO_UDP_PORT` for
  QA hubs), read from the camera's address only, kept awake every 3 s
  and stopped once the shared session's last hold goes (`on_demand`).
  No sound, snapshots or events: the status poll is its presence. Only
  the calls in `api::USED` are made: never the shutter or a setting.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake GoPro (a HERO12's webcam; `--old --no-webcam --hevc-preview` an older camera's H.265 preview) / through a fresh hub (ADR 0091) | `cargo run -p camstead-gopro --features fake --example fake_gopro -- --bind 127.0.0.1 --port 20010 [--old] [--no-webcam] [--hevc-preview]` / `cd .. && nix develop .#rust -c docs/qa/2026-10-23-more-sources/gopro_qa.sh <out>` (README there) |

## Traps: GoPro

- **The stream goes to a UDP port the hub names**: tests that run at
  once each need their own (`tests/driver.rs` gives each one), and a QA
  hub beside a running hub sets `CAMSTEAD_GOPRO_UDP_PORT`.

## Creality K2 printers (ADR 0093)

Files: `hub/agent-notes/crates.md` "camstead-creality".

- **Creality** (`camstead-creality`, brand `creality`, preset `creality`
  with `noLogin`): the printer's camera page on port 8000; the offer and
  answer are base64 JSON posted to it (`api::exchange`). Video only (the
  offer has no audio m-line: `rtc::Config.audio = false`), no ICE
  servers, one `SharedSession` for every viewer; its page polled every
  15 s is its presence.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake K2 printer / through a fresh hub (ADR 0093) | `cargo run -p camstead-creality --features fake --example fake_creality -- --bind 127.0.0.1 --port 20030` / `cd .. && nix develop .#rust -c docs/qa/2026-10-23-more-sources/creality_qa.sh <out>` (README there) |

## Traps: Creality

- **The K2's answer names a payload type the offer never had** (and
  Google's `x-google-*` fmtp lines), which str0m refuses ("Missing
  a=rtp_map"). `api::fix_answer` drops the first payload type when the
  answer lists two or more, and those fmtp lines. The fake's `quirky()`
  picks a payload type the offer doesn't use: a fixed 127 collided with
  the offer's own.

# Cameras through the maker's cloud
Read before working on `camstead-cloudkeys`, `camstead-tutk` (TUTK at home) or the Xiaomi, eufy, Vivint, Ring, Arlo, Blink, Google Nest, Tuya, SimpliSafe, Wyze, Verkada, Roborock or Ivideon drivers: opt-in per camera (root rules 2 and 3; the root's `agent-notes/brands.md` "Maker clouds: exceptions to rules 2 and 3"). Each driver's files: `hub/agent-notes/crates.md`.

## Traps: maker clouds, Xiaomi and eufy

- **`opus::Decoder` isn't `Sync`**: a camera session holding one across an
  `.await` in an `async_trait` method isn't `Send`. `cloudkeys::sound`
  keeps it in a `Mutex` (only `get_mut`, never locked).
- **The maker drivers' `qa` feature points the account's login at fakes**
  from the environment (`CAMSTEAD_QA_XIAOMI_CLOUD`, `CAMSTEAD_QA_EUFY_CLOUD`,
  and Ring's `CAMSTEAD_QA_RING_CLOUD`, ADR 0061):
  build the hub with `--features qa` for QA only, never a release.
- **The workspace's reqwest has no `form` feature**: `RequestBuilder::form`
  doesn't exist; write the body with `url::form_urlencoded` and set its
  content type (Ivideon's `auth.rs`).

A test that reads logs: `hub/agent-notes/rust.md` "Traps: tests".

## Ring

Files: `hub/agent-notes/crates.md` "camstead-ring".

- **Ring** (ADR 0061, `camstead-ring`): after UniFi (and in
  `camstead-embed`); no `probe`, added by the `ring` preset (`signIn`) or
  brand. `DriverFactory::account_host` gives the account's host
  (`ring-<12 hex>` of the email's SHA-256), so `connect_new` takes an
  empty address and "already added" is per account and channel.
  `connect`: a password that is a kept login (a camera moved from Phone
  only) is used as is; else a sign-in kept 15 minutes (by email and a
  hash of the password), else Ring's OAuth (`makerCode` after
  `MakerCloud{CodeNeeded}`). `extra[KEEP_AS_PASSWORD]` hands the hub the
  login (refresh token + hardware id) it stores as the password;
  `login_updates` hands each turned-over one to `cameras.rs::keep_logins`,
  which stores it (and wakes a camera whose login was refused). Cameras of
  one account share an `Account` (one refresh at a time; a revoked token
  is never tried again until a fresh sign-in `replace`s it). Events: one
  poll per account and location (`events::Feeds`, 5 s; the first read
  only marks what's there); a ding is a 5 s `visitor` pulse, motion 15 s.
  **Video:** `CameraManager` keeps the owner's answer in `meta`
  (`cloud_video`) and calls `set_cloud_video`; while it isn't on no source
  is registered at all, `ensure_cloud_video` refuses live view and manual
  recording, and `LiveVideo::subscribe` refuses in the driver. When on,
  each stream is the engine's frame source (ADR 0059): the camera's own
  `camstead_cloudkeys::FeedFrames` over `RingFeeds`
  (`CameraDriver::frame_source`, links `ring://<host>/<stream>`): every
  connection the engine opens is a hold on one Ring session (`live.rs`: ticket, signalling socket, str0m
  peer, PLI every 4 s, `activate_session`), which ends 10 s after the last
  hold; the engine's `set_quick_stop` drops an unwatched cloud camera's
  source after 5 s instead of 60.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake Ring cloud (OAuth with the two-step code `123456` for `owner@example.com` / `Fake-ring-pass-1`, a battery doorbell 30 and a spotlight camera 12, snapshots, an event history, live-view tickets, the signalling socket with a test-pattern WebRTC sender) / through a fresh `qa` hub and headless Chrome (ADR 0061) | `cargo run -p camstead-ring --features fake --example fake_ring -- --port 18800 [--h264 <annex-b>] [--fps 15] [--audio both\|opus\|pcmu]` (`POST /_fake/ding/30`, `/_fake/motion/30?person=1`, `/_fake/revoke`, `/_fake/expire`, `/_fake/down`, `/_fake/up`, `/_fake/offline/30/1`, `/_fake/talk/clear`; `GET /_fake/state`, `GET /_fake/talk.wav`) / `cd .. && nix develop .#rust -c docs/qa/2026-10-21-ring/ring_qa.sh <out>` (README there; step 6 talks through the hub) |

## Traps: Ring

- **A killed viewer holds a Ring session for ~50 s**: the hub notices a
  WebRTC viewer that vanished (Chrome killed, a phone gone) only when its
  connection times out (~35 s), then the engine's 5 s and Ring's 10 s.
  The app closes with `DELETE /v1/live/{id}`, which ends it in ~15 s.
- **The privacy check refuses every `*.h264`** (recordings): the fake
  Ring cloud's synthetic `src/fake/testsrc.h264` is allowed by its exact
  path in `tools/privacy_check.sh`. A new synthetic clip needs its own line.
- **A Ring camera's event poll first only marks what's there**, so the
  hub's `events()` waits for that first read before it returns: a ding
  right after a subscription would otherwise count as old and be lost.
- **A Ring talker holds Ring's session until it's dropped, not when it's
  closed** (2026-10-22): `RingTalk::close` only switches the speaker off;
  its hold on the session goes with the value. The hub's `TalkManager`
  drops it right after; a test that keeps it after `close` waits for a
  session end that never comes.
- **The fake Ring cloud's answer has both G.711 and Opus by default**
  (str0m answers with every codec it shares): talk goes as Opus then, as
  ring-client-api does when the answer names Opus, while the fake's own
  tone stays G.711. Ring's real answer has one; `--audio pcmu|opus`
  (`fake::FakeAudio`) gives the fake one too.

## Arlo

Files: `hub/agent-notes/crates.md` "camstead-arlo".

- **Arlo** (ADR 0065, `camstead-arlo`): after Ring (and in
  `camstead-embed`), added and kept as Ring's (`account_host`:
  `arlo-<12 hex>`), but the kept login is the **password** with the
  device id and the trusted-browser cookie (`arlo1.` base64 JSON): Arlo's
  tokens last two hours and there's no refresh token, so `Account::session`
  signs in again by itself, never asking for a code (`Untrusted` →
  `AuthFailed` instead), and broadcasts the turned-over cookie through
  `login_updates`. A code asked for waits in `ArloFactory::codes` (its
  `factorAuthCode`) for the next request's `makerCode`. Events: one MQTT
  connection per account (`events::Feeds`; `mqtt.rs` is a small MQTT 3.1.1
  client over WebSocket or TLS) and the base stations' subscriptions every
  minute (never a camera on Wi-Fi alone). **Video:** the shared
  `camstead_cloudkeys::session::SharedSession` (one stream per camera,
  refused while off, `activityState: idle` 10 s after the last hold) over
  `live.rs` (`startStream` as Arlo's iPhone app) and `rtsps.rs` (retina on
  `camstead_rtsps::open_trusted`, TLS checked by
  `camstead_cloudkeys::tls::MakerTrust`: the Mozilla roots and Arlo's
  domains for a link that names an address). Snapshots: the device list's
  last picture only.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake Arlo cloud (`owner@example.com` / `Fake-arlo-pass-1`, code `246810`; a SmartHub `FAKEBS0001` with cameras `FAKECAM0001`, `FAKECAM0002` and a doorbell `FAKEDB0001`; an MQTT broker; an RTSPS media server behind its own authority, domain `arlo.test`) / through a fresh `qa` hub and headless Chrome (ADR 0065) | `cargo run -p camstead-arlo --features fake --example fake_arlo -- --port 19210 --media-port 19211 --ca-out <file> [--no-mfa]` (`POST /_fake/motion/{id}?on=1&person=1`, `/_fake/ding/{id}`, `/_fake/expire`, `/_fake/revoke`, `/_fake/down`, `/_fake/up`, `/_fake/offline/{id}/1`, `/_fake/mfa/0`; `GET /_fake/state`) / `cd .. && nix develop .#rust -c docs/qa/2026-10-22-arlo-blink/arlo_qa.sh <out>` (README there) |

## Blink

Files: `hub/agent-notes/crates.md` "camstead-blink".

- **Blink** (ADR 0066, `camstead-blink`): after Arlo (and in
  `camstead-embed`), added and kept as Ring's (`account_host`:
  `blink-<12 hex>`; the kept login is Blink's refresh token and the UUID
  hardware id, `blink1.`). A PIN asked for waits in `BlinkFactory::codes`
  (the sign-in's cookies, CSRF token and PKCE verifier) for the next
  request's `makerCode`. Events: one poll of the account's clips
  (`events::Feeds`, 30 s; the first read only marks). **Video:** the shared
  `SharedSession` over `immis.rs` (the live-view command, then TLS by
  `MakerTrust` for Blink's domains, the login header, keepalives, the
  command polled; `0x07` and the command done 10 s after the last hold). A
  view Blink ends (about 5 minutes) ends the session; the engine's retry
  opens the next. Snapshots: the homescreen's thumbnail only (read at most
  every 30 s).

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake Blink cloud (`owner@example.com` / `Fake-blink-pass-1`, PIN `135790`; network 7 with a Sync Module and cameras 101, 102, a Mini 201, a doorbell 301; an immis server behind its own authority, domain `blink.test`) / through a fresh `qa` hub and headless Chrome (ADR 0066) | `cargo run -p camstead-blink --features fake --example fake_blink -- --port 19220 --immis-port 19221 --ca-out <file> [--duration 300]` (`POST /_fake/motion/{id}`, `/_fake/ding/{id}`, `/_fake/expire`, `/_fake/revoke`, `/_fake/down`, `/_fake/up`, `/_fake/offline/{id}/1`; `GET /_fake/state`) / `cd .. && nix develop .#rust -c docs/qa/2026-10-22-arlo-blink/blink_qa.sh <out>` (README there) |

## Traps: Arlo and Blink

- **An Arlo snapshot needs no token** (a presigned link from the device
  list, kept a minute): after Arlo drops the session the hub notices only
  at its next call to Arlo's API, the base station's subscription within
  the minute. QA that waits for the renewed login waits that long.
- **Arlo's media server is named by its address** (`rtsp://<ip>:443/…`):
  rustls checks a certificate against the link's host, so
  `camstead_cloudkeys::tls::MakerTrust` checks a link by address against a
  name in the maker's domains from the certificate instead. Fakes need a
  `*.<domain>` name (`testing::Authority::new(domain)`), not just
  `127.0.0.1`. Blink's immis links name an address too.
- **A Blink camera's `refresh_info` reads a homescreen cached 10 s**:
  a test that expires the fake's tokens and then calls it sees no
  refresh; a snapshot (which fetches the thumbnail with the token) does.

## Google Nest

Files: `hub/agent-notes/crates.md` "camstead-nest".

- **Google Nest** (ADR 0064, `camstead-nest`): after Ring (and in
  `camstead-embed`); no `probe`, added by the `nest` preset (`oauth`) or
  brand. The user name is the Device Access project id
  (`account_host`: `nest-<12 hex>` of its SHA-256), the password the
  OAuth client's secret, `options.oauth` (`AddCameraRequest::oauth`) the
  client's id, the Pub/Sub subscription and, after
  `MakerCloud{ConsentNeeded(url)}` (`409 maker_consent_needed`,
  `details.url`), the address Google's consent ended on (`code`: its
  `state` checked against the one the factory handed out, 30 minutes).
  The code is exchanged once; the tokens are kept 15 minutes for the
  other channels (by project, client and secret). `extra[KEEP_AS_PASSWORD]`
  is the `Login` (`nest1.` + base64url of the refresh token and the
  client), so a password may be 512 characters (`cameras::MAX_PASSWORD`).
  Signing in again: `PUT …/password` with an empty password and `oauth`
  takes the stored login (`admin.rs::set_login`), which with no code
  answers the consent page when Google refused it. Cameras of one project
  share an `Account` (its device list too, 20 s: Google allows 5 lists a
  minute per user). Events: one Pub/Sub pull per account and
  subscription (`events::Feeds`, acknowledged, deduplicated by the
  message's `eventId`); no subscription, no events (the camera still
  plays). `snapshot` is an event's picture only (`GenerateImage`, within
  25 s of the event, RTSP cameras), which the hub's event pictures ask
  for; `capabilities.snapshot` is false. **Video** as Ring's
  (`cloud_video`, `set_cloud_video`, `FeedFrames` over `NestFeeds`, links
  `nest://<host>/<stream>`): `live::LiveVideo` starts `webrtc::start`
  (str0m offer: audio receive only, video, a data channel; Google's answer
  through `webrtc::fix_answer`) or `rtsp::start` (`GenerateRtspStream`,
  `camstead_rtsps::open_verified` with Mozilla's roots, retina in Annex
  B with AAC), extends it a minute before Google's five minutes (a
  battery camera's refusal leaves it to end), stops it 10 s after the last
  hold. The `qa` feature takes Google's address from
  `CAMSTEAD_QA_NEST_CLOUD` and one more RTSPS root from
  `CAMSTEAD_QA_NEST_CA` (DER).

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake Google for Nest (project `0f1e2d3c-fake-4000-8000-00000000c0de`, its made-up client and secret in `fake::Options`, the consent page that redirects at once, a WebRTC doorbell `fake-doorbell-1` and an RTSP camera `fake-camera-2`, Pub/Sub, a WebRTC sender answering as Google does, an RTSPS server behind its own authority) / through a fresh `qa` hub and headless Chrome (ADR 0064) | `cargo run -p camstead-nest --features fake --example fake_nest -- --port 19190 --rtsps-port 19191 --ca <der file> [--lifetime 300]` (`POST /_fake/motion/<device>?person=1`, `/_fake/chime/<device>`, `/_fake/sound/<device>`, `/_fake/revoke`, `/_fake/expire`, `/_fake/down`, `/_fake/up`; `GET /_fake/state`) / `cd .. && nix develop .#rust -c docs/qa/2026-10-22-nest/nest_qa.sh <out>` (README there) |

## Traps: Google Nest

- **str0m drops a candidate line it can't read, silently**: Google's
  answer writes `a=candidate: 1 udp …` (no foundation) and `a=sendrecv`
  to a receive-only offer, so nothing connects. `webrtc::fix_answer`
  writes them back (as python-google-nest-sdm does); the fake answers the
  same broken way on purpose (`fake::sender::googleify`).
- **The Nest account's device list is shared for 20 s**: a test that
  wants a refresh or a revoked token to show must call Google with
  something that isn't cached (an event picture, a stream), not
  `refresh_info`.

## Tuya

Files: `hub/agent-notes/crates.md` "camstead-tuya".

- **Tuya** (ADR 0067, `camstead-tuya`): after Blink (and in
  `camstead-embed`); no `probe`, added by the `tuya-cloud` preset
  (`signIn`) or brand. The user name is the cloud project's Access ID
  (`account_host`: `tuya-<12 hex>` of its SHA-256), the password its Access
  Secret. `connect` finds the data center: a `grant_type=1` token in each
  (`options.country` first, as eufy's), and the first whose
  `associated-users/devices` has cameras (none anywhere: `not_in_account`);
  that sign-in is kept 15 minutes for the other channels.
  `extra[KEEP_AS_PASSWORD]` is the `Login` (`tuya1.`: Access ID, secret,
  data center); a new secret given for one camera (`PUT …/password`)
  `replace`s the shared `Account`'s login and reaches the others through
  `login_updates`. Every request is signed (`sign.rs`); a refused signature
  marks the account revoked (`auth_failed`) until a new secret comes.
  The device list is shared for 20 s and read again every 5 minutes.
  Events: one Pulsar WebSocket consumer per project (`events::Feeds`,
  Failover: one hub per project), only in the data centers that have the
  service (none in Eastern America, Western Europe, Singapore); a dropped
  consumer forgets the device list and sends `Lost`, so a camera whose
  cloud is down goes offline within seconds; protocol 20's `offline` ends
  its events at once. **Video** as Arlo's: `SharedSession` over `live.rs`
  (`allocate_rtsp` only once on, the device's `online` checked first),
  `rtsps.rs` (the link's `echo:<password>` login taken out of the link and
  given to retina and `camstead_rtsps::open_trusted_with_login`, whose
  bridge signs Digest again for Tuya's URI; `MakerTrust` for Tuya's
  domains), H.264/H.265 with AAC or G.711. No snapshot (`capabilities.snapshot`
  false), talk, PTZ or siren. The `qa` feature takes the cloud from
  `CAMSTEAD_QA_TUYA_CLOUD` (all data centers at one address, its message
  service on `ws://` there), the authority from `CAMSTEAD_QA_TUYA_CA` (PEM)
  and the domain from `CAMSTEAD_QA_TUYA_DOMAIN`.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake Tuya cloud (project `fakeaccessid00000001` / `not-a-real-tuya-secret-000000001`, after `/_fake/revoke` `…000000002`; a linked account with a camera `fakevdevo0000000cam1`, a battery doorbell `fakevdevo0000000door` and a plug, the list in pages of 2; the message service; an RTSPS media server behind its own authority, domain `tuya.test`) / through a fresh `qa` hub and headless Chrome (ADR 0067) | `cargo run -p camstead-tuya --features fake --example fake_tuya -- --port 19310 --media-port 19311 --ca-out <file> [--expire 7200]` (`POST /_fake/motion/{id}?person=1`, `/_fake/ding/{id}`, `/_fake/expire`, `/_fake/revoke`, `/_fake/down`, `/_fake/up`, `/_fake/offline/{id}/1`, `/_fake/unlink/1`, `/_fake/plan/1`; `GET /_fake/state`) / `cd .. && nix develop .#rust -c docs/qa/2026-10-22-tuya/tuya_qa.sh <out>` (README there) |

## Traps: Tuya

- **The Tuya account's device list is shared too** (`Options::devices_fresh`,
  20 s): tests set it short, or a lapsed token or a reset secret never
  shows through `refresh_info`.
- **A fake's token prefix mustn't begin a real field's value**: the Tuya
  fake's `fakeacc…` tokens matched the Access ID `fakeaccessid…` in the QA
  script's database grep, a false "secret in the clear". Its tokens are
  `faketok…` and `fakerfr…`.

## SimpliSafe

Files: `hub/agent-notes/crates.md` "camstead-simplisafe".

- **SimpliSafe** (ADR 0068, `camstead-simplisafe`): after Tuya (and in
  `camstead-embed`), added as Nest's are but by the account's email
  (`account_host`: `simplisafe-<12 hex>`) and no password: without
  `oauth.code` the factory answers `MakerCloud{ConsentNeeded(url)}` with
  SimpliSafe's Auth0 page (its PKCE verifier and `state` wait in
  `SimplisafeFactory::pages`, 30 minutes, by email), and the address the
  page ended on is exchanged once; the sign-in is kept 15 minutes for the
  other channels. The kept login is the refresh token and the user id
  (`ss1.`); a kept login with `oauth: {}` (sign-in again) that SimpliSafe
  refuses answers the page again. Cameras of one account share a `Shared`
  (the `Account` and the camera list, 15 s; event pictures by camera).
  Events: one socket per account (`events::Feeds`). `events()` also sends
  `Privacy` from the shutter setting for the alarm's mode, read again
  every `recheck_every` (60 s) and 3 s after any other event. Whatever
  could open the shutter (the media server's picture, every start of a
  live view, the wake, and the live view again after the wake) first
  reads the camera with `Shared::shutter_open` and is refused while the
  shutter is closed. **Video:** the shared `SharedSession` over
  `live::FlvStream`, `livekit::start` or `kvs::start` (`rtc.rs`: str0m,
  a TURN allocation when the ICE servers have a UDP one; `api::wake` only
  for its system's one battery camera). `rtc`, `kvs`, `stun` and `turn`
  live in `camstead_cloudkeys::webrtc` (feature `webrtc`), shared with
  Wyze (ADR 0070); SimpliSafe re-exports them under their old paths.
  Never the alarm: nothing arms, disarms or sounds it. The `qa` feature takes the cloud from
  `CAMSTEAD_QA_SIMPLISAFE_CLOUD`.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake SimpliSafe cloud (`owner@example.com` / `Fake-simplisafe-pass-1` typed on its page, user 424242; systems 5678 "Home" with a SimpliCam and a Video Doorbell Pro on FLV, an Outdoor Camera on LiveKit and a Wireless Indoor Camera on Kinesis, 5679 "Cabin" with an outdoor camera on LiveKit; a TURN relay; no alarm) / through a fresh `qa` hub and headless Chrome (ADR 0068) | `cargo run -p camstead-simplisafe --features fake --example fake_simplisafe -- --port 19400 --turn-port 19401 [--livekit-seconds 600] [--rotate] [--direct]` (the page: `GET /authorize…`, `POST /u/login`; `POST /_fake/motion/{uuid}`, `/_fake/ding/{uuid}`, `/_fake/shutter/{uuid}/{0\|1}`, `/_fake/expire`, `/_fake/revoke`, `/_fake/down`, `/_fake/up`, `/_fake/offline/{uuid}/1`; `GET /_fake/state`) / `cd .. && nix develop .#rust -c docs/qa/2026-10-22-simplisafe-canary/simplisafe_qa.sh <out>` (README there) |

## Traps: SimpliSafe

- **str0m gives the offerer no `MediaAdded` for its own media**: the fake
  LiveKit server offers, and waited for the event to learn its payload
  types, so the hub connected and got nothing. Keep the mids `add_media`
  returns and read each writer's `payload_params()` after the answer.
- **A relayed candidate's `base` is its relayed address**: str0m sends
  from it (`Transmit::source`), so packets from that source go out as
  TURN Send indications, and what a Data indication carries goes in as
  received on that address (`rtc.rs`). TURN drops what a peer sends
  until the hub has a permission for its address: `Relay::send_to` asks
  for one before each new peer.
- **The fake SimpliSafe cloud has no alarm**: no arming, disarming, PIN or
  alarm state (every system stays `OFF`), and it counts any request whose
  path names one (`alarmRequests`, always 0). The privacy shutter's
  setting is the fake's own control.
- **Never decide "the shutter is open" from the shared camera list**: it's
  up to 15 s old (`LIST_FRESH`, the starter's was 5 s), and asking for a
  picture or a live view of a SimpliCam whose shutter the owner just
  closed opens it. The event snapshot asked after a motion event used
  that list, so a shutter closed in the meantime got a picture request.
  Anything that could open it calls `Shared::shutter_open` first: a read
  that started after the call (`cameras_after`; a list is stamped with
  its read's start, not its end). That read refuses when it fails, and a
  wake is followed by another read. One round trip is still open between
  the read and the request: tests that close the shutter wait for the
  requests already under way (the hub test waits for the motion event's
  picture). Tests:
  `cargo test -p camstead-simplisafe --test driver -- never` (the fake's
  `close_shutter_when_woken` covers a change during the wake;
  `shutterOpened` counts a wake of a closed camera too).

## Wyze

Files: `hub/agent-notes/crates.md` "camstead-wyze".

- **Wyze** (ADR 0070, `camstead-wyze`): after SimpliSafe (and in
  `camstead-embed`); no `probe`, added by the `wyze-cloud` preset
  (`signIn` and `makerKey`) or brand. `account_host`: `wyze-<12 hex>` of
  the email's SHA-256. `connect`: a kept login (a camera moved from Phone
  only) as is; else a sign-in kept 15 minutes (by email and a hash of the
  password: the other channels need no key); else Wyze's sign-in with
  `options.makerKey` (`auth::DevKey`: the `apikey` and `keyid` headers,
  the password MD5 three times). When Wyze answers `mfa_options` the
  second step waits in `WyzeFactory::codes` (15 minutes; an authenticator
  app's first, else `sendSmsCode`, else `sendEmailCode`) for
  `makerCode`. The kept login is `wyze1.` (refresh token, user id, the
  hub's phone id); never the password or the key. Cameras of one account
  share a `Shared` (the `Account`, the device list for `list_fresh`, 20 s,
  the event pictures by MAC). The access token is refreshed after 23 h or
  on `2001`; a refused refresh holds the account revoked until a sign-in
  `replace`s it. Wyze's rate headers (`X-RateLimit-Remaining` at 10 or
  less) hold every call until `X-RateLimit-Reset-By` (`Account::hold`,
  `429 rate_limited`). Events: one `get_event_list` poll per account
  (`events::Feeds`, 10 s, every watched camera in one call; the first read
  only marks). **Video:** the shared `SharedSession` over `live::start`:
  `api::signalling` (`get-streams` as Wyze's web viewer, `signature2` an
  HMAC-MD5 keyed by the MD5 of the token and the web app's secret; an
  address encoded twice undone once) and then
  `camstead_cloudkeys::webrtc::kvs::start`, as SimpliSafe's Kinesis
  cameras. A Cam v1 or Pan v4 is refused when added. Pictures: an event's,
  else the list's thumbnail, presigned (no token sent), from Wyze's domains
  and S3 only. The `qa` feature takes the cloud from
  `CAMSTEAD_QA_WYZE_CLOUD`.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake Wyze cloud (`owner@example.com` / `Fake-wyze-pass-1`, the key id `fake-key-id-0001` and API key `not-a-real-wyze-api-key-0000000001`, code `135790` by text to `***89`; a Cam v3 `FAKE0000CAM1`, a Video Doorbell v2 `FAKE0000DB02` whose Kinesis address comes encoded twice, a Battery Cam Pro `FAKE0000BAT3`, a Cam Pan v4 `FAKE0000PAN4` and a plug; the event list, thumbnails, `get-streams` with its signature checked, a Kinesis channel whose str0m master answers `sendrecv`) / through a fresh `qa` hub and headless Chrome (ADR 0070) | `cargo run -p camstead-wyze --features fake --example fake_wyze -- --port 19500 [--mfa sms\|email\|totp\|none] [--no-rotate]` (`POST /_fake/motion/{mac}?person=1`, `/_fake/ding/{mac}`, `/_fake/expire`, `/_fake/revoke`, `/_fake/down`, `/_fake/up`, `/_fake/offline/{mac}/1`, `/_fake/remaining/{n}`; `GET /_fake/state`) / `cd .. && nix develop .#rust -c docs/qa/2026-10-23-wyze-furbo/wyze_qa.sh <out>` (README there) |

## Traps: Wyze

- **`api.wyzecam.com` chains to DigiCert's legacy Global Root CA**, which
  webpki-roots 1.x and NixOS's server bundle no longer have (wyze-api's
  notes, 2026-07): the refresh, the device list and the events fail with
  an unknown issuer under the web's roots alone. `auth::tls_config` adds
  that one root (`src/certs/digicert-global-root-ca.der`, its SHA-256
  checked in a test) for Wyze's client only.
- **Wyze's Kinesis master answers the receive-only offer `a=sendrecv`**,
  which str0m refuses: `kvs::receive_only` reads it as `sendonly` (for
  every maker). The fake answers `sendrecv` on purpose.
- **A cached device list hides a refused token**: `refresh_info` reads
  within `list_fresh`, so a test that expires or revokes the fake's tokens
  sets it short (100–200 ms), or it sees nothing change.
- **`X-RateLimit-Reset-By` writes the zone before the year** (`Fri Oct 23
  12:02:00 GMT 2026`), which chrono's `%Z` can't parse: `auth::wait_of`
  drops the zone and reads it as UTC.

## TUTK: Wyze and Xiaomi at home

Files: `hub/agent-notes/crates.md` "camstead-tutk", "camstead-wyze",
"camstead-xiaomi". ADR 0082.

- **Only the camera's address** (`local::home_address`: private,
  link-local, loopback for fakes), UDP 32761 (`camstead_tutk::LAN_PORT`;
  the `qa` feature's `CAMSTEAD_QA_TUTK_PORT` for the fakes). go2rtc's
  port-10001 lookup through ThroughTek isn't ported; nothing else is sent.
- **Wyze:** `api::Camera::local` (`local::keys_of`: `dtls` 1, `p2p_id`,
  `enr`, a home `ip`; never GW_* or HL_PAN4) decides at the add: `extra`
  `local` and `talk` (a probe at home: the login's two-way flag and a
  G.711 or PCM sound), `capabilities.localVideo` and `talk` from them
  (`info_of`). The keys are never stored: `Video::keys` reads the device
  list (shared ≥ 5 s) on each open and keeps the last in memory. `Video`
  (the frame source's opener) opens at home (`local::open`: `Av::connect`,
  K10000/K10002, the resolution, best effort) and falls back to the cloud's
  `SharedSession` only when `allowed()` (the owner's cloud-video yes);
  `single_stream` at home (a TUTK session per stream). Talk joins the
  stream's own session (`local::Shared::session`) or opens one, 8 kHz in,
  the camera's own format out. The hub: `capabilities.local_video` keeps
  the streams registered whatever the cloud answer (`cameras.rs`:
  `video_allowed`, `start`, `set_cloud_video`).
- **Xiaomi:** `miss_get_vendor`'s vendor 1 with `vendor_params.p2p_id`:
  `miss::Link::tutk` (`camstead_tutk::legacy::Conn`, `Miss`/`client`),
  else CS2 (4); MTP, Agora unsupported.

## Traps: TUTK

- **A wrong ENR never connects, silently:** the auth key (from the ENR and
  MAC) gets no discovery answer, and a wrong PSK's Finished doesn't decrypt
  (dropped, as RFC 6347 says), so both end in a timeout, not a refusal. The
  device list is read again on the next open, which picks up a new ENR.
- **DTLS's client mustn't answer a repeated server Finished**: once
  connected it drops its last flight (`Endpoint`'s `flight.clear()`), or a
  lost-then-repeated Finished ping-pongs between the two forever.
- **Each frame type has its own header size** (`frame::header_size`: 36
  for start, start-alt and extended end; 28 otherwise), and the frame info
  is 40 bytes on the camera's frames, 16 on the hub's sound
  (`frame::audio_out`).
- **The older sessions put the media header after the payload when
  chunked** (`legacy`: `0x0103` and session 25), before it when single
  (`0x0104`).
- **go2rtc's Wyze client starts video with K10002's flags**, not K10010;
  the resolution command's answer isn't required (a doorbell may not
  answer K10056).
- **A pion client on a connected UDP socket fails with "use of WriteTo
  with pre-connected connection"**: the interop tool's client listens on
  an unconnected socket.
- **A dropped `Av` tells the camera nothing**: it only stops its tasks,
  and the camera keeps sending (awake) until its own timeout. Wyze's
  `LocalSource` sends the DTLS close in `Drop` unless talk still holds
  the session (`tests/tutk.rs` checks the fake's open sessions after the
  viewer leaves).
- **Builds touching one crate with `-p` re-resolve features**: run the
  hub's tests and builds with `CARGO_PROFILE_DEV_DEBUG=line-tables-only`
  and `CARGO_INCREMENTAL=0` to keep `hub/target` small (20 GB instead of
  52 GB for the workspace's tests).

QA, from the repo root: `agent-notes/brands.md`, "TUTK at home".

## Vivint

Files: `hub/agent-notes/crates.md` "camstead-vivint".

- **Vivint** (ADR 0072, `camstead-vivint`): ADR 0060's opt-in (the
  `makerCloud` option, checked before anything is sent and in `restore`),
  added as Ring's are (`account_host`: `vivint-<12 hex>`; the `vivint`
  preset is the one `signIn` preset with `makerCloud`). The sign-in is
  OAuth with PKCE on id.vivint.com; when Vivint wants its code the step's
  cookies and verifier wait in `VivintFactory::waiting` (10 minutes, by
  email) for the next request's `makerCode`, and the signed-in account is
  kept 15 minutes for the other channels. The kept login is the refresh
  token alone (`vivint1.`), turned over through `login_updates`. **Video
  is on the LAN**, not cloud video (no `cloudVideo`, no first-view
  question): the camera's own `FeedFrames` over `rtsp.rs`, which opens
  only private, link-local or loopback addresses, the camera's own stream
  (`cda`) first, then the panel's proxy, with the logins `api.rs` read; a
  refused login reads them from Vivint again once. Links read once serve
  while the hub runs, so live video goes on with Vivint's cloud down.
  Events: one PubNub subscription per account (`events::Feeds`, the
  account's `mbc` channel, a secret); the system is read again every
  `recheck` (5 minutes: Vivint's events stop without API calls), which is
  also when a revoked sign-in shows. Snapshots: Vivint's newest thumbnail
  (`ctd`), never `request-camera-thumbnail`. Never the alarm: no arming,
  disarming or sounding call exists, and `siren` refuses.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake Vivint cloud (`owner@example.com` / `Fake-vivint-pass-1`, code `246810`; "Home" (panel 1234) with a doorbell 28 that has its own stream and a camera 29 through the panel, a lock; "Cabin" (5678) with a camera 41; PubNub; the panel's and the doorbell's RTSP servers with logins it turns over; no alarm) / through a fresh `qa` hub and headless Chrome (ADR 0072) | `cargo run -p camstead-vivint --features fake --example fake_vivint -- --port 19600 --panel-port 19601 --camera-port 19602 [--mfa sent\|app\|none] [--hold 20]` (`POST /_fake/motion/{id}?person=1`, `/_fake/ding/{id}`, `/_fake/privacy/{id}/{0\|1}`, `/_fake/thumbnail/{id}`, `/_fake/rotate[?notify=1]`, `/_fake/drop`, `/_fake/expire`, `/_fake/revoke`, `/_fake/down`, `/_fake/up`, `/_fake/offline/{id}/{0\|1}`, `/_fake/mfa/{kind}`; `GET /_fake/state`) / `cd .. && nix develop .#rust -c docs/qa/2026-10-23-vivint-verkada/vivint_qa.sh <out>` (README there) |

## Traps: Vivint

- **The engine's RTSP ingest drops Opus and holds a refused login 30
  minutes**: Vivint's streams carry Opus (`,audio=opus`) and its RTSP
  logins turn over, so Vivint isn't a plain RTSP source: its frame source
  opens RTSP itself with the login of the moment and turns Opus into
  G.711 (`camstead_cloudkeys::sound`).
- **retina has no Opus depacketizer, and its `Depacketizer::push` is
  crate-private**: `rtsp.rs` reads the playing session's raw packets and
  depacketizes video with camstead-media's own (`h264::Depacketizer`,
  `h265::Depacketizer`); an Opus packet is one RTP payload (RFC 7587).
- **A warm RTSP session outlives a login turnover**: the fake's
  `/_fake/rotate` refuses only new connections, as a camera would; drop
  the sessions too (`/_fake/drop`, `FakeVivint::drop_streams`) to see the
  hub read Vivint's new login.

## Verkada

Files: `hub/agent-notes/crates.md` "camstead-verkada".

- **Verkada** (ADR 0073, `camstead-verkada`): ADR 0061's cloud video
  (`capabilities.cloudVideo` `verkada`, asked at the first live view), no
  `makerCloud`; added by the `verkada` preset (`signIn`, driver
  `verkada`) or brand with the organization's id as `username` and the
  API key as `password` (`account_host`: `verkada-<12 hex>` of the
  lowercased id). The key is the kept password itself (no
  `KEEP_AS_PASSWORD`); a key given again for one camera `replace`s the
  organization's `Account` and reaches the others through
  `login_updates`. `connect` finds the key's region by asking each for a
  token (a stand-in `Cloud::At` is one region), keeps the sign-in 15
  minutes for the other channels, and holds a refused key (`LoginHold`).
  **Video:** two `SharedSession`s per camera (main `high_res`, sub
  `low_res`), each `live::start` over `camstead_cloudkeys::hls` with the
  organization's one streaming token; H.264 asked, HEVC when Verkada
  serves none (`Codecs` remembers). Nothing is told to Verkada when a
  stream ends. Events: one `/v2/events` poll per organization
  (`events::Feeds`, 10 s). Snapshots: `thumbnails/latest`, cached 30 s.
  Rate limit: a `429` holds every call of the organization (5 s doubling
  to 60 s); a skipped events read doesn't end the events. No PTZ, talk or
  siren. The `qa` feature takes the API from `CAMSTEAD_QA_VERKADA_CLOUD`.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake Verkada API (organization `1f2e3d4c-0000-4000-8000-00000000fa4e`, key `vkd-fake-api-key-1-0123456789abcdef`; "Lobby" (CD52, HQ, sound, time lapse), "Loading Dock" (CB52-E), "Front Desk" (CD42, Annex); devices two to a page, the streaming token with a limit on live ones, live HLS of 2 s fMP4 segments with an AAC tone, AES-128 and HEVC-only on demand, thumbnails, `/v2/events`; no writes) / through a fresh `qa` hub and headless Chrome (ADR 0073) | `cargo run -p camstead-verkada --features fake --example fake_verkada -- --port 19620` (`POST /_fake/motion/{camera}?objects=person`, `/_fake/expire`, `/_fake/expire_jwt`, `/_fake/revoke`, `/_fake/new_key`, `/_fake/down`, `/_fake/up`, `/_fake/slow/{n}`, `/_fake/offline/{camera}/{0\|1}`, `/_fake/hevc_only/{0\|1}`, `/_fake/encrypt/{0\|1}`, `/_fake/streaming/{0\|1}`; `GET /_fake/state`) / `cd .. && nix develop .#rust -c docs/qa/2026-10-23-vivint-verkada/verkada_qa.sh <out>` (README there) |

## Traps: Verkada

- **Verkada's live HLS is fMP4, not MPEG-TS**, and archived video is
  AES-128: `camstead_cloudkeys::hls` reads both (`fmp4.rs`). Its stream
  answers every error with `500` and a message: "Failed authentication
  step" is a lapsed token (`live::Fetch` reads it as `Expired`), "… m4s
  File" a segment not ready.
- **Verkada limits live streaming tokens per organization**: a stream
  that asks a new one at each refusal runs out (`429`). One token serves
  every stream; a refused one is made again only if it's still the one
  held (`Account::streaming_token(refused)`).
- **A cached camera list hides a revoked key**: `refresh_info` reads
  within `cameras_fresh`, so tests that revoke set it short (100–300 ms).
- **An account's other cameras stayed `auth_failed` a minute after its
  new login** (2026-10-23): the hub's events loop slept 60 s on
  `AuthFailed` without hearing `keep_logins`' retry. It now wakes on the
  retry (`camstead-hub`'s `cameras.rs`).
- **The fake's live edge runs on the wall clock** (`std::time`): its
  tests use real time, never `start_paused`.

## Roborock

Files: `hub/agent-notes/crates.md` "camstead-roborock".

- **Roborock** (ADR 0094, `camstead-roborock`): ADR 0060's opt-in (the
  `makerCloud` option, checked before anything is sent and in `restore`),
  added as Vivint's are (`account_host`: `roborock-<12 hex>`; the
  `roborock` preset is a `signIn` preset with `makerCloud`). The sign-in
  is Roborock's emailed code alone: the form's password field is the
  camera's pattern (digits 1 to 9, `pattern_of`; the app's
  `cloudMakersCodeOnly`). The code's wait is kept 10 minutes and the
  signed-in account 15 for the other channels. Every vacuum of the home
  is a channel (kind `account`); one without a camera is refused at add
  (`get_homesec_connect_status`), and a wrong pattern is sent once, then
  held (`LoginHold`). The kept login is `rr1.` (`cloud::Login`, through
  `KEEP_AS_PASSWORD`). **Video is on the LAN**: the camera's commands go
  through Roborock's MQTT broker (one TLS link per account, "1.0"
  messages sealed with the vacuum's local key), the picture and sound
  over WebRTC with home-network candidates only, no STUN or TURN
  (`live.rs`, steps in its header). Only `rpc::CAMERA_METHODS` are ever
  sent; `Rpc::call` refuses any other, so nothing moves, docks or cleans
  the vacuum. On demand through one `SharedSession` (main and sub one
  preview); `stop_camera_preview` when it ends. No events or snapshots:
  the broker's link is its presence. The broker refusing the kept keys
  (`RpcError::Refused`) is `AuthFailed`; the sign-in again forgets the
  kept sign-in and asks for a new code (the fake's `revoke`). The `qa` feature takes the cloud
  from `CAMSTEAD_QA_ROBOROCK_CLOUD` and its authority from
  `CAMSTEAD_QA_ROBOROCK_CA`.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake Roborock (`owner@example.com`, code `123456`; "Downstairs" (S7 MaxV, pattern `1235`), "Kitchen" (Q7+, no camera), "Upstairs" (S8 MaxV Ultra); the broker over TLS behind its own authority, a test pattern and an Opus tone over WebRTC) / through a fresh `qa` hub and headless Chrome (ADR 0094) | `cargo run -p camstead-roborock --features fake --example fake_roborock -- --port 20040 --broker-port 20041 --ca-out <file>` / `cd .. && nix develop .#rust -c docs/qa/2026-10-23-more-sources/roborock_qa.sh <out>` (README there) |

## Traps: Roborock

- **The vacuum's camera takes one viewer at a time**: a session of the
  hub's own left over (a crash) is stopped before a new one, but the
  Roborock app's is left alone, and the hub's live view fails until the
  app lets go.
- **Main and sub are one preview**: they share a `SharedSession`, so the
  camera isn't `single_stream` (`hub/agent-notes/media.md` "Frame
  sources": a single-stream camera's Standard recordings hold nothing).

## Ivideon

Files: `hub/agent-notes/crates.md` "camstead-ivideon".

- **Ivideon** (ADR 0101, `camstead-ivideon`): ADR 0061's cloud video
  (`capabilities.cloudVideo` `ivideon`, asked at the first live view), no
  `makerCloud`; added by the `ivideon` preset (`signIn`, driver
  `ivideon`) or brand with the account's email and password
  (`account_host`: `ivideon-<12 hex>` of the lowercased email). The
  sign-in is Ivideon's web app's: `web-client`, the password grant,
  `trusted_device`, the hub's device id (a UUID kept in the login, so
  Ivideon sees one device). A refused password is sent once, then held
  30 minutes (`LoginHold`); a sign-in that names a second step (an OTP, a
  code) answers `unsupported`. The kept login is `iv1.` (through
  `KEEP_AS_PASSWORD`); a turned-over refresh token reaches the account's
  other cameras through `login_updates`. Every server's cameras are the
  account's channels, offline with their server. **Video:** one
  `SharedSession` for main and sub (`live::start`): `live_stream` in
  `ws-fmp4` with the token as `access_token`, then the WebSocket's
  `stream-init`s and binary fragments, paced as they're stamped. Nothing
  is told to Ivideon when it ends: the WebSocket closes. Pictures:
  `live_preview`, kept 30 s. No events: presence is the server list,
  read every minute (`events()` ends when the camera goes offline). The
  `qa` feature takes Ivideon's address from `CAMSTEAD_QA_IVIDEON_CLOUD`.

QA, from `hub/`:

| Goal | Command |
|---|---|
| A fake Ivideon (`owner@example.com` / `Fake-ivideon-pass-1`; servers "Shop" (Shop floor with sound, Back room) and "Home" (Porch, offline); `web-client` only; fMP4 over the live-stream WebSocket with an AAC tone) / through a fresh `qa` hub and headless Chrome (ADR 0101) | `cargo run -p camstead-ivideon --features fake --example fake_ivideon -- --port 20350` (`POST /_fake/expire`, `/_fake/revoke`, `/_fake/down`, `/_fake/up`, `/_fake/offline/{server:camera}/{0\|1}`; `GET /_fake/state`) / `cd .. && nix develop .#rust -c docs/qa/2026-10-23-ivideon/ivideon_qa.sh <out>` (README there) |

## Traps: Ivideon

- **A driver preset's `channel` counts from 1**: the hub takes one off
  (`presets.rs`) before the driver sees it, so the app's (and a QA
  script's) `{"preset":"ivideon","channel":1}` is the listing's channel
  0; with `"channel":0` and `1` both land on the first camera and the
  second answers `already_added`.
- **The live stream's address carries Ivideon's key, and its query the
  account's token**: never log a `live_stream` or WebSocket URL; errors
  go through `auth::without_url` and `live`'s own WebSocket wording.
- **The fake sends one init with both tracks**; Ivideon may send one per
  track. `live::merge` reads them together but leaves out a second track
  with an id already seen, so a real per-track audio init that reuses
  id 1 would play without sound (not yet seen: no real stream read).

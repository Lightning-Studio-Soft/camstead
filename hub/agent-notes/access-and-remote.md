# Access, remote access, push and the account
Read before working on roles and scopes, pairing, remote access and the rendezvous, the relay allowance, push and doorbell rings, the Camstead account, claims, backups or alert history.

## Roles and scopes

- **Roles and scopes** (ADR 0009, `src/access.rs`): every request's `Authed`
  carries a `Grant` (role; cameras in scope, groups resolved; a guest's state
  at the injected clock). Handlers start with one check: `auth.owner()`,
  `manages()` (owner, admin), `controls()` (+ member), `camera(id)` (`404`
  out of scope, `403 outside_hours`) or `controls_camera(id)`; lists use
  `events_in`/`clips_in` so pages stay full. WebSockets and the remote
  channel filter each update through a `LiveGrant` (re-read only after
  `access_changed()`), pushes go through `Grant::sees`, and
  `enforce_access()` closes live sessions a grant no longer covers. Guests'
  hours and end dates are checked every 30 s (`check_guests`) and on each
  request (a guest past `until` is removed and gets `401`).
  - **Live view and history** (ADR 0042): the grant carries `Permissions`
    (`effective_permissions`: both for owners and admins; stored as
    `permissions_json`, NULL for both). Video, the picture now, PTZ and
    presets, talk and manual recording check `auth.live(id)`; events,
    clips, the card, the timeline and segments, cloud clips and exports
    `auth.history(id)` (and `listed()`/`find_event`/`find_clip` through
    `may_look_back`). `ws_view` drops history messages without history and
    rings without live; pushes use `Grant::alerted` (cloud alerts
    `looks_back`); `enforce_access` keeps only sessions a grant `watches`.
    `Device.watching` comes from `AppState::live`.
  - **Per camera** (ADR 0046): `Grant` also carries `CameraPermissions`
    (`effective_camera_permissions`: none for owners and admins), and
    `permissions_on(camera)` is the camera's own, else the default; every
    check above (`watches`, `looks_back`, `auth.live`/`history`,
    `find_event`/`find_clip`, `ws_view`) asks it. `listed()` lists the
    cameras in scope it `looks_back` at (all of the store's when the scope
    is everything and `history_everywhere` is false). Stored in
    `permissions_json` as `{"live","history","cameras":{…}}`
    (`StoredPermissions`); `people.rs::checked_camera_permissions` drops
    entries equal to the default or outside the scope, and
    `drop_from_scopes` drops a removed camera's.

## Pairing and security

- **Pairing away from home** (`remote.rs::pair_remote`): a `connect` from
  `"pair"`, signed with the new key; the proof is HMAC-SHA256 keyed with the
  stored code hash (= SHA-256 of the code), checked against every
  unexpired code; 10 attempts a minute. Vector:
  `contracts/fixtures/signaling/pair.json`.
- **Security:** device tokens and pairing codes are stored as SHA-256; the
  TLS cert fingerprint is pinned by the app; the dev page binds loopback only.
- **Access requests** (ADR 0107, `src/pair_requests.rs`): a console code
  (`CodeGrant.role` NULL) on a hub with devices never pairs:
  `people::pair` and `remote::pair_remote` peek the code
  (`Store::peek_pairing_code`) and, with `requests`, start a request
  (`Store::insert_pair_request`: one transaction for the code's count,
  `pairing_codes.requests`, the replaced request and the 5-pending cap);
  `new_device` refuses `role: None` with devices too, so no path makes a
  console-code member. The phone's own token hash is the device's once
  `approve_pair_request` (the request closed and the device inserted in
  one transaction) runs. Long polls wait on `AccessState::pair_requests`
  (a `watch` bumped by every change, and the request's expiry);
  `check_guests` ends with `pair_requests::tend` (expire, prune).
  `pairStatus` through the rendezvous is verified with the request's key
  (`PAIR_STATUS_SEEN` refuses a reused session). An owner code
  (`camstead-hub pair --owner`, `role: owner`) goes through
  `Store::rejoin_owner`. Tests: `tests/pair_requests.rs`; the push notice
  and a rejoin beside a request: `tests/homes.rs`. Tests pair their second
  device with `api::next_pairing_code` (a member's invite).

## Remote access

- **Remote access** (`--cloud-url`): the hub keeps a WebSocket to the
  rendezvous (`/v1/hub?role=hub`), answers the challenge with its Ed25519
  key, accepts `connect` only if the envelope verifies with a paired
  device's key and is < 60 s old, and answers with a signed envelope. The
  media worker opens a remote session whose `api` data channel carries hub
  API requests (`contracts/signaling.md`); responses are split into ~48 KiB
  parts and queued until SCTP has room. `GET /v1/ws` over the channel
  streams live updates as `{"ws": …}` frames. STUN (default Cloudflare +
  Google) gives server-reflexive candidates, refreshed every 5 min.
  Verified 2026-10-04 with `remote_probe`: answer in ~10 ms, channel open in
  ~0.1 s, 167 KB snapshot in 5 parts.

## Camstead cloud by default

- **Camstead cloud by default** (ADR 0014, `src/cloud.rs`): the helper is a
  live setting, `GET/PUT /v1/hub/cloud` (owner): `camstead` (what
  `--hosted-cloud-url` points to, `https://api.mycamstead.com` by default),
  `custom` or `off`. A fresh hub is home only until its owner chooses (the app
  asks right after pairing). `--cloud-url`, `--no-cloud` and the add-on
  option lock it. The rendezvous loop, STUN (`MediaEngine::set_stun_servers`)
  and push (`PushClient::following`) follow `Cloud::subscribe`. Each connect
  asks `GET <helper>/v1/helper` for the rendezvous URL (hosted, the WebSocket
  API is its own endpoint), falling back to `<helper>/v1/hub`.

## Away access without our cloud

- **Away access without our cloud** (ADR 0013, `src/reach.rs`): the hub
  reports `lanAddresses`, `vpnAddresses` (tailscale*/wg*/zt* interfaces,
  100.64.0.0/10, `--advertise`) and `helperUrl` (= `--cloud-url`) in
  `GET /v1/hub`, and VPN addresses as `x=` in pairing links. Interfaces are
  re-read every 30 s; new ones get a WebRTC socket. `GET /v1/ice` hands each
  device STUN and, with `--turn`/`--turn-secret`, coturn REST credentials
  (`<expiry>:<deviceId>`, HMAC-SHA1, 7 days).

## Free relay allowance

- **Free relay allowance** (ADR 0015, `src/relay.rs`, `contracts/relay.md`):
  with a helper set and no `--turn`, `GET /v1/ice` (and an `ice` request
  through the rendezvous) adds the helper's TURN credentials for the device
  (`POST <helper>/v1/relay/ice`, signed like the push relay), kept per
  device until 1 h before `expiresAt`. A `404` (self-hosted helper) is
  remembered for an hour; a failure falls back to the hub's own servers and
  the last status, and the helper isn't asked again for a minute. The engine
  marks a remote session relayed while its DTLS goes to one of the offer's
  `typ relay` candidates (`MediaEngine::remote_relayed`). Tunnelled requests
  carry `TunnelSession`; through a relayed one, live view and clip, event
  clip and SD recording videos answer `409 relay_limit` while the status
  `blocks_video()`. The video rule asks the helper again when it last
  answered more than `--relay-status-secs` ago (env
  `CAMSTEAD_RELAY_STATUS_SECS`, 300; shorten it for QA), or 60 s
  (`BLOCKED_STATUS_TTL`) while the status blocks video, so a purchase
  brings video back within a minute (contracts/purchases.md). A hub with
  its own TURN never uses Camstead's relay.

## Push

- **Push** (Away mode): for each device with a push registration,
  X25519 + HKDF-SHA256 + ChaCha20-Poly1305 to the device's key. FCM: signed
  POST to the helper's `/v1/relay/push` (needs `--cloud-url`);
  `invalid_token` drops the registration. UnifiedPush: the hub itself POSTs
  RFC 8291 Web Push (`src/webpush.rs`, checked against the RFC's example) to
  the distributor's endpoint (https, or http on a private network); 404/410
  drop the registration.

- **Who an event alerts** is decided once (`src/alerting.rs`,
  `Alerting::decide`, ADR 0019 2026-12-13) and kept by event id: the live
  update's `notify` (`LiveGrant::view`), the pushes (`push::Audience::Told`)
  and the mail ask `told`, so they can't disagree. The rules are pure, in
  `camstead_core::notify`: switches and defaults (`switch`, `default_on`),
  snoozes, older apps' lists (`answer`, `replace`), `Moments` and
  `AlertCooldown` (a spell per listener, camera and kind). Never key a
  cooldown by camera alone: one phone's settings would silence another.

- **What Cloud AI describes** (ADR 0123; `src/cloud_ai.rs`,
  `contracts/ai.md`): the camera manager hands each moment (a ring, cry or
  sound: one event) to `Alerting::describe` before its pushes.
  `camstead_core::notify::Scenes` decides, pure and in memory: first kinds
  (ring, person, pet, cry) each time but not twice in 30 s; busy kinds
  (vehicle, motion, sound) after 2 calm minutes, or 15 since the last
  description. One request a moment, by its most telling event
  (`telling`, not the alerts' `moment_rank`: a pet before a car); `also`
  names up to 4 others, `skipped` counts what no request covered. Every
  event of the moment finds the caption (`caption_within`), so it doesn't
  matter which one alerts. A ring waits `RING_HOLD` for the person who
  rang; it alerted already. A request that fails gives its events back to
  `skipped`. The owner's choice is `cameras.ai_describe`.
  - `camstead-core/tests/scenes.rs` replays four invented hours of a
    doorbell facing a street (`tests/data/street_doorbell.txt`).

## Doorbell rings

- **Doorbell rings** (ADR 0023): a started `visitor` event goes through
  `RingGate` (`camstead_core::ring`, in `cameras.rs`) before the notifier:
  one ring per camera every 30 s, counted from the last ring. A ring sends
  a `ring` WebSocket message (each device's view applies its notification
  settings in `LiveGrant::view`, read from the store) and reaches the
  notifier, which pushes rings to the devices that have them on in this mode; presses held
  back are only events. `PushClient::send` uses `notify::ring` for a
  visitor: muted drops it, quiet hours send it with `"quiet": true`.

From `hub/`:

| Goal | Command |
|---|---|
| Press a doorbell (a ring, ADR 0023) | `curl -X POST 'http://127.0.0.1:8181/dev/cameras/<id>/simulate/visitor?seconds=1'` (a JPEG body stands in for the snapshot) |

## The Camstead account

- **The Camstead account** (`contracts/homes.md`, ADR 0014 §4, ADR 0028;
  `src/account.rs`): every account feature talks to the hub's Camstead
  cloud (`Cloud::hosted`, `--hosted-cloud-url`) whatever its away-access
  choice, through `Homes::call` (signed like a push); only `--no-cloud`
  turns them off. Linking pins the cloud's issuer and Ed25519 token keys in
  `meta` (`account_link`); a daily `PUT /v1/homes/link` (and one when the
  name or addresses change) refreshes them, and a `404` forgets the link.
  `POST /v1/rejoin` checks the home network first (the TCP peer from
  `ConnectInfo`: the servers use `into_make_service_with_connect_info`; a
  request without one, through the tunnel, from a VPN or loopback is
  `not_home`; home is `net::is_home`: the /24s of `Interfaces::lan`, and
  `lan_ranges`, the wider networks their adapters' masks say), then the
  token by hand (aws-lc-rs Ed25519, no JWT crate), then `used_tokens` (a
  `jti` works once; pruned hourly once expired). The
  new owner and the demotion are one transaction (`Store::rejoin_owner`);
  the notice goes through `AppState::notices` (a `PushClient` with no
  pictures or history).
- **Everyone else** (ADR 0126): `devices.account_id` is whose phone it is,
  given by the phone (`PUT /v1/me/account`, a member ticket the cloud reads).
  A rejoin token from such an account copies that phone's role, scope, guest
  hours and permissions (`Store::device_of_account`: the one seen last), and
  an owner's comes back as admin: only the linked account makes an owner. The
  daily `PUT /v1/homes/link` sends every account (`members`) and the cloud
  forgets the rest, so `Homes::members` is held around both calls: a list read
  before an account came would have it forgotten. Tests: `tests/homes.rs`.

## Claims

- **Claims** (`src/claims.rs`): `POST /v1/cameras` passes a check to
  `CameraManager::add_with`, run after the driver connected and before the
  camera is stored; an error closes the driver. A take-over needs
  `DriverInfo::factory_login`, which drivers set only for the login they
  were given (Reolink: `admin` with an empty password; external drivers:
  `factoryLogin`, believed only with an empty password).

## Backups

- **Backups** (`src/backup.rs`): the configuration is `Store::export_tables(CONFIG_TABLES)`
  (minus the `backup_*` meta) plus the identity files, sealed with the key
  the phone gave. A restore stages `restore.json` (0600, with the restoring
  phone as owner and the key), answers, then `Restart::request`: `main`
  shuts the server down and re-execs itself; `start` calls
  `backup::apply_staged` before reading the identity (one transaction for
  the tables, then the identity files). The hub inside the app can't
  restart (`HubOptions::can_restart`), so it refuses restores.

## Alert history

- **Alert history** (`src/history.rs`): `AwayAlerts`' `PushClient` records
  each alert it sends (`with_history`): sealed with the history key (meta
  `history_key`, in backups) and uploaded in the background when linked;
  `403` pauses uploads for an hour.

## Commands: accounts, remote access and push

From `hub/`:

| Goal | Command |
|---|---|
| Accounts, rejoin, claims, backups, history against a local cloud | `cd ../cloud && make local` (:8787), then `cargo run -p camstead-hub -- --hosted-cloud-url http://<lan-ip>:8787 --cloud-url http://<lan-ip>:8787 run`; a phone on the emulator rejoins through the host's LAN address (the hub sees it as that address: home). `--home-network <cidr>` (`CAMSTEAD_HOME_NETWORKS`) adds ranges that count as home; never add one a reverse proxy or tunnel reaches the hub from. A claimable test camera: the sample driver (`--driver target/debug/examples/sample`, serial `SAMPLE-<host>`, `SAMPLE_FACTORY=1` for a reset camera) |
| Remote access end to end | run a helper on :8787 (`cd ../cloud && make local`), run the hub with `--cloud-url http://127.0.0.1:8787`, then `cargo run -p camstead-hub --example remote_probe -- "$(make -s pair | grep -o 'camstead://[^ ]*')" http://127.0.0.1:8787` (pairs a device, connects via the rendezvous, calls 4 API routes over the data channel). `make pair` works only on a hub with no device yet; with an owner, give an invite (`POST /v1/pairing-codes` with the owner's token, ADR 0107) |
| Access requests end to end (an emulator, a hub of its own on 18643/18655, the owner answering with curl) | from `app/`: `../docs/qa/2026-10-26-pair-requests/pair_request_qa.sh <device> <out>` |
| Synthetic encrypted push | `cargo run -p camstead-hub --example push_probe -- <isolated-QA-data-dir> [relay URL]` (only permits devices named `Push QA`; never use normal hub data; without a relay only UnifiedPush devices get it) |
| Rendezvous without DynamoDB (QA, keys in memory) | `cd ../cloud && cargo run -p camstead-rendezvous --features local --example memory_rendezvous -- 127.0.0.1:8787` |

## Traps: who sees what

- **Anything that changes who sees what must call `access_changed()`.**
  Sockets keep their `Grant` until then (so filtering costs no database
  read). Changing a role, a scope, a group, a camera or a device without it
  leaves open WebSockets on the old view; `enforce_access()` is the
  matching step for live sessions.
- **A new field on `Device`, `InviteRequest` or the patch must leave out
  its default** (`skip_serializing_if`), or every older hub fixture fails
  its round trip in Rust and Dart, and older apps see a change
  (`permissions` is left out when both are on).

## Traps: the account, backups and the store

- **`POST /v1/rejoin` needs the peer's address** (2026-10-12). A server
  started with `into_make_service()` (or a test's `oneshot`) carries no
  `ConnectInfo`, and every rejoin is `403 not_home`. Serve with
  `into_make_service_with_connect_info::<SocketAddr>()`; tests add
  `ConnectInfo` as a request extension (`tests/homes.rs`).
- **SQLite's `foreign_keys` can't change inside a transaction.**
  `Store::import_tables` turns it off before the restore's transaction,
  checks `pragma_foreign_key_check` for the restored tables itself, and
  turns it back on whatever happened.
- **Sealing a value in SQLite doesn't erase the old one** (2026-10-17,
  ADR 0044). The plain value stays in the WAL until a checkpoint, and in
  free pages until a `VACUUM` (a big deleted row's overflow pages kept a
  webhook secret in `tests_sealed.rs` with `secure_delete` alone). The
  store checkpoints and vacuums after sealing, with `temp_store = MEMORY`:
  phones have no `/tmp` for VACUUM's copy. A crash in between is redone
  at the next open (`store_scrub_pending`).

## Traps: remote access and the emulator

- **An emulator reaches a hub on its host from loopback or from the
  machine's own address.** Through `10.0.2.2` the hub sees `127.0.0.1`,
  which is never home (a reverse proxy or tunnel on the hub's machine
  would come from there too); through the LAN address (the pairing link's
  `a=`) it sees that address, which is on the hub's /24: home. QA uses
  the LAN address, not `--home-network 127.0.0.1`.
- **A WebRTC probe on the host can't reach a hub in the emulator at
  127.0.0.1**: inside the emulator that's the phone itself. `remote_probe`
  takes `PROBE_IP` (the host's LAN address) for its candidate; the
  emulator reaches that through its NAT.
- **A failed remote body read must not become a 200 with zero bytes.** The
  old 8 MiB tunnel limit discarded errors with `unwrap_or_default`. It now
  permits 64 MiB event clips and returns an explicit 502 if collection fails.

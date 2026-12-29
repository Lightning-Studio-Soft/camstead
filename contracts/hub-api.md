# Hub API v1

The API the Camstead app uses to talk to a hub on the home network. The same
requests travel over the remote channel (see `signaling.md`) when away from
home. JSON bodies, `camelCase` fields, UTF-8. Times are RFC 3339 UTC strings
(`2026-10-04T20:15:12.345Z`). IDs are UUIDv7 strings unless noted.

Every payload type below has a fixture in `fixtures/hub/` listed in
`fixtures/hub/manifest.json`; Rust (`camstead-core`) and Dart (`app`) tests
round-trip all of them.

## Transport and security

- **HTTPS** on port `8443` (configurable). The hub generates a self-signed
  certificate on first run. The app **pins the certificate's SHA-256
  fingerprint** it got from the pairing QR and rejects any other certificate.
  Hostname verification is skipped (LAN IPs change); the pin is the identity.
- **Auth:** `Authorization: Bearer <deviceToken>` on every route except
  `GET /v1/hub` and `POST /v1/pair`. Tokens are 32 random bytes, base64url,
  stored hashed (SHA-256) on the hub.
- **Errors:** non-2xx responses carry `{"error":{"code":"<snake_case>","message":"<english, for logs>"}}`.
  Codes the app must handle: `unauthorized` (401: token unknown or device
  removed → unpair), `forbidden` (403: the role can't do this),
  `outside_hours` (403: a guest outside their set hours), `not_found` (404,
  also for cameras outside the device's scope),
  `invalid_request` (400), `pairing_code_invalid` (400), `camera_offline`
  (409), `camera_auth_failed` (409: wrong camera password), `unsupported`
  (409: capability missing), `privacy` (409: the camera is in privacy mode),
  `rate_limited` (429; also a camera that locked out the hub's address
  after wrong passwords, Hikvision's 30-minute lock: try again later),
  `busy` (429 on `GET /v1/events/search`, 2026-12-10: the hub is running
  as many searches as it can; try again in a moment. 409 elsewhere, below),
  `relay_limit` (409: the free relay allowance is used
  up; see `/v1/ice`), `already_added` (409), `choose_channel` (409: the
  address is an NVR or Home Hub; `error.device` lists its cameras, see
  `POST /v1/cameras`), `ftp_in_use` (409: Camstead's cloud recording uses
  the camera's FTP), `codec_unsupported` (409: the phone can't decode any
  stream the camera sends, e.g. H.265 only and an offer without H.265;
  ADR 0049, `fixtures/hub/error_codec_unsupported.json`), `no_stream`
  (409: adding with a brand preset, the camera has no stream at the
  preset's paths; ADR 0052, `fixtures/hub/error_no_stream.json`),
  `certificate_changed` (409: an RTSPS camera shows another TLS
  certificate than the one the hub pinned; its video waits for the
  owner's `POST /v1/cameras/{id}/certificate`; ADR 0055,
  `fixtures/hub/error_certificate_changed.json`), `certificate_unchanged`
  (409: nothing to accept), `internal` (500).
- Cameras whose keys come from the maker's cloud (ADR 0060):
  `maker_cloud_off` (409: added without the owner's opt-in, `makerCloud`;
  nothing was sent), `maker_cloud_down` (409: the maker's servers didn't
  answer), `maker_code_needed` (409: the maker sent a code; `error.details.sentTo`
  says where, masked by the maker; add again with `makerCode`;
  `fixtures/hub/error_maker_code_needed.json`), `maker_captcha` (409: the
  maker wants a captcha, which the app can't show), `not_in_account` (409:
  the account has no camera at that address).
- Cameras whose video comes through the maker's cloud (ADR 0061, Ring):
  the same `maker_code_needed` (Ring's sign-in), `maker_code_wrong` (409:
  the maker refused the code; ask for it again;
  `fixtures/hub/error_maker_code_wrong.json`), `maker_cloud_down`, and
  `cloud_video_off` (409: live view or a recording of a camera whose
  video the owner hasn't let come through the maker's cloud;
  `fixtures/hub/error_cloud_video_off.json`).
- Google Nest (ADR 0064): `maker_consent_needed` (409: the owner allows
  the hub on Google's own consent page, `error.details.url`, in the
  phone's browser, then sends the address it ended on as `oauth.code`;
  `fixtures/hub/error_maker_consent_needed.json`), `maker_code_wrong` (409:
  Google refused that address's code, or it was another consent's; open
  the page again), `camera_auth_failed` (Google refused the OAuth client's
  id or secret), and Ring's `maker_cloud_down` and `cloud_video_off`.
- SimpliSafe (ADR 0068): the same `maker_consent_needed`, with
  SimpliSafe's own sign-in page in `details.url`
  (`fixtures/hub/error_maker_consent_needed_simplisafe.json`), opened on a
  computer; `maker_code_wrong` (SimpliSafe refused the code, or the page
  is gone: sign in again), `400` (the page signed in to another account
  than the email given).
- HomeKit cameras (ADR 0062): `already_paired` (409: the accessory has a
  controller already, Apple Home; remove it there, or reset it, first;
  `fixtures/hub/error_already_paired.json`); a wrong setup code is
  `camera_auth_failed`, the camera's own pause after wrong codes
  `rate_limited`.
- Camstead accounts (`homes.md` §7): `claimed` (409: another home claims
  the camera; `error.claim.ask` lets the person ask to join), `not_reset`
  (409: a take-over without a factory reset), `not_home` (403: rejoining
  works only from the home network), `rejoin_refused` (401: the rejoin
  token didn't check out; not an unpairing), `not_linked` (409),
  `invalid_ticket` (400), `cloud_unreachable` (502), `locked` (409:
  `--no-cloud`), `backup_off` (409), `not_fresh` (409: restoring onto a hub
  with cameras), `bad_backup` (400).
- Access requests (ADR 0107): `approval_needed` (403: a console code on a
  hub that has an owner, from an app that can't ask;
  `fixtures/hub/error_approval_needed.json`), `request_closed` (409: the
  request was answered, cancelled or expired).
- `error.device` is present only with `choose_channel`, `error.claim` only
  with `claimed` (`fixtures/hub/error_claimed.json`).

## Pairing

The hub shows a pairing link, as a QR code in its console or web page. An
owner or admin can also create one from the app to invite someone
(`POST /v1/invites`, with a role and a scope):

```
camstead://pair?v=1&h=<hubId>&n=<urlencoded hub name>&a=<host:port>[,<host:port>…][&x=<host:port>[,…]]&fp=<cert sha256, base64url>&c=<pairing code, base64url 32 bytes>&k=<hub publicKey>[&r=<urlencoded helper URL>]
```

- `a` lists every LAN address the hub listens on, `x` its addresses on the
  owner's VPN (left out when there are none; IPv6 brackets percent-encoded).
  The app tries them all at once, a VPN answer waiting 1 s for a LAN one,
  and keeps the one that answers with the pinned certificate.
- `k` is the hub's Ed25519 identity key (`Hub.publicKey`). `r` is its
  helper (`Hub.helperUrl`), present while away access is on.
- **Away from home:** when no address answers and the link has `k` and
  `r`, the app pairs through the rendezvous instead (`signaling.md`,
  "Pairing away from home"). The code never passes through the
  rendezvous in the clear.
- **Codes:**
  - Console codes (the first-run QR, `camstead-hub pair`, the hub inside
    the app's link) expire after 10 minutes. On a fresh hub the first
    device becomes the owner. Once it has one, a console code asks for
    access (ADR 0107, "Access requests" below): it starts up to 5
    requests and isn't used up.
  - `camstead-hub pair --owner` makes an owner code: shell access counts
    as owner, so the device that uses it becomes the owner and the old
    owner an admin (as in a rejoin). Single use.
  - Invites last as long as asked (`expiresInMinutes`) and give their role,
    scope and guest access. Single use.

### `POST /v1/pair` (no auth)

Request `PairRequest`:
```json
{ "code": "base64url", "deviceName": "Pixel 9", "platform": "android", "publicKey": "base64url" }
```
`platform`: `android` | `ios` | `web` | `desktop`. `publicKey` is the device's
Ed25519 public key (32 bytes, base64url). The hub uses it to verify signed
messages that arrive through the rendezvous when the phone is away (see
`signaling.md`).

Response `200 PairResponse`:
```json
{
  "deviceId": "0192…",
  "token": "base64url-32-bytes",
  "role": "owner",
  "hub": { …Hub… }
}
```
`role` is `owner` for the first device, else what the code gives (see
"People").

An app that can wait for approval (ADR 0107) also sends `"requests": 1`
and `tokenHash`, the lowercase hex SHA-256 of a token it made itself (32
random bytes, base64url, like a device token; `fixtures/hub/pair_request_asking.json`):
```json
{ "code": "…", "deviceName": "Pixel 9", "platform": "android", "publicKey": "base64url",
  "requests": 1, "tokenHash": "63df…6b" }
```
- With an invite, an owner code, or on a fresh hub: `200 PairResponse`
  as above (the hub's own token; `tokenHash` is unused).
- With a console code on a hub that has an owner: `202 PairRequested`
  (`fixtures/hub/pair_requested.json`); the token the phone made becomes
  its device token once an owner or admin approves:
  ```json
  { "requestId": "0192…", "expiresAt": "2026-10-27T10:00:00.000Z", "hub": { …Hub… } }
  ```
  `publicKey` and `tokenHash` are required then (`400`). `429
  rate_limited` when 5 requests are pending already;
  `pairing_code_invalid` when the code has started 5.
- The same console code from an app without `requests`: `403
  approval_needed` (`fixtures/hub/error_approval_needed.json`); nobody is
  paired and the code stays.

### Access requests (ADR 0107)

A phone that scanned a console code of a hub that has an owner waits for
an owner or admin. Pending 24 h; answered, cancelled and expired ones stay
readable a day, then go. At most 5 pending per hub; one per device key
(asking again replaces the request, and owners and admins hear the old one
`cancelled`). Never in a backup.

#### `GET /v1/pair/requests/{id}?wait=25` (the asking phone) → `PairRequestStatus`
`Authorization: Bearer <the token it made>`. Held up to `wait` seconds
(0–25) while pending, answered as soon as it changes:
```json
{ "state": "pending" }
{ "state": "approved", "role": "viewer", "deviceId": "0192…" }
{ "state": "denied" }
{ "state": "expired" }
```
(`fixtures/hub/pair_request_status*.json`). Approved: the token is now
this phone's device token, with that role. `404` for another token, an
unknown request, or one forgotten a day after it closed.

#### `DELETE /v1/pair/requests/{id}` (the asking phone) → `204`
It gives up; the request is gone.

#### `GET /v1/pair/requests` (owner, admin) → `PairRequestList`
Pending requests, oldest first (`fixtures/hub/pair_request_list.json`):
```json
{ "requests": [ { "id": "0192…", "deviceName": "Pixel 9", "platform": "android",
  "requestedAt": "…", "expiresAt": "…", "away": true } ] }
```
`away` (left out when false): asked through the rendezvous.

#### `POST /v1/pair/requests/{id}/approve` (owner, admin) `InviteRequest` → `201 Device`
What an invite would give, checked the same way (`can_grant`: admins give
member, viewer and guest; known groups and cameras; guests' end date;
`permissions`, `cameraPermissions`). `expiresInMinutes` is unused. The new
device has the request's `publicKey` and token. `404` unknown, `409
request_closed` when it was answered, cancelled or expired. Activity log:
`pairApproved` (the role, the new device as the subject), then `paired`.

#### `POST /v1/pair/requests/{id}/deny` (owner, admin) → `204`
`409 request_closed` as above. Activity log: `pairDenied`.

Owners and admins hear of requests on the WebSocket (`pairRequest`,
`pairRequestClosed`) and by a push notice (`push.md` → Notices). Away from
home the phone asks and waits through the rendezvous (`signaling.md`).

### `POST /v1/rejoin` (no auth) `RejoinRequest` → `PairResponse`
A phone signed in to the Camstead account the hub is linked to rejoins as
**owner** after a reinstall or on a new phone; one signed in to another
person's account (`GET /v1/me/account`) as what that person's phone is. Both
with a short-lived token from the cloud
(`homes.md` §2; `fixtures/hub/rejoin_request.json`):
```json
{ "token": "<rejoin JWT>", "deviceName": "Pixel 9", "platform": "android", "publicKey": "base64url" }
```
- Only from the home network: over HTTPS, from an IPv4 address on the
  network the hub is on (`homes.md` §2) or in a `--home-network` range; never
  through a remote session or from a VPN address (`403 not_home`).
- 10 tries a minute (`429`); `409 not_linked`; `401 rejoin_refused` when
  the token doesn't check out against the keys the hub pinned at linking
  (signature, issuer, this hub, an account it knows, its lifetime, this
  phone's `publicKey`), or was used before.
- With the linked account, whoever was owner becomes an admin. Activity log:
  `rejoined` (detail the role) and `roleChanged`; every other owner and
  admin with push gets a notice (`push.md` → Notices).

### `GET /v1/me/account` (any paired phone) → `MyAccount`
### `PUT /v1/me/account` (any paired phone) `{ "ticket": "…" }` → `MyAccount`
Whose phone this is (`homes.md` §1a, ADR 0126), so the person can come back
on a new one with `POST /v1/rejoin`:
```json
{ "linked": true, "accountId": "01kb2m4d8e0f1g2h3j4k5m6n7p" }
```
(`fixtures/hub/my_account.json`, `my_account_none.json`,
`my_account_request.json`). `linked`: the hub has an owner account; without
one it takes nobody's (`409 not_linked`). `accountId`: the account this phone
gave; left out when none. Only the phone itself reads or sets it; the
People list doesn't show it. The app sends a ticket when `linked` and the id
isn't its own account's.

## Hub

### `GET /v1/hub` (no auth) → `Hub`
```json
{
  "id": "0192…",
  "name": "Home",
  "version": "0.1.0",
  "time": "2026-10-04T20:15:12.345Z",
  "cameraCount": 1,
  "mode": "home",
  "publicKey": "base64url",
  "lanAddresses": ["192.168.1.76:8443"],
  "vpnAddresses": ["100.101.102.103:8443", "hub.tail1234.ts.net:8443"],
  "helperUrl": "https://helper.example.net"
}
```
`publicKey` is the hub's Ed25519 identity key (32 bytes, base64url). The app
stores it at pairing and checks it on every remote session.

How to reach the hub (ADR 0013), refreshed whenever the app reads this:

- `lanAddresses`: `host:port` on the home network.
- `vpnAddresses`: on the owner's VPN (Tailscale, WireGuard, ZeroTier
  interfaces, 100.64.0.0/10, and `--advertise`); they work away from home.
  The app counts a connection through them as away for presence.
- `helperUrl` (absent when none): the rendezvous and push relay the hub uses
  (`GET /v1/hub/cloud`), Camstead's or the owner's own. The app uses it for remote
  sessions instead of its built-in default.

### `GET /v1/hub/cloud` (owner) → `CloudSettings`
### `PUT /v1/hub/cloud` (owner) `CloudRequest` → `CloudSettings`

How the hub is reached away from home (ADR 0014). A fresh hub is home only
until its owner chooses. The app asks right after an owner pairs ("Away
from home", Camstead cloud preselected) and in Settings → Hub.

```json
{ "mode": "camstead", "url": "https://api.mycamstead.com", "chosen": true, "locked": false, "status": "online" }
```
- `mode` is one of:
  - `camstead`: Camstead's hosted helpers;
  - `custom`: the owner's own helper, `url`;
  - `off`: home network and VPN only.
- `status`: `off` | `connecting` | `online` (the rendezvous answered
  `ready`).
- `locked`: set on the hub (`--cloud-url`, `--no-cloud`, add-on
  `cloud_url`). A PUT then answers `409 locked`.
- Request: `{ "mode": "custom", "url": "https://helper.example.net" }`
  (`url` only for `custom`: `http(s)://host[:port]`, else `400`).
- The change takes effect at once: the rendezvous reconnects or
  disconnects, and STUN and push follow. It's recorded in the activity log
  (`cloudChanged`, detail = mode).

### `GET /v1/hub/account` (owner) → `AccountLink`
### `PUT /v1/hub/account` (owner) `{ "ticket": "…" }` → `AccountLink`
### `DELETE /v1/hub/account` (owner) → `204`

The Camstead account the hub is linked to (`homes.md` §1; ADR 0014 §4),
so its owner can rejoin from home after a reinstall (`POST /v1/rejoin`):
```json
{ "linked": true, "email": "o***@example.com", "linkedAt": "…", "available": true }
```
(`fixtures/hub/account_link.json`, `account_link_none.json`).
- `PUT` takes a link ticket the app got from Camstead cloud
  (`fixtures/hub/link_account_request.json`). The hub links through its
  Camstead cloud (`--hosted-cloud-url`) whatever the away-access choice,
  sending its public key, name, certificate fingerprint and home-network
  addresses (what a new phone needs to find and pin it at home), and pins
  the cloud's issuer and token keys from the answer. `400 invalid_ticket`,
  `409 locked` (`--no-cloud`: `available` is false), `502
  cloud_unreachable`. Then it claims its cameras (`POST /v1/cameras`).
  Activity log: `accountLinked`.
- `DELETE` forgets the link and its keys at once; the cloud is told when
  it answers. Activity log: `accountUnlinked`.
- Once a day (and when its name or addresses change) the hub sends them
  again and takes the cloud's current keys; when the account unlinked it,
  the hub forgets the link (`accountUnlinked` by "Camstead account").

### `GET /v1/hub/backup` (owner) → `BackupSettings`
### `PUT /v1/hub/backup` (owner) `{ "enabled": true, "key": "…" }` → `BackupSettings`
### `POST /v1/hub/backup/now` (owner) → `BackupSettings`
### `POST /v1/hub/restore` (owner) `RestoreRequest` → `RestoreResponse`

Encrypted backups to Camstead cloud, a Plus feature (`homes.md` §4):
```json
{ "enabled": true, "keyId": "…", "lastAt": "…", "lastError": null, "available": true }
```
(`fixtures/hub/backup_settings.json`).
- `key` (`fixtures/hub/backup_request.json`) is the hub's backup key, 32
  bytes base64url, which the phone derives from the account's recovery
  code: needed to turn backups on the first time, and it replaces the
  stored one. The hub never puts it in a backup or a log.
- Turning them on (and `now`) answers after an upload; then the hub backs
  up 24 h after the last good one (checked hourly; an hour after the cloud
  didn't answer, a day after a refusal). `lastError`: `plan_required`,
  `not_linked`, `too_large` (over 192 KiB sealed), `cloud_unreachable`.
  `now` with backups off: `409 backup_off`.
- Turning them off answers once an upload on its way has ended, and leaves
  the cloud's copy: the app then deletes it, if asked to
  (`DELETE /v1/me/backups/{hubId}`), and nothing puts it back.
- A backup holds the identity (key and certificate), cameras with their
  passwords, people (devices, their tokens' hashes, push and notification
  settings), groups, Home/Away, its automation, storage targets and the
  account link; not events, clips or the activity log.
- **Restore** (`fixtures/hub/restore_request.json`): on a hub with no
  cameras (`409 not_fresh`), the owner's phone sends a backup and its key.
  `400 bad_backup` when it doesn't open (wrong key, another hub's);
  `409 unsupported` on the hub inside the app. The answer is the phone's
  pairing with the restored hub (`fixtures/hub/restore_response.json`):
  `hub` is the backup's identity (id, name, public key) at this hub's
  addresses, `certFingerprint` the certificate to pin from now on. The hub
  then restarts itself (within seconds) as the old hub: every phone paired
  to it works again, this phone is its owner (the old owner an admin), and
  backups go on with the same key. Activity log: `restored` (the backup's
  date).

### `GET /v1/hub/history` (owner, admin) → `HistoryAccess`
The cloud alert history's key and stream (`homes.md` §6), a Plus feature:
```json
{ "key": "<H, base64url>", "stream": "…", "days": 30, "enabled": true }
```
(`fixtures/hub/history_access.json`). `enabled`: the hub is linked and
leaves each alert it pushes, sealed with `H`, in the cloud (paused for an
hour when the account's plan doesn't include it). The app reads the
history from the cloud with them, and keeps them for when the hub is away.

### `GET /v1/ice` → `IceConfig`
ICE servers for live video away from home:
```json
{
  "iceServers": [
    { "urls": ["stun:helper.example.net:3478"] },
    { "urls": ["turn:helper.example.net:3478?transport=udp", "turn:helper.example.net:3478?transport=tcp"],
      "username": "1791230112:<deviceId>", "credential": "base64" }
  ],
  "expiresAt": "…",
  "relay": { "state": "ok", "usedBytes": 320000000, "limitBytes": 1000000000, "resetsAt": "…" }
}
```
- **The hub's own TURN:**
  - STUN comes from `--stun`, and TURN only with `--turn` and
    `--turn-secret` (coturn `use-auth-secret`:
    `credential = base64(HMAC-SHA1(secret, username))`).
  - These credentials last 7 days.
- **With Camstead cloud (ADR 0015, `relay.md`):**
  - The hub adds the cloud's TURN credentials for this device. They last
    24 h, and the hub keeps them until an hour before they expire.
  - A hub with its own TURN (`--turn`) doesn't use Camstead's relay.
  - `relay` is the home's free allowance: `ok`, `warning`, `limited`,
    `paused` or `unavailable`. It is absent when Camstead's relay isn't in
    use (home only, your own helper or TURN).
  - `expiresAt` is the earliest expiry of the credentials given.
- **The app** fetches them while it reaches the hub and keeps them for when
  the relay is the only way. When they've run out away from home, it asks
  through the rendezvous (`signaling.md` → "ICE through the rendezvous").
- **At the limit (`limited` or `paused`):** through a remote session that
  runs over a TURN relay, the hub answers `409 relay_limit` to live video
  (`POST /v1/cameras/{id}/live`) and to video downloads (event and clip
  videos, SD recordings). The message names when it resets. Everything else
  keeps working.

### `PATCH /v1/hub` (owner) `{ "name": "Home" }` → `Hub`

## Cameras

### `Camera`
```json
{
  "id": "0192…",
  "name": "Living Room",
  "brand": "reolink",
  "model": "E1 Pro",
  "firmware": "v3.1.0.4417_2412122130",
  "host": "192.0.2.157",
  "status": "online",
  "capabilities": {
    "ptz": { "pan": true, "tilt": true, "zoom": false, "presets": true },
    "siren": true,
    "light": false,
    "talk": false,
    "snapshot": true,
    "detections": ["motion", "person", "pet"]
  },
  "streams": [
    { "id": "main", "codec": "h264", "width": 2880, "height": 1616, "fps": 20, "bitrateKbps": 3072 },
    { "id": "sub",  "codec": "h264", "width": 896,  "height": 512,  "fps": 10, "bitrateKbps": 1024 }
  ],
  "activity": { "motion": false, "person": false, "pet": false },
  "lastEventAt": "2026-10-04T20:15:12.000Z"
}
```
- `status`: `online` | `offline` | `connecting` | `auth_failed` | `privacy`
  (reachable, but asleep: no video, snapshots, events or PTZ).
- `streams[].codec`: `h264` | `h265` (ADR 0049,
  `fixtures/hub/camera_h265.json`). What the camera says at first, then
  what the stream really sent once it has connected (an ONVIF camera on
  Media 1.0 can't say H.265, and a camera's own settings can change it);
  a change is a `camera` WebSocket message. The hub never transcodes: an
  H.265 stream plays only on a phone that decodes H.265 (see Live video).
- `capabilities.snapshot`: the camera has a picture (`GET …/snapshot`,
  event and alert pictures). Its own, from its driver, or since
  2026-10-25 (ADR 0106) one the hub makes from an H.264 keyframe of its
  video when it has none of its own. The hub works that out each time it
  sends the camera: an H.264 stream, video on the LAN (no
  `capabilities.cloudVideo`), not `battery`, and not a driver that opens
  its streams only on demand. A stream that turns out to send H.265 turns
  it off with the next `camera` message.
- `needsPassword: true` (2026-10-17, ADR 0044; omitted when false;
  `fixtures/hub/camera_needs_password.json`): the hub lost the camera's
  password. In Phone only that happens when the key that sealed it is gone
  (a phone restored without its Keychain or Keystore item). The status is
  `auth_failed`, and the hub tries no login (a wrong one counts toward the
  camera's lockout) until the owner gives it again with `PUT
  /v1/cameras/{id}/password`.
- `certificateChanged: { "pinned": "…", "offered": "…" }` (2026-10-19,
  ADR 0055; omitted otherwise; `fixtures/hub/camera_certificate_changed.json`):
  an `rtsps://` camera shows another TLS certificate (`offered`, its
  SHA-256 in hex) than the one the hub trusted when it was added
  (`pinned`). Nothing is sent to it (no login), so its video stops: the
  status is `offline` (or `online` from events alone), live view answers
  `409 certificate_changed`, and the owner accepts the new one with `POST
  /v1/cameras/{id}/certificate`. It goes away by itself when the camera
  shows the pinned certificate again.
- `privacyZones` (2026-12-04, ADR 0112; omitted when off or empty;
  `fixtures/hub/camera_privacy_zones.json`): the hub's privacy zones,
  rectangles in fractions of the picture. Every app draws them black over
  this camera's live and recorded video, in the video's own rectangle. The
  video itself still holds them (see "Hub zones").
- `cloudVideo` (2026-10-21, ADR 0061; omitted for every camera whose video
  is local; `fixtures/hub/camera_ring.json`, `camera_ring_on.json`): `ask`
  | `on` | `off`. The camera's video comes only through its maker's cloud
  (`capabilities.cloudVideo`), so the hub fetches none of it until the
  owner turns that on, per camera. `ask`: never answered (the app asks the
  first time an owner or admin opens its live view); `off`: "Not now" (not
  asked again; the camera's settings have the switch); `on`. See "Video
  through the maker's cloud".
- `capabilities.cloudVideo`: the maker whose cloud carries the camera's
  video (`"ring"`, ADR 0061; `"arlo"`, ADR 0065; `"blink"`, ADR 0066;
  `"tuya"`, ADR 0067; `"simplisafe"`, ADR 0068; `"wyze"`, ADR 0070;
  `"ivideon"`, ADR 0101); omitted otherwise. Its
  streams open only while someone watches or records (never kept warm),
  and its snapshot is kept for a minute.
- `capabilities.localVideo` (2026-10-23, ADR 0082; omitted when false;
  `fixtures/hub/camera_wyze_home.json`): with `cloudVideo`, the camera's
  video comes from its address at home first (a Wyze camera over TUTK,
  its keys from Wyze's cloud). Live view plays whatever the camera's
  `cloudVideo` says (no `409 cloud_video_off`, no first-view question);
  `cloudVideo` `on` only lets the hub use the maker's cloud when the
  camera doesn't answer at home, and `off` keeps the camera's streams.
- `capabilities.privacy`: the camera has a privacy mode; omitted when false
  (like `capabilities.audio`).
- `capabilities.alertWebhook`: the camera can post its own alerts to an
  address (alerts through Camstead cloud, `/v1/alerts/cloud`); omitted when
  false.
- `capabilities.selfUpload`: the camera can upload its own video to
  Camstead cloud over FTPS (cloud recording without a hub, ADR 0034);
  omitted when false.
- `capabilities.battery`: a battery camera (behind a Reolink Home Hub); its
  video opens only while someone watches, and its snapshot is kept for 5
  minutes (each new one wakes it); omitted when false.
- `capabilities.detectionSettings` / `capabilities.privacyMasks`: the hub
  can change the camera's detection settings / privacy masks (see those
  sections); omitted when false (`fixtures/hub/camera_detection.json`).
- `capabilities.cameraEmail` / `capabilities.cameraFtp`: the camera mails
  its own alerts / uploads to an FTP server of the owner's (see "Email
  alerts and FTP uploads"); omitted when false
  (`fixtures/hub/camera_delivery.json`).
- PTZ, siren and light settings (2026-10-17; `fixtures/hub/camera_ptz.json`;
  see "PTZ presets, guard and patrol", "Siren settings", "Light settings"):
  - `capabilities.ptz.presets`: saved positions to go to; the hub's own
    drivers (Reolink, and ONVIF since 2026-10-18) also list, save, rename
    and delete them. An external driver's can only be gone to (the list
    answers `409 unsupported`).
  - `capabilities.ptz.guard` / `.patrol` / `.calibrate`: a guard position,
    a patrol between presets, motor calibration; omitted when false.
  - `capabilities.ptz.tracking`: it follows what it detects; the switch and
    its times are the `tracking` camera settings section.
  - `capabilities.sirenSettings`: the camera's own siren settings (its alarm
    switch, volume, schedule); `capabilities.lightSettings`: the
    floodlight's brightness, modes, schedule and triggers. Omitted when false.
- Camera administration and advanced network (2026-10-17, ADR 0041;
  `fixtures/hub/camera_admin.json`; see "Camera administration" and
  "Advanced network"): `capabilities.admin` has `users`, `time`,
  `firmware`, `restart`, `factoryReset`, `network`, and since 2026-10-18
  `wifi` (ADR 0045; "The camera's Wi-Fi"), each omitted when false and the
  object omitted when all are.
- `capabilities.cameraRules` (2026-10-17, ADR 0042;
  `fixtures/hub/camera_with_rules.json`): the camera keeps rules of its own,
  made in its maker's app, that the hub can list and switch (see "The
  camera's own rules"); omitted when false.
<!-- media and storage (2026-10-17) -->
- The camera's card and sounds (2026-10-17; `fixtures/media/camera_media.json`;
  see "The camera's card" and "Sounds"): `capabilities.card` (a card slot of
  its own, also with no card or an unformatted one in; Reolink: cameras on
  their own) and `capabilities.sounds` (its volumes and, where it has them,
  a doorbell's button sound, a Home Hub's tunes, chimes), each omitted when
  false. A Reolink doorbell lists `visitor` in `detections`.
- `capabilities.codecSwitch` (2026-10-18, ADR 0051;
  `fixtures/hub/camera_onvif.json`): one of the camera's encoders sends
  H.265 and can send H.264 instead; the owner switches it (see "Video
  codec"). Omitted when false. A stream's `codec` says what the hub
  streams (`h264`, `h265`, `unknown`).
- `detections` values: `motion`, `person`, `vehicle`, `pet`, `visitor`, `cry`,
  `sound` (a loud sound, 2026-12-04, ADR 0117). `sound`, and `cry` on a
  camera that has none of its own, are listed while the hub listens for
  them (see "Sound detection"). An app that doesn't know a kind shows it
  as motion.
- `activity` has one boolean per entry in `detections` (true while active).

### `GET /v1/cameras` → `{ "cameras": [Camera] }`

### `GET /v1/cameras/{id}` → `Camera`

### `POST /v1/cameras` (owner, admin) — add a camera
Request `AddCameraRequest`:
```json
{ "host": "192.0.2.157", "username": "admin", "password": "…", "name": "Living Room" }
```
`name` is optional (defaults to the camera's own name). `brand` is optional:
without it the hub asks each driver in turn whether the address is one of
its cameras (Reolink: port 9000 open; Hikvision: ISAPI answers, without a
login, like Hikvision's firmware; Dahua: its CGI asks for a login with
Dahua's realm; Xiongmai: TCP 34567 takes a connection, nothing sent;
ONVIF: a device service answers), and
the first one that says yes adds it; if none does, the Reolink driver tries
and its error says why. Pass the `brand` discovery gave when you have one.
Adding can take up to ~40 s when the camera is busy (the app waits 45 s).

- `"reolink"`: the hub logs in over Baichuan (port 9000), switches on
  HTTPS/RTSP if they're off, reads the camera's abilities.
- `"dahua"` (ADR 0054): Dahua and the cameras on its firmware (Amcrest,
  Dahua-made Lorex, EmpireTech, IC Realtime, Imou with its CGI), cameras,
  recorders and doorbells, through Dahua's HTTP API. `host` is the
  address, with a port when its web server isn't on 80 (HTTPS is tried
  when nothing answers there). The login is the device's own user (no
  ONVIF user needed). **A refused login is tried once:** the answer is
  `camera_auth_failed`, and the same login isn't sent again for 30
  minutes, from the add or from the camera's reconnects (Dahua locks the
  hub's address out after a few failures; a new password is tried at
  once). A recorder answers `choose_channel` (channels numbered from 0 as
  `ChannelTitle` lists them). Streams `/cam/realmonitor?channel=N&subtype=0`
  and the first H.264 (else H.265) extra stream; events from its event
  stream (motion, person, vehicle, pet from a tripwire's object, a
  doorbell's press as `visitor`); PTZ with presets; white light, siren,
  privacy (the lens mask) and talk where the camera has them; the codec
  switch below.
- `"xiongmai"` (ADR 0057): the white-label cameras and DVR/NVR kits behind
  XMEye, iCSee and NETSurveillance (Besder, Jooan, Hiseeu kits, Sricam,
  Floureon…), through Xiongmai's DVRIP on TCP 34567. `host` is the
  address, `host:port` when DVRIP isn't on 34567. The login is the
  device's own (`admin`, often with no password until one is set in the
  maker's app). **A refused login is sent once** and held 30 minutes like
  Dahua's (a new password is tried at once); a device that says it locked
  logins out answers `429 rate_limited`. A kit answers `choose_channel`
  (channels from 0, titles from `ChannelTitle`). Streams are RTSP at
  Xiongmai's path with the login in it
  (`/user=…&password=…&channel=N&stream=0.sdp?real_stream`, `stream=1`
  the sub), which the hub fills only for its RTSP client and never stores
  or logs. Events from the device's alarms (motion; `HumanDetect` and
  faces as person; vehicle and pet where it names them); PTZ moves and
  presets where it turns; snapshots (`OPSNAP`) where it answers them; the
  codec switch below. No siren, light, talk or privacy.
- `"unifi"` (ADR 0056): the cameras of a UniFi Protect console (UDM, UCG,
  UNVR, Cloud Key), through Protect's official Integration API. `host` is
  the console's address (`host:port` off 443); `password` is an API key
  made on the console (Settings, Control Plane, Integrations); `username`
  is any (the app sends `api-key`). Never chosen by probing: add it with
  this brand or the `unifi-protect` preset. The console's certificate is
  pinned on the first add. **A refused key is sent once:**
  `camera_auth_failed`, and the same key isn't sent to that console again
  for 30 minutes. Without `channel` it answers `choose_channel` with the
  console's cameras (`kind` `nvr`, the console's name and model; channels
  from 0 in Protect's id order, `online` when Protect says `CONNECTED`).
  A chosen camera's high and medium RTSP links are turned on in Protect if
  they weren't, and the hub plays them as plain RTSP on 7447 at `host`
  (main high, sub medium); the links' tokens are never stored or logged.
  Events from the console's WebSockets (motion; person, vehicle, pet from
  smart detections, plates and faces as vehicle and person, a package as
  motion; a baby's cry; a doorbell's ring as `visitor`); snapshots; talk
  where the camera has a speaker; PTZ cameras: presets only (`0` the home
  position, `1`–`8` Protect's slots; no moves, no saving). No siren,
  light or privacy; recording stays the console's. A camera Protect
  doesn't see is `offline`.
- `"xprotect"` (ADR 0098): the cameras of a Milestone XProtect system,
  through its API Gateway (the `xprotect` preset under Milestone,
  `fixtures/hub/catalog_xprotect.json`). `host` is the gateway's address
  (`host:port` off 443; plain HTTP only at home); `username` an XProtect
  basic user, or a Windows user with a backslash (`CORP\anna`, `.\anna`);
  `password` its password. Never chosen by probing. The certificate is
  pinned on the first add. **A refused login is sent once:**
  `camera_auth_failed`, then held 30 minutes for that server and user.
  Without `channel` it answers `choose_channel` with the system's cameras
  (`kind` `nvr`, `name` `XProtect`; channels from 0 by name, a disabled
  one `online: false` and refused with `unsupported`). Live video (H.264)
  over the gateway's WebRTC, with the camera's microphone's sound on
  2025 R2 and later (`capabilities.audio`); main the default live stream,
  sub another one. Snapshots; events (motion, person, vehicle, pet,
  visitor) from its Events and State WebSocket. No PTZ, siren, light,
  talk or privacy.
- `"ring"` (ADR 0061): Ring's cameras and doorbells, through Ring's cloud
  (they have no local video at all). Added by signing in, never by
  probing: the `ring` preset (`signIn`) or this brand. `username` is the
  Ring account's email, `password` its password, `host` empty (the hub
  keeps `ring-` and 12 hex digits of the email's SHA-256 as the cameras'
  `host`, so one account's cameras are told from another's).
  - Ring sends a code: `409 maker_code_needed` with `details.sentTo`
    (Ring's masked phone, `***89`, empty for an authenticator app's code;
    as ADR 0060's makers, `fixtures/hub/error_maker_code_needed.json`). The app
    asks for it and sends the same request with `makerCode`
    (`fixtures/hub/add_camera_request_ring.json`). A code Ring refuses:
    `409 maker_code_wrong` (`fixtures/hub/error_maker_code_wrong.json`);
    a wrong email or password: `409 camera_auth_failed`; Ring holding
    codes back (10 in 10 minutes): `429 rate_limited`; Ring's cloud not
    answering: `409 maker_cloud_down` within 15 s.
  - A camera moved from Phone only to a hub comes with its stored login
    as `password` (what `camstead_hub_export_cameras` gives): the hub
    uses that refresh token, no sign-in and no code.
  - Then `choose_channel` with `kind` `account` (`name` `Ring`; channels
    from 0 in Ring's id order, `online` as Ring says;
    `fixtures/hub/device_channels_ring.json`). Each chosen one is added
    with the same request, its `channel` and no code
    (`fixtures/hub/add_camera_request_ring_channel.json`): the hub keeps
    the sign-in in memory for 15 minutes, after which Ring asks for a
    code again.
  - Kept: only Ring's refresh token (and the random device id Ring knows
    the hub by), as each camera's password (sealed with the phone's key
    in Phone only, ADR 0044), never the account's password. Ring turns
    the token over as it's used; the hub keeps the newest for every camera
    of the account. Never in a reply or a log.
  - A token Ring revoked: the camera's status is `auth_failed` (the app:
    "Sign in to Ring again"); `PUT /v1/cameras/{id}/password` with the
    account's password signs in afresh (`409 maker_code_needed`, then again
    with `makerCode`), and every camera of the account takes the new token.
  - Video: none until the owner turns it on for the camera (`cloudVideo`,
    "Video through the maker's cloud"). Snapshots
    (`app-snaps.ring.com`), dings (`visitor`) and motion (`person` where
    Ring says) come from Ring's cloud from the start; siren and floodlight
    where the device has them.
  - Talk (`capabilities.talk`: every Ring-made camera and doorbell; not a
    third-party camera Ring shows): the same `/v1/live/{sessionId}/talk`
    as any camera, only while `cloudVideo` is `on` (else `409
    cloud_video_off`). The phone's voice goes into the camera's one Ring
    session (Opus, or G.711 when Ring's answer has only that), and the hub
    switches Ring's speaker on for it and off after.
- `"nest"` (ADR 0064): Google Nest cameras and doorbells through Google's
  Smart Device Management API, with the owner's own Device Access project,
  OAuth client (a Web application with the redirect URI
  `https://www.google.com`) and Pub/Sub pull subscription. Added by the
  `nest` preset (`oauth`) or this brand; `host` empty (the hub keeps
  `nest-` and 12 hex digits of the project id's SHA-256 as the cameras'
  `host`). `username` is the Device Access project id, `password` the
  OAuth client's secret, and `oauth` (`OAuthSignIn`) the client's
  `clientId`, the `subscription` (`projects/…/subscriptions/…`; left out:
  no events) and, after the consent, the `code`
  (`fixtures/hub/add_camera_request_nest.json`).
  - Without a `code`: `409 maker_consent_needed` with `details.url`,
    Google's Partner Connections Manager page for the project and client
    (scopes `sdm.service` and `pubsub`, a `state` the hub checks). The
    app opens it in the phone's browser; after Allow, the browser ends on
    `https://www.google.com/?state=…&code=…&scope=…`, which the owner
    pastes and the app sends as `oauth.code` (the whole address, or the
    code alone; at most 2048 characters). The hub exchanges it once and
    keeps the tokens 15 minutes for the other devices.
  - Then `choose_channel` with `kind` `account` (`name` `Google Nest`;
    channels from 0 in the order of Google's device ids;
    `fixtures/hub/device_channels_nest.json`). Each chosen one is added
    with the same request, its `channel` and no code.
  - A camera moved from Phone only comes with its stored login as
    `password` (up to 512 characters): no consent.
  - Kept: only Google's refresh token with the client's id and secret and
    the subscription, as each camera's password (sealed with the phone's
    key in Phone only, ADR 0044); never the code or an access token,
    never in a reply or a log.
  - Access removed (or the token expired): `auth_failed`, "Sign in to
    Google again" (`PUT /v1/cameras/{id}/password` with `oauth`, below).
  - Video: none until the owner turns it on for the camera (`cloudVideo`,
    as Ring's; `capabilities.cloudVideo` `nest`;
    `fixtures/hub/camera_nest.json`): Google's WebRTC for the newer
    cameras, RTSPS on Google's servers for the older ones (H.264; Opus or
    AAC sound). Events from the owner's subscription: motion, `person`,
    a chime as `visitor`; an event's picture for the older cameras. No
    talk-back (`capabilities.talk` false), PTZ, siren, light or live
    snapshot (`capabilities.snapshot` false).
- `"arlo"` (ADR 0065): Arlo's cameras and doorbells, through Arlo's cloud.
  Added as Ring's are: the `arlo` preset (`signIn`) or this brand,
  `username` the Arlo account's email, `password` its password, `host`
  empty (the hub keeps `arlo-` and 12 hex digits of the email's SHA-256).
  - Arlo sends a code when it wants one (by text, else email):
    `409 maker_code_needed` with `details.sentTo`, then the same request
    with `makerCode`; a wrong code `409 maker_code_wrong`; a wrong email or
    password `409 camera_auth_failed`; Arlo holding sign-ins back
    `429 rate_limited`; Arlo's cloud not answering `409 maker_cloud_down`.
    Since 2026-10-06 Arlo asks no code: the listing comes at once.
  - Then `choose_channel` with `kind` `account` (`name` `Arlo`): the
    account's cameras and doorbells in their ids' order, a base station's
    with its name in `model` (`"Pro 3, Home Base"`). Each chosen one is
    added with its `channel` and no code (the sign-in is kept 15 minutes).
  - Kept: the account's password with the hub's device id and Arlo's
    trusted-browser cookie, as each camera's password (sealed in Phone
    only), because Arlo's tokens last two hours with no refresh token; the
    newest cookie replaces the old. Never in a reply or a log. A camera
    moved from Phone only comes with that login as `password`.
  - Arlo wants its code again (signed out in Arlo's app, the trusted
    browser lapsed): `auth_failed`; `PUT /v1/cameras/{id}/password` with
    the password, then with `makerCode`. The hub never asks Arlo for a code
    by itself.
  - Video only once `cloudVideo` is `on`, as Ring's; snapshots are Arlo's
    last picture (nothing is woken), motion, a person (Arlo's smart feed)
    and doorbell presses (`visitor`) come from Arlo's event broker from the
    start. No talk, siren or light.
- `"blink"` (ADR 0066): Blink's cameras, Minis and doorbells, through
  Blink's cloud. Added as Ring's are: the `blink` preset (`signIn`) or this
  brand, `username` the Blink account's email, `password` its password,
  `host` empty (the hub keeps `blink-` and 12 hex digits of the email's
  SHA-256).
  - Blink sends its PIN (by text or email): `409 maker_code_needed` with
    `details.sentTo` (`your phone` or `your email`: Blink doesn't say
    more), then the same request with `makerCode`; a wrong PIN `409
    maker_code_wrong`; a wrong email or password `409 camera_auth_failed`;
    Blink's cloud not answering `409 maker_cloud_down`.
  - Then `choose_channel` with `kind` `account` (`name` `Blink`): the
    account's cameras (named with their Sync Module in `model`, `"Outdoor
    4, Home"`), Minis and doorbells in their ids' order; each added with
    its `channel` and no PIN (the sign-in is kept 15 minutes).
  - Kept: only Blink's refresh token and the hub's random hardware id
    (sealed in Phone only), never the password; the newest replaces the
    old as Blink turns it over. A revoked token: `auth_failed`; `PUT
    /v1/cameras/{id}/password` with the password, then with `makerCode`.
  - Video only once `cloudVideo` is `on`, as Ring's; no Blink plan is
    needed, and Blink ends each view after about 5 minutes (the hub starts
    the next while someone watches). Snapshots are Blink's last thumbnail
    (nothing is woken); motion and doorbell presses (`visitor`) come from
    the account's clips, polled every 30 s. No talk, siren or light.
- `"tuya"` (ADR 0067): Tuya and Smart Life cameras and doorbells, through
  Tuya's IoT Development Platform with the owner's own cloud project. Added
  by the `tuya-cloud` preset (`signIn`; `fixtures/hub/catalog_tuya.json`)
  or this brand: `username` the project's Access ID, `password` its Access
  Secret, `host` empty (the hub keeps `tuya-` and 12 hex digits of the
  lowercased Access ID's SHA-256; `fixtures/hub/add_camera_request_tuya.json`).
  No code, ever.
  - A wrong ID or secret: `409 camera_auth_failed`; no Smart Life or Tuya
    Smart account linked to the project (or no camera in it): `409
    not_in_account` (`fixtures/hub/error_not_in_account.json`); Tuya's
    cloud not answering: `409 maker_cloud_down`; the project's trial
    lapsed: `409 camera_offline`, its message says to renew it.
  - Then `choose_channel` with `kind` `account` (`name` `Tuya`): the linked
    account's cameras and doorbells in their ids' order
    (`fixtures/hub/device_channels_tuya.json`); each added with its
    `channel` (from 1 with the preset), without another search.
  - Kept: the Access ID, the Access Secret and the data center, as each
    camera's password (sealed in Phone only): every request to Tuya is
    signed with the secret. Never in a reply or a log. The secret reset on
    Tuya's platform: `auth_failed`; `PUT /v1/cameras/{id}/password` with
    the new secret (`fixtures/hub/password_request_tuya.json`); every
    camera of the project takes it.
  - Video only once `cloudVideo` is `on`, as Ring's (one view Tuya
    allocates per camera for every viewer and recording). Motion, a person
    and doorbell presses (`visitor`) come from Tuya's message service from
    the start, where the project's data center has one. No snapshot
    (`capabilities.snapshot` false), talk, PTZ, siren or light
    (`fixtures/hub/camera_tuya.json`).
- `"simplisafe"` (ADR 0068): SimpliSafe's cameras and doorbells, through
  SimpliSafe's cloud. Added by the `simplisafe` preset (`consent`) or this
  brand, `username` the SimpliSafe account's email, `password` empty,
  `host` empty (the hub keeps `simplisafe-` and 12 hex digits of the
  email's SHA-256; `fixtures/hub/add_camera_request_simplisafe.json`).
  - Without a code: `409 maker_consent_needed` with `details.url`,
    SimpliSafe's own sign-in page (Auth0 with PKCE, a `state` the hub
    checks, kept 30 minutes). It ends on
    `com.simplisafe.mobile://…/callback?code=…&state=…`, which a phone hands
    to SimpliSafe's app: the owner opens the page on a computer, copies
    that address from the browser's console, and the app sends it as
    `oauth.code` (the whole address or the code alone). The hub exchanges
    it once and keeps the sign-in 15 minutes for the other cameras.
  - Then `choose_channel` with `kind` `account` (`name` `SimpliSafe`):
    every system's cameras and doorbells, by system and uuid, named with
    the system's location in `model` (`"SimpliCam, Home"`); each added
    with its `channel` and no code.
  - Kept: only SimpliSafe's refresh token and the user id (`ss1.`, sealed
    in Phone only), the newest when SimpliSafe turns it over. A revoked
    token: `auth_failed`; `PUT /v1/cameras/{id}/password` with
    `{"password":"","oauth":{}}` answers the page again, then the address
    as `oauth.code`.
  - Video only once `cloudVideo` is `on`, as Ring's
    (`fixtures/hub/camera_simplisafe.json`): FLV from SimpliSafe's media
    servers for the older cameras, WebRTC through SimpliSafe's LiveKit
    servers (ten-minute sessions; the hub opens the next) or Kinesis Video
    Streams for the newer ones; no plan needed. Motion and doorbell
    presses (`visitor`) from SimpliSafe's event socket. Snapshots: the
    media server's for the older, wired cameras, else the newest event's
    picture. The privacy shutter closed for the alarm's mode is `status`
    `privacy`. Never the alarm: nothing armed, disarmed or changed. No
    talk, siren or light.
- `"wyze"` (ADR 0070): Wyze's cameras and doorbells, through Wyze's
  cloud. Added by the `wyze-cloud` preset (`signIn` and `makerKey`;
  `fixtures/hub/catalog_wyze.json`) or this brand: `username` the Wyze
  account's email, `password` its password, `makerKey` the developer API
  key and its id the owner made on Wyze's console
  (`{"keyId":"…","apiKey":"…"}`), `host` empty (the hub keeps `wyze-` and
  12 hex digits of the lowercased email's SHA-256;
  `fixtures/hub/add_camera_request_wyze.json`).
  - When Wyze asks for its code: `409 maker_code_needed`, `details.sentTo`
    where it went (a phone's last two digits, a masked email, or empty for
    an authenticator app's; `fixtures/hub/error_maker_code_needed_wyze.json`);
    the same request again with `makerCode` (`409 maker_code_wrong` when
    refused). A wrong email, password or key: `409 camera_auth_failed`;
    without `makerKey`, `400`. The sign-in is kept 15 minutes for the
    other cameras.
  - Then `choose_channel` with `kind` `account` (`name` `Wyze`): the
    account's cameras and doorbells by name, `model` the model's name
    (`"Cam v3"`); each added with its `channel` (from 1 with the preset),
    no code or key. A Cam v1 or Cam Pan v4 answers `409 unsupported`
    (no live view the hub can play).
  - Kept: only Wyze's refresh token, the user id and the phone id the hub
    signs in as (`wyze1.`, sealed in Phone only), the newest when Wyze
    turns it over; never the password or the key. A revoked token:
    `auth_failed`; `PUT /v1/cameras/{id}/password` with the password and
    `makerKey`, then with `makerCode`
    (`fixtures/hub/password_request_wyze.json`).
  - Video only once `cloudVideo` is `on`, as Ring's
    (`fixtures/hub/camera_wyze.json`): WebRTC through the Kinesis Video
    Streams channel Wyze signs for the camera. Motion, a person, a
    vehicle, a pet and doorbell presses (`visitor`) from Wyze's event
    list, polled every 10 s per account. Snapshots: the newest event's
    picture, else Wyze's last thumbnail (never a new one). Wyze's rate
    limit held to: a call it would refuse answers `429 rate_limited`
    until its window resets. No PTZ, siren or light.
  - At home (ADR 0082; `fixtures/hub/camera_wyze_home.json`): a camera
    Wyze's device list gives TUTK keys and a home address for, on DTLS
    firmware, is added with `capabilities.localVideo`, and `talk` when it
    takes sound back: its video, sound and talk come from the home
    network, and Wyze's live view only when it doesn't answer there and
    `cloudVideo` is `on`. The keys are never kept.
- `"vivint"` (ADR 0072, ADR 0060's opt-in): Vivint's cameras and
  doorbells, their RTSP addresses and logins on the home network from
  Vivint's cloud, **their video on the LAN**. Added by the `vivint` preset
  (`signIn` with `makerCloud` `Vivint`; `fixtures/hub/catalog_vivint.json`)
  or this brand: `username` the Vivint account's email, `password` its
  password, `makerCloud: true`, `host` empty (the hub keeps `vivint-` and
  12 hex digits of the email's SHA-256;
  `fixtures/hub/add_camera_request_vivint.json`).
  - Without `makerCloud`: `409 maker_cloud_off`, nothing sent.
  - Vivint sends its code (by text or email; or an authenticator's):
    `409 maker_code_needed` with `details.sentTo` (`your phone or email`,
    empty for an authenticator), then the same request with `makerCode`
    (`fixtures/hub/add_camera_request_vivint_code.json`); a wrong code
    `409 maker_code_wrong`; a wrong email or password `409
    camera_auth_failed` (held 30 minutes for that password); Vivint
    holding sign-ins back `429 rate_limited`; Vivint's cloud not answering
    `409 maker_cloud_down`.
  - Then `choose_channel` with `kind` `account` (`name` `Vivint`): every
    system's cameras and doorbells, named with the system's nickname in
    `model` (`"Outdoor Camera Pro, Cabin"`;
    `fixtures/hub/device_channels_vivint.json`); each added with its
    `channel`, `makerCloud` and no code (the sign-in is kept 15 minutes).
  - Kept: only Vivint's refresh token (`vivint1.`, sealed in Phone only),
    the newest when Vivint turns it over; the opt-in in the camera's
    details. Never the password, the RTSP logins or the event channel.
    Revoked: `auth_failed`; `PUT /v1/cameras/{id}/password` with the
    password, then with `makerCode`; every camera of the account takes the
    new sign-in.
  - Video: no `cloudVideo` (`fixtures/hub/camera_vivint.json`): main and
    sub play from the camera's own stream or the panel's proxy on the LAN,
    Opus sound as G.711, live video going on with Vivint's cloud down.
    Motion, `person` (a person in view), a doorbell's press (`visitor`)
    and the privacy switch (`status` `privacy`) from Vivint's event
    channel; the picture is Vivint's newest thumbnail. Never the alarm:
    nothing armed, disarmed or sounded. No talk, PTZ, siren or light.
- `"roborock"` (ADR 0094, ADR 0060's opt-in): Roborock vacuums' cameras,
  their keys from Roborock's cloud, **their video on the LAN**. Added by
  the `roborock` preset (`signIn` with `makerCloud` `Roborock`;
  `fixtures/hub/catalog_more_sources.json`) or this brand: `username` the
  Roborock account's email, `password` **the camera's pattern** as the
  digits 1 to 9 it passes through (row by row; empty when the owner drew
  none; any other text `400 invalid_request`), `makerCloud: true`, `host`
  empty (the hub keeps `roborock-` and 12 hex digits of the email's
  SHA-256).
  - Without `makerCloud`: `409 maker_cloud_off`, nothing sent.
  - Roborock emails its code: `409 maker_code_needed` with
    `details.sentTo` (the email masked), then the same request with
    `makerCode`; a wrong code `409 maker_code_wrong`.
  - Then `choose_channel` with `kind` `account` (`name` `Roborock`): every
    vacuum of the home, `model` its product name; each added with its
    `channel`, `makerCloud` and no code (the sign-in is kept 15 minutes).
    A vacuum without a camera: `409 unsupported`. A wrong pattern: `409
    camera_auth_failed`, sent to the vacuum once (held 30 minutes).
  - Kept: a login of the vacuum's own (`rr1.`, sealed in Phone only) as
    its password; the opt-in and the vacuum's id in its details. Never the
    code or the pattern (only its MD5). Revoked (Roborock's broker refuses
    the kept keys): `auth_failed`; `PUT /v1/cameras/{id}/password` with
    the pattern, then with `makerCode`; the account's other cameras within
    15 minutes without a code.
  - Video: main and sub one preview over WebRTC with home-network
    candidates only, H.264 with the vacuum's microphone (Opus as G.711),
    only while watched or recorded. Only the camera's commands are sent:
    nothing moves, docks or cleans the vacuum. No events, snapshots, talk,
    PTZ, siren or light.
- `"verkada"` (ADR 0073): Verkada's cameras through Verkada's official
  API, **video through Verkada's cloud**. Added by the `verkada` preset
  (`signIn`; `fixtures/hub/catalog_verkada.json`) or this brand:
  `username` the organization's id (from the top of Command's API Keys
  page), `password` an API key its admin made in Command (the cameras'
  read permission and live streaming), `host` empty (the hub keeps
  `verkada-` and 12 hex digits of the lowercased id's SHA-256;
  `fixtures/hub/add_camera_request_verkada.json`). No code, no
  `makerCloud`.
  - A key Verkada refuses in every region: `409 camera_auth_failed`
    (held 30 minutes for that key); Verkada not answering `409
    maker_cloud_down`; a key that reaches no camera `409 not_in_account`.
  - Then `choose_channel` with `kind` `account` (`name` `Verkada`): the
    cameras the key reaches, in the order Verkada added them, `model` the
    model and the site (`"Verkada CD52, HQ"`;
    `fixtures/hub/device_channels_verkada.json`); each added with its
    `channel` (the sign-in is kept 15 minutes).
  - Kept: the API key as each camera's password (sealed in Phone only);
    the key's region in the camera's details. Verkada's API token and
    streaming token live in memory. A deleted or expired key:
    `auth_failed`; `PUT /v1/cameras/{id}/password` with a new key, which
    every camera of the organization takes.
  - Video only once `cloudVideo` is `on`, as Ring's
    (`fixtures/hub/camera_verkada.json`): Verkada's live HLS (fMP4; main
    `high_res`, sub `low_res`; H.264 asked, HEVC when not served), AAC
    sound when the camera's audio is on. Motion, `person` and `vehicle`
    from Verkada's events, polled every 10 s per organization (only for
    the alert rules set in Command). Snapshots: Verkada's latest
    thumbnail. Verkada's rate limit held to. No talk, PTZ, siren or
    light; nothing is written to Verkada.
- `"ivideon"` (ADR 0101): Ivideon's cameras (its own, partner cameras
  with its firmware, cameras on Ivideon Server), **video through
  Ivideon's cloud**. Added by the `ivideon` preset (`signIn`;
  `fixtures/hub/catalog_ivideon.json`) or this brand: `username`
  the Ivideon account's email, `password` its password, `host` empty (the
  hub keeps `ivideon-` and 12 hex digits of the lowercased email's
  SHA-256).
  - A wrong email or password: `409 camera_auth_failed` (held 30 minutes
    for that password); Ivideon not answering: `409 maker_cloud_down`. A
    sign-in Ivideon answers with a second step (a code): `409
    unsupported` (not built).
  - Then `choose_channel` with `kind` `account` (`name` `Ivideon`): every
    server's cameras, `model` the camera and its server, offline with
    their server; each added with its `channel` (from 1 with the preset;
    the sign-in is kept 15 minutes).
  - Kept: only Ivideon's refresh token, the owner id and the API's host
    (`iv1.`, sealed in Phone only), the newest when Ivideon turns it
    over; never the password. Revoked: `auth_failed`; `PUT
    /v1/cameras/{id}/password` with the password.
  - Video only once `cloudVideo` is `on`, as Ring's
    (`fixtures/hub/camera_ivideon.json`): fMP4 over Ivideon's live-stream
    WebSocket (H.264, AAC sound when the camera sends it). Pictures from
    Ivideon's live preview (kept 30 s). No events, PTZ, talk, siren or light.
- `"homekit"` (ADR 0062): a camera or doorbell that speaks Apple's HomeKit
  Accessory Protocol on the LAN, paired by the hub itself; added by brand
  or a `setupCode` preset (`homekit`, and HomeKit lines of Eve, Logitech,
  Netatmo, ecobee, Arlo and Aqara), never by probing.
  `host` is its address (from discovery; `host:port` when mDNS doesn't
  reach it), `username` its `deviceId` from discovery (any other user name
  works too: the hub then finds it by its address), `password` its setup
  code: 8 digits with or without dashes, or the label's QR payload
  (`X-HM://…`; `fixtures/hub/add_camera_request_homekit.json`,
  `fixtures/setup/homekit_setup_codes.json`). Not a setup code (or one
  HomeKit never uses, all one digit, `12345678`): `400`, nothing sent.
  - The hub pairs (pair-setup) once: a wrong code answers `409
    camera_auth_failed` and is sent to the camera once; the same code is
    answered by the hub itself for 30 minutes (another is tried). A
    camera still in Apple Home: `409 already_paired`. The camera's own
    pause, or no more tries until it's reset: `429 rate_limited`.
  - A bridge with several cameras (Arlo's base station) answers
    `choose_channel` with `kind` `hub` (channels from 0 in `aid` order;
    `fixtures/hub/device_channels_homekit.json`); each chosen one is added
    with the same request and its `channel`, on the same pairing.
  - Kept: the hub's pairing with the accessory (its own controller id and
    Ed25519 key, the accessory's id and public key) as the camera's
    password, never the code. A camera moved from Phone only comes with it
    as `password` (`hk1.…`). A reset camera refuses it (`auth_failed`):
    `PUT /v1/cameras/{id}/password` with the code pairs again.
  - Streams `homekit://<host>/<stream>` (the camera's own frame source):
    H.264, `main` up to 1920×1080, `sub` up to 640 wide; sound when the
    camera offers G.711 or Opus (`capabilities.audio`). Snapshots;
    `motion` from its Motion Sensor, a doorbell press as a 5 s `visitor`.
    Talk (`capabilities.talk`: a Speaker service and Opus or G.711 agreed)
    goes into the camera's running stream session, or one of its own. No
    PTZ, siren or light.
  - Removing the camera (`DELETE`) removes the hub's pairing from it when
    it was the accessory's last camera on the hub.
- `"matter"` (ADR 0063): a Matter 1.5 camera (device type Camera or Video
  Doorbell) that stays in the owner's other ecosystem (Apple Home, Google
  Home, SmartThings): the hub joins it as one more admin on the hub's own
  fabric. Added by the `matter` preset (`setupCode`) or this brand, never
  by probing. `matterCode` is the setup code the other app shows when the
  owner shares the camera (which opens a commissioning window with a new
  passcode): the 11- or 21-digit manual code (dashes and spaces taken) or
  the QR code's `MT:` text (`fixtures/hub/add_camera_request_matter.json`).
  `username` and `password` are empty; `host` is the camera's address
  (`host` or `host:port`, Matter's port 5540 when none), or empty: the hub
  then looks on its own LAN for a camera with an open window and the
  code's discriminator over mDNS (`_matterc._udp`) and adds it at the
  address that answered.
  - The iPhone app (ADR 0102) sends the same request from its Matter
    extension, with the code Apple's MatterSupport sheet gives it once it
    has opened the camera's window. `host` is the address the phone found
    over Bonjour, or empty. The hub can't tell it from a typed code.
  - The hub inside the iPhone app has no `matter` driver (ADR 0102:
    until rs-matter is CSA-certified), so its catalog has no Matter
    preset and an add with this brand answers `400 unknown brand`.
    Android's own hub and every other hub keep it.
  - Errors: a code that doesn't read, `400`; the camera refusing it (a
    wrong code, or its window closed), `409 camera_auth_failed`; no camera
    with that code answering, `409 camera_offline`; a Matter device with no
    camera, `409 unsupported` (the hub leaves it again).
  - Kept: the hub's fabric (its root key, the hub's key and NOC, the IPK)
    with the camera's node ID and its index for the hub's fabric, as the
    camera's password (`matter1:…`, sealed with the phone's key in Phone
    only, ADR 0044); never the setup code, in a reply or a log. A camera
    moved from Phone only to a hub comes with that as `password` and is
    added without a code.
  - Live video: the camera's WebRTC Transport Provider (H.264, Opus as
    G.711 into the hub), one session while someone watches or records,
    ended 10 s after the last. Events: Zone Management's zones and
    Occupancy Sensing as `motion`, a Video Doorbell's button as `visitor`.
    Snapshots where the camera has the Snapshot feature. No PTZ, talk,
    siren or light yet.
  - `DELETE /v1/cameras/{id}` also removes the hub's fabric from the
    camera (`RemoveFabric`); the other ecosystem keeps its own.
- `"onvif"`: any ONVIF (Profile S or T) camera, no code of its own (ADR
  0020, ADR 0051). `host` is the camera's address, with a port when its
  ONVIF service isn't on 80, 8000, 8080, 8899, 2020, 5000 or 888. The login
  is the camera's ONVIF user (Hikvision, Dahua and Axis keep those apart
  from their web users). A refused one answers `camera_auth_failed`; once
  the camera is added, a login it refuses isn't tried again for 10 minutes
  (those brands lock the hub out after a few failures; a new password
  through `PUT …/password` tries at once). The hub reads, through Media 2
  when the camera has it (else Media 1): the streams (H.264 or H.265,
  ADR 0049; the largest is `main`, the smallest `sub`, H.264 first at the
  same size; an H.265 encoder that takes H.264 offers `codecSwitch`), the
  snapshot address, PTZ (pan, tilt, zoom, presets, the home position as
  `guard`), talk (the ONVIF back-channel, G.711), and the kinds its events
  report (motion, person, vehicle, pet, visitor, cry; read from topics and
  from the message's items, such as Tapo's `IsVehicle`). Events come by
  pulling, so nothing has to reach the hub. Siren, light and camera
  settings aren't ONVIF's (capabilities say so).
- `"hikvision"` (ADR 0053): Hikvision cameras and NVRs and the OEM lines on
  their firmware (HiWatch, HiLook, Annke's Hikvision-made models, LTS
  Platinum), through ISAPI. `host` is the address, with a port when its web
  server isn't on 443 (HTTPS, preferred; its certificate is pinned when the
  camera is added) or 80. The login is the device's web user (an empty
  password is refused without asking: there's no factory login since
  activation). **A refused login is sent once and held for 30 minutes**
  (a new password through `PUT …/password` is tried at once): five wrong
  ones lock the hub's address out for 30 minutes, which answers `429
  rate_limited` until the device's own time is up. The hub
  reads the main and sub streams (`/Streaming/Channels/{ch}01`, `{ch}02`;
  an H.265 one that lists H.264 offers `codecSwitch`), snapshots, PTZ (pan,
  tilt, zoom, presets; no guard), talk (G.711), the white supplement light
  (`light`), privacy mode (`privacy`: a mask over the whole picture), and
  events from the alert stream (motion, line crossing, intrusion and
  region entrance or exit as motion, or as person, vehicle or pet when the
  camera tells them apart; tampering as motion; doorbells as visitor).
  Adding a camera turns on "Notify Surveillance Center" for those events.
  An NVR answers `choose_channel` with its channels. No siren.
- `"rtsp"`: any camera with an RTSP URL (H.264 or H.265). Give `mainUrl` (required) and
  `subUrl` (optional, a smaller stream for live view and clips); `host` may be
  empty (taken from the URL). Live view and clips work, and pictures: its
  brand preset's address where it has one (ADR 0052), else an H.264
  keyframe of its video (ADR 0106; none for H.265). PTZ, siren and events
  don't (capabilities say so). Credentials go in
  `username`/`password`, not in the URLs. A link pasted with its login
  inside (`rtsp://user:pass@…`, or `user=…&password=…` in its path as
  Xiongmai's) is split by the hub (ADR 0052): that login is used when
  `password` is empty, the link is kept without it, and a login in the
  path stays as `{user}`/`{pass}` (filled only for the RTSP client). Cases
  both sides check: `fixtures/links/splits.json`. `rtsps://` links (RTSP
  over TLS, port 322 unless named; ADR 0055;
  `fixtures/hub/add_camera_request_rtsps.json`) play like plain ones, over
  interleaved TCP. The camera's certificate is trusted when it's added
  (cameras' certificates are self-signed) and only that one from then on
  (see `certificateChanged`); a TLS failure answers `camera_offline` with
  what failed, before any login was sent.
- `preset` instead of `brand` (ADR 0052; `fixtures/hub/add_camera_request_preset.json`):
  a preset's `id` from `GET /v1/catalog` below. `host` is the camera's
  (or recorder's) address, `host:port` to use another RTSP port than the
  preset's; `channel` is a recorder's channel as its own screens number
  it, from 1 (the preset's `channels` range; default its first). The hub
  fills the preset's addresses and tries, in this order:
  1. the brand's own driver where it has one (`hikvision` for the
     Hikvision family's ISAPI, `dahua` for Dahua's firmware, `xiongmai`
     for Xiongmai's DVRIP) and its check without a login answers; a device that holds the hub out answers
     `429 rate_limited` and nothing else is tried;
  2. ONVIF, where the preset says the brand's ONVIF is on with the
     camera's own login, and its service answers without one (an ONVIF
     link with the login inside isn't kept);
  3. the preset's main and sub RTSP addresses, one DESCRIBE each, one
     login each: what plays is added (`brand: "rtsp"`, `model` the brand,
     `name` the brand, `Brand N` for a recorder's channel N). Where the
     line serves RTSPS too (ADR 0055: Wyze on 322, Bosch INTEOX on 9554),
     its `rtsps://` addresses come first when their port answers (or on a
     `host:port` that isn't one of the plain ports), then the plain ones
     if TLS found nothing to play.

  **The first refused login stops it** (no other address or driver is
  tried): `camera_auth_failed`, its message naming the brand's lockout
  ("5 wrong tries lock it for 30 min"). Other answers: `no_stream` (409:
  the camera answered but has nothing at the preset's paths;
  `fixtures/hub/error_no_stream.json`), `unsupported` (only MJPEG or no
  video), `camera_offline` (nothing answered), `already_added` (that
  camera or channel), `choose_channel` (the brand's driver found a
  recorder), `invalid_request` (no such preset, a bad address, a channel
  out of range). A preset that names a driver (`reolink`, `unifi`) is
  that driver's add (its channel from 1 becomes the driver's 0); when
  that driver answers `choose_channel`, the app adds each chosen channel
  with the driver's `brand` and the listed `channel` (from 0). A link
  preset (`link: true`: one UniFi Protect camera, eufy, DW Spectrum) takes the
  pasted link as `mainUrl` and no `host`
  (`fixtures/hub/add_camera_request_preset_link.json`); UniFi's
  `rtsps://…:7441/<token>?enableSrtp` stays on TLS without `?enableSrtp`
  (ADR 0055), and becomes `rtsp://…:7447/<token>` only where the
  console's TLS doesn't answer.
- `"xiaomi"` (ADR 0060): Xiaomi's Mi Home cameras, whose stream key comes
  from Xiaomi's cloud on every connect. **Only with `makerCloud: true`**,
  the owner's opt-in ("Uses Xiaomi's servers to connect"); without it,
  `maker_cloud_off` and nothing is sent. `username` and `password` are the
  Mi account's (the password kept like a camera password); `host` is the
  camera's IP address on the hub's network, found among the account's
  devices in each of Xiaomi's regions (`not_in_account` when none has it).
  A code check answers `maker_code_needed`; the same request with
  `makerCode` finishes it (`fixtures/hub/add_camera_request_maker_cloud.json`).
  A refused login is sent once and held 30 minutes. Video (H.265 or
  H.264) and sound (G.711; Opus becomes G.711) come from the camera's LAN
  address over CS2 only. CS2 models only (TUTK, MTP and older models
  answer `unsupported`). No events, snapshots, PTZ or talk. Never chosen
  by probing: add it with the `xiaomi` preset or this brand.
- `"eufy"` (ADR 0060): eufy cameras and HomeBases through eufy's P2P, the
  keys from eufy's account API; the same opt-in, code check and errors as
  `xiaomi`, and `country` (two letters, the account's; eufy routes
  accounts by it, `US` when left out; the app sends the phone's region;
  `fixtures/hub/add_camera_request_maker_cloud.json`). `host` is the
  camera's or HomeBase's IP address; a HomeBase answers `choose_channel`
  with its cameras. Video (H.264 or H.265) and sound (AAC-LC, or G.711)
  over eufy's P2P from that address only (its local lookup on UDP 32108;
  never eufy's lookup or relay servers). No events (eufy pushes them from
  its cloud), snapshots, PTZ or talk. The `eufy-p2p` preset.
- `"tapo"` (ADR 0059): TP-Link Tapo cameras, doorbells and H200/H500
  hubs through their local API (HTTPS 443) and their own encrypted stream
  (TCP 8800). `cloudPassword` is the owner's TP-Link password, which the
  camera checks itself on the home network (kept like a camera password,
  sealed in Phone only, sent to the camera only; never in a reply).
  `username` and `password` are the camera's Camera Account, if it has
  one: its RTSP and ONVIF then carry the video and the detections;
  without one (`password` empty), Tapo's own stream. A wrong TP-Link
  password is sent once and held 30 minutes (`camera_auth_failed`); a
  camera that blocks logins answers `429 rate_limited`. A hub answers
  `choose_channel` with its cameras (`channel` from 0); battery cameras
  stream only while watched or recorded. The `tapo` and `tapo-doorbell`
  presets try it when `cloudPassword` is given (ONVIF and RTSP as before
  otherwise); `tapo-battery` always
  (`fixtures/hub/add_camera_request_preset_tapo.json`).
- An external driver's brand (the hub's `--driver`, `driver-protocol.md`):
  the driver gets `host`, the credentials and `mainUrl`/`subUrl` as its
  `options`, and answers like a built-in driver would.

```json
{ "brand": "rtsp", "host": "", "username": "admin", "password": "…", "name": "Garage",
  "mainUrl": "rtsp://192.168.1.20:554/stream1", "subUrl": "rtsp://192.168.1.20:554/stream2" }
```

The hub answers `201 Camera`. Errors: `camera_auth_failed`,
`camera_offline` (nothing answers on 9000), `unsupported` (not a camera the
hub can drive, or a `channel` the device doesn't have), `already_added`
(that camera, or that channel of the device, is on the hub), and
`choose_channel` below.

**NVRs and Home Hubs (Reolink, ADR 0024).** One address, one login, several
cameras ("channels", numbered from 0 as the device does). Added without
`channel`, the hub answers `409 choose_channel` with the device and its
cameras in `error.device` (`DeviceChannels`; fixture
`fixtures/hub/error_choose_channel.json`):

```json
{ "error": { "code": "choose_channel", "message": "…",
  "device": { "kind": "nvr", "name": "NVR", "model": "RLN8-410", "channels": [
    { "channel": 0, "name": "Driveway", "online": true, "model": "RLC-810A", "added": false,
      "capabilities": { "ptz": null, "siren": true, "light": false, "talk": false, "snapshot": true,
                        "detections": ["motion", "person", "vehicle"] } } ] } } }
```

- `kind`: `nvr` (wired or Wi-Fi NVR) or `hub` (Reolink Home Hub).
- Each channel: its `name` (the device's, else `Channel N`, 1-based), whether
  a camera is connected and answers (`online`), its `model`, whether it's
  already one of the hub's cameras (`added`), and `capabilities` from the
  device's abilities (PTZ, siren, light, detections, `battery`; `snapshot`
  while online). Empty channels are listed too, offline with no model.
- The app lets the owner choose some, then adds each with the same request
  and its `channel` (`fixtures/hub/add_camera_request_channel.json`):
  ```json
  { "host": "192.0.2.170", "username": "admin", "password": "…", "channel": 2 }
  ```
  `name` may be left out: the camera takes the channel's name. Each answer
  is a `Camera`; cameras of one device share its connection.
- A camera on its own takes no `channel` (or `0`).
- External drivers can't list channels yet (the driver protocol has no
  listing): a device of theirs is added a camera at a time.

**Camera claims** (`homes.md` §3). When the hub is linked to a Camstead
account or reached through Camstead cloud, a camera with a serial is
checked once it answered with the right password: the hub sends Camstead
cloud a salted hash of its brand and serial (never the serial).
- Another home claims it: `409 claimed`, nothing is added, and
  `error.claim.ask` is the ticket to ask its owner to join
  (`fixtures/hub/error_claimed.json`).
- `"takeOver": true` takes it over after a factory reset
  (`fixtures/hub/add_camera_request_takeover.json`): the camera must
  accept its factory login (Reolink: `admin` with no password), else `409
  not_reset`; the claim moves and its previous owner is emailed. Activity
  log: `cameraAdded` with detail `takeOver`.
- A cloud that doesn't answer never stops a camera being added.
- Right after linking, and after each daily link refresh, the hub claims
  the cameras it already has; one another home claims is only logged,
  never removed.

**Moving from the hub inside the app** (ADR 0018). "Move to a hub" sends
each camera of the hub inside the app with `moved`
(`fixtures/hub/add_camera_request_moved.json`): `id` is the camera's id
there (the app removes it there once it moved) and `info` what that hub
stored of it (model, streams, capabilities, the driver's details; never a
password). The hub doesn't connect first: that hub checked the camera when
it added it. It keeps the camera from `info` with the request's login and
starts it as it starts a stored camera: `201` with the `Camera`,
`connecting`, then `online`, `offline` (turned off) or `auth_failed` (a
password it no longer takes) as the camera answers. Its claim is checked
from `info`'s serial. Already here (the same device's channel, an RTSP
camera's link): `409 already_added`. `info` the hub can't read: added the
usual way. A hub before 1.0.3 ignores `moved` and connects first.

### `PATCH /v1/cameras/{id}` (owner, admin) `{ "name": "…" }` → `Camera`

### `PUT /v1/cameras/{id}/password` (owner, admin) `PasswordRequest` → `Camera`
```json
{ "password": "…" }
```
(`fixtures/hub/password_request.json`; 2026-10-17, ADR 0044.) The
camera's password given again: one the hub lost (`needsPassword`), or one
changed on the camera (`auth_failed`). The hub logs in afresh with it and
checks the camera's serial; only then does it keep it (sealed with the
phone's key in Phone only) and connect the camera with it. A password
the camera refuses changes nothing: `409 camera_auth_failed`.
`409 camera_offline` when the camera doesn't answer or another camera
answers at its address, `409 busy` while another change to it runs,
`400` for one over 128 characters. Activity log: `cameraSettings` with
detail `password`. The password is never in a reply or a log.

A Tapo camera (brand `tapo`, ADR 0059) also takes `cloudPassword`, the
owner's TP-Link password, which the camera checks; an empty `password`
then keeps its Camera Account's
(`fixtures/hub/camera_password_request.json`):
```json
{ "password": "", "cloudPassword": "…" }
```
It's kept (sealed in Phone only) only once the camera accepts it, and
like `password` never shows in a reply or a log.

`makerCode` (ADR 0061, `fixtures/hub/password_request_code.json`): a Ring
camera's sign-in again. `password` is the Ring account's (its email is
the camera's user name); the first try answers `409 maker_code_needed`,
the second carries the code Ring sent (`409 maker_code_wrong` when
refused). Every camera of the account takes the new token, and each
that was `auth_failed` connects again.

`oauth` (ADR 0064, `fixtures/hub/password_request_oauth.json`): a Google
Nest camera's consent again. With an empty `password` the hub keeps the
camera's own OAuth client: `{"password":"","oauth":{}}` answers `409
maker_consent_needed` with Google's page in `details.url` (or signs in
at once when Google still takes the kept token), then
`{"password":"","oauth":{"code":"<the address>"}}` finishes it (`409
maker_code_wrong` when refused). Every camera of the project takes the
new token. A SimpliSafe camera (ADR 0068) does the same with SimpliSafe's
own sign-in page.

`makerKey` (ADR 0070, `fixtures/hub/password_request_wyze.json`): a Wyze
camera's sign-in again. `password` is the Wyze account's and `makerKey`
the developer API key with its id (`{"keyId":"…","apiKey":"…"}`), which
the hub never keeps; then as Ring's, with `makerCode` when Wyze asks.

### `PUT /v1/cameras/{id}/cloud-video` (owner, admin) `CloudVideoRequest` → `Camera`
```json
{ "on": true }
```
(`fixtures/hub/cloud_video_request.json`; 2026-10-21, ADR 0061.) Video
through the maker's cloud, for a camera whose `capabilities.cloudVideo`
is set (a Ring camera): `on: true` lets the hub fetch its video from the
maker's servers; `false` ("Not now", or the settings switch off) stops
that at once (live sessions of the camera close, a recording in progress
ends) and the app doesn't ask again. The camera's `cloudVideo` becomes
`on` / `off`, announced with a `camera` message. `409 unsupported` for a
camera whose video is local. For a camera with `capabilities.localVideo`
(ADR 0082) it only allows or stops the maker's cloud when the camera
doesn't answer at home: its streams stay. Activity log: `cameraSettings`
with detail `cloudVideo`.

While it isn't `on`:
- live view answers `409 cloud_video_off`
  (`fixtures/hub/error_cloud_video_off.json`); so does a manual recording;
- 24/7 recording, event clips and time lapses take no video from it (its
  events and pictures still come, from the maker's cloud);
- the hub opens no session with the maker's video servers at all.

### `POST /v1/cameras/{id}/certificate` (owner) `CertificateAccept` → `Camera`
```json
{ "fingerprint": "0a9b8c…" }
```
(`fixtures/hub/certificate_accept.json`; 2026-10-19, ADR 0055.) The TLS
certificate an RTSPS camera offers now (`certificateChanged.offered`, sent
back as it was shown: a SHA-256 in hex, any case) is trusted from here on
and stored with the camera; its streams try again at once. Every other
camera behind the same TLS server (address and port: cameras of one UniFi
console) that offers the same certificate is accepted with it, each
announced with a `camera` message. `409 certificate_changed` when the
camera offers another certificate than this one (it changed again: read
the camera), `409 certificate_unchanged` when it shows the one the hub
trusts, `400` for something that isn't a SHA-256. Activity log:
`cameraSettings` with detail `certificate`.

### `DELETE /v1/cameras/{id}` (owner, admin) → `204`
Releases the camera's claim (`homes.md` §3).

### `GET /v1/discovery` (owner, admin) → `{ "devices": [DiscoveredDevice] }`
Cameras on the hub's subnets (≈2 s), from every driver: Reolink scans for
port 9000, Dahua for 37777 (its private protocol, which only Dahua-made
devices open), Xiongmai for 34567 (DVRIP), others search their own way (ONVIF's WS-Discovery, external
drivers). One device per host: the first driver to find it names its
`brand`.
```json
{ "host": "192.0.2.157", "brand": "reolink", "name": "Living Room", "model": "E1 Pro", "added": true }
```
`name` and `model` may be null when the device doesn't say before login.
An ONVIF camera's `model` names its maker when its WS-Discovery scopes do
(`mfr`, or the maker at the start of its name or model: `"Hikvision
DS-2CD2143G2-I"`; `fixtures/hub/discovery_onvif.json`); discovery sends
the cameras nothing else (a request there could count as a failed login).
`added` means a camera on its own at that address: an NVR or Home Hub whose
channels were added stays `false` (adding it again lists which are added).

Each device also says the brand preset it looks like (ADR 0052;
`fixtures/hub/discovery_presets.json`), left out when nothing says:
```json
{ "host": "192.168.1.64", "brand": "rtsp", "name": null, "model": "DS-2CD2143G2-I", "added": false,
  "preset": "hikvision", "brandName": "Hikvision" }
```
- `preset`: what to add it with (`POST /v1/cameras` `preset`);
  `brandName`: its brand, or the OEM name it's sold under (HiWatch).
- From the makers' own discovery (Hikvision's SADP on UDP 37020, Dahua's
  DHIP on UDP 37810: model, class, vendor), the ports it opens (Tapo's
  443, 554, 2020 and 8800; Dahua's 37777; Xiongmai's 34567), its web
  server's `Server:` name and login realm (one `GET /` without a login),
  the ONVIF manufacturer, and its MAC prefix. Nothing logs in.
- Devices only those found (no driver did) are listed with `brand:
  "rtsp"`: those that look like a preset, and RTSP servers (554 or 8554
  open) of no brand the hub knows (no `preset`: pick one in the app).
- The hub looks on its own home network as it was started with; a hub on
  loopback only (tests) sends none of these, and `CAMSTEAD_BRAND_SCAN=off`
  turns them off.

HomeKit cameras (ADR 0062) are found by mDNS (`_hap._tcp`: category 17
camera, 18 doorbell, a bridge named for cameras), with two more fields
(`fixtures/hub/discovery_homekit.json`):
```json
{ "host": "192.168.1.42", "brand": "homekit", "name": "Eve Cam", "model": "Eve Cam", "added": false,
  "deviceId": "0E:12:A7:C3:55:F0", "paired": false }
```
- `deviceId`: the accessory's pairing id, sent back as `username`.
- `paired`: it has a controller already (Apple Home): the app says to
  remove it there first. Discovery only reads what accessories advertise;
  nothing is sent to them.

### `GET /v1/catalog` (owner, admin) → `CatalogResponse`
The brand presets (ADR 0052; `fixtures/hub/catalog.json`), brands by name.
No addresses: the hub fills a preset's links itself.
A preset that names a `driver` is listed only where the hub has that driver
(adding it anywhere else fails).
```json
{ "brands": [ { "name": "Hikvision", "aliases": ["HiWatch", "HiLook", "Prama"], "popular": 9,
  "ready": { "steps": ["Activate it and set an admin password", …], "url": "https://supportusa.hikvision.com/…", "confidence": "high" },
  "presets": [
  { "id": "hikvision", "line": "Cameras", "kind": "camera", "models": "DS-2CD, DS-2DE, HWI, IPC",
    "defaultUser": "admin", "lockout": { "tries": 5, "minutes": 30 },
    "setup": ["Use the password you set when you activated it"], "verified": "source" },
  { "id": "hikvision-nvr", "line": "Recorders", "kind": "recorder", "channels": { "first": 1, "max": 64 }, … } ] } ] }
```
- `aliases`: other names it's sold under, searched and shown like its own.
- `popular` (a brand, optional): its place in the app's Popular section, 1
  first (`fixtures/hub/catalog.json`: Tapo is 2); a brand without it is in
  A to Z only.
- `ready` (a brand, optional: a hub that predates it sends none, and the app
  goes straight to the form): what the app's "Get it ready" sheet shows before
  a brand's form (`fixtures/hub/catalog.json`).
  - `steps`: one to six short lines, one setting each, with the maker's own
    names ("Camera Account", "ONVIF").
  - `confidence`: `high` (the maker's page says what the steps say), `medium`
    (it loads but matches in part) or `low` (only a general page, or none).
  - `url`: the maker's help page (https). The hub sends it only for `high` or
    `medium`, and the app opens it only then (its own check too); a `low`
    brand has none and shows the steps alone. Missing too when no page is on
    file, as for Reolink, where Camstead does the setup.
- Each preset: `kind` (`camera`, `recorder`: it takes a channel in
  `channels`' range, `doorbell`), `line` and `models` to tell lines
  apart, `platform` (the app family: XMEye, CamHi), `defaultUser` (the
  form's user), `lockout` (wrong tries and minutes), `setup` (one or two
  lines: what to do on the camera or in its app first), `verified`
  (`source`: makers' documents or code; `community`; `unverified`;
  `tested`: added on a real camera of the line), `driver` (`reolink`,
  `unifi`: the usual add with that brand), `link` and `linkHint` (paste
  the link the maker's app shows), `apiKey` (only with `driver`: the
  login is an API key made on the maker's console, sent as `password`;
  the form asks for the console's address and the key, no user; UniFi
  Protect, ADR 0056, in `fixtures/hub/catalog.json`), `token` (only with
  `apiKey`: that key is a server's access token, so the form is worded for
  a server's address and a token; Home Assistant's long-lived token, ADR
  0075, in `fixtures/hub/catalog.json`), `signIn` (only with
  `driver`: the login is the owner's account in the maker's cloud, which
  the camera's data comes through; the form asks for its email and
  password, then the code the account sends, `409 maker_code_needed`;
  Ring, ADR 0061, `fixtures/hub/catalog_ring.json`), `oauth` (only with
  `driver` `nest`: the owner's own OAuth client and the maker's consent
  page; the form asks for the project id, the client's id and secret and
  the Pub/Sub subscription, then opens the page `409 maker_consent_needed`
  names and sends back the address it ended on as `oauth.code`; ADR 0064,
  `fixtures/hub/catalog_nest.json`), `consent` (only with `driver`
  `simplisafe`: the owner signs in on the maker's own page; the form asks
  for the account's email alone, then hands the page `409
  maker_consent_needed` names to a computer and sends back the address it
  ended on as `oauth.code`; ADR 0068,
  `fixtures/hub/catalog_simplisafe.json`), `makerKey` (only with
  `signIn` and `driver` `wyze`: the form also asks for the developer API
  key and its id the owner made on the maker's console, sent as
  `makerKey`; ADR 0070, `fixtures/hub/catalog_wyze.json`), `setupCode` (only
  with `driver` `homekit` or `matter`: the login is a setup code, typed or
  scanned. `homekit`: the camera pairs with the hub through its HomeKit
  setup code; the form asks for its address, when discovery didn't find
  it, and the code, sent as `password`; ADR 0062,
  `fixtures/hub/catalog_homekit.json`. `matter`: the code the camera's
  other app shows when it shares the camera; the form asks for it and the
  address, optional, and sends `matterCode`; ADR 0063,
  `fixtures/hub/catalog_matter.json`), `makerCloud` (only
  with `driver`: the maker whose cloud hands out the camera's keys, ADR
  0060; the form asks for that maker's account email and password and an
  opt-in, off by default, labelled "Uses {makerCloud}'s servers to
  connect", and sends `makerCloud: true`; Xiaomi in
  `fixtures/hub/catalog.json`), `cloudPassword` (`optional`: the form
  asks for the owner's account password with the maker beside the
  camera's login, sent as `cloudPassword` when given; `only`: it asks for
  that alone and sends user `admin` with no password; Tapo, ADR 0059, in
  `fixtures/hub/catalog.json`), `noLogin` (only with `driver`: the camera
  takes no login; the form asks for its address alone and sends an empty
  user and password; a GoPro on the hub's USB or its own Wi-Fi, ADR 0091,
  in `fixtures/hub/catalog_more_sources.json`).
- `?all=true` adds the presets left out by default, each with `unlisted`
  (why: "needs a toggle in Meraki's cloud dashboard", "no stream paths
  known", "MJPEG only, no H.264 or H.265"; `fixtures/hub/catalog_all.json`).

### `GET /v1/cameras/{id}/snapshot?stream=sub|main` → `image/jpeg`
Latest frame (≤ 2 s old; 5 minutes for a battery camera, which each new
picture wakes). `Cache-Control: no-store`. `sub` (the default) is a
small thumbnail at the sub-stream size (~30 KB, for grids); `main` is the full
frame (~160 KB on a 5 MP camera, for sharing).

A camera with no picture of its own (`capabilities.snapshot` from its
video, ADR 0106) answers the asked stream's latest H.264 keyframe as a
JPEG at the stream's size: as old as the camera's keyframe interval (1–4 s
on most). A stream with none cached is opened for up to 8 s, then let go;
then the other stream's cached keyframe. A camera that serves one stream at
a time answers from whichever flows (sub, or main while HD is watched), so
`main` may come at the sub stream's size. `409 privacy` in privacy mode,
`409 unsupported` without an H.264 stream, `409 camera_offline` when no
keyframe came.

### `POST /v1/cameras/{id}/ptz` → `204`
Request `PtzRequest`, one of:
```json
{ "action": "move", "direction": "left", "speed": 32 }
{ "action": "stop" }
{ "action": "preset", "preset": 1 }
{ "action": "guard" }
```
`direction`: `left` | `right` | `up` | `down` | `leftUp` | `leftDown` |
`rightUp` | `rightDown`. `speed` 1–64, optional. The app sends `move` on
press and `stop` on release; the hub also stops automatically 2 s after the
last `move` (a lost `stop` must never leave a camera spinning). `preset`
goes to a saved position (an id from `GET …/ptz/presets`), `guard` to the
guard position (`capabilities.ptz.guard`, else `409 unsupported`;
`fixtures/hub/ptz_guard_request.json`). Owners, admins and members.

### `POST /v1/cameras/{id}/siren` → `204`
`SirenRequest`: `{ "on": true, "durationSeconds": 10 }` or `{ "on": false }`.
Without `durationSeconds` (`fixtures/hub/siren_on_plays.json`) it plays the
camera's `plays` (Siren settings; 2 by default, about 5 s each on Reolink).

### `PUT /v1/cameras/{id}/privacy` → `Camera`
`PrivacyRequest`: `{ "on": true }`. Owners, admins and members (like Home/Away). The
hub switches the camera, reads the state back and answers with the camera as
it is now. While privacy mode is on, the hub disconnects both streams, closes
every viewer, drops cached frames and pre-roll, ends open events and manual
recordings (kept up to that point), and ignores detections. Snapshots, live
view, manual recording and PTZ answer `409 privacy`; the siren still works.
A change made in another app arrives as a `camera` WebSocket message.
Errors: `unsupported` (no privacy mode), `camera_offline` (no answer; reload
to check), `privacy_unchanged` (the camera kept its state).

### `GET /v1/cameras/{id}/light` (owner, admin, member) → `LightState`
### `PUT /v1/cameras/{id}/light` (owner, admin, member) → `LightState`
The floodlight (spotlight) of a camera whose `capabilities.light` is true.
`LightState`: `{ "on": true, "brightness": 80 }`; `brightness` (0-100) is
omitted when the camera can't say. `LightRequest`: `{ "on": true }` or
`{ "on": true, "brightness": 60 }` (brightness unchanged when absent). Owners,
admins and members (like the siren). The answer is the state read back from the
camera. Errors: `unsupported` (no floodlight), `invalid_request` (brightness
above 100), `camera_offline` (no answer; reload to check).

## Camera settings

`GET /v1/cameras/{id}/settings/{section}` returns `CameraSettings`; both
reads and writes need an owner or admin. Sections: `sounds`, `display`, `lights`,
`recording`, `tracking`, `storage`, `device`, `network`, `time`, `maintenance`.
An empty `fields` list means no supported controls; an unavailable camera
returns a bounded error. Values are allowlisted, never raw vendor replies.

Each field has `id`, `kind` (`toggle`, `number`, `choice`, `text`, `info`),
`value`, `writable`, and applicable `min`/`max`, `options` or `maxLength`.
Camera-reported ranges decide editability. Field ids are localization keys;
credentials, Wi-Fi passwords and SMTP/FTP secrets are never included.

`PATCH` to the same path takes `SettingPatch`, for example
`{"field":"speakerVolume","value":55,"expected":50}`, and returns the
settings read back from the camera. The driver serializes edits, reads fresh
configuration, checks the old value, validates the replacement and preserves
unknown fields. A stale or unconfirmed value gives `409 setting_changed`;
unsupported/out-of-range edits never reach the camera. A timeout may follow
a completed write: reload, never automatically replay a mutation. Encoder
changes reconnect the source to refresh SDP/audio availability.

The `recording` section controls the camera's SD recording options, separately
from hub clips. SD playback, schedules and destructive management are not
part of this initial settings API. `cardCapacity` and `cardFree` are MiB.

<!-- media and storage (2026-10-17) -->
**The `display` section** (2026-10-17, `fixtures/media/camera_settings_display.json`),
in this order; a field the camera doesn't report, or reports without a
range, is absent or `info`:
- Each stream's picture (Reolink `GetEnc` / `SetEnc`; the ranges are the
  current main resolution's): `hdResolution` and `sdResolution` (`choice`,
  values like `"2880*1616"`; one resolution is `info`), `hdFps` / `sdFps`
  (frames a second), `hdBitrate` / `sdBitrate` (kbps), `hdKeyframe` /
  `sdKeyframe` (`number`: seconds between keyframes, where the camera says
  it can, Reolink `supportGop`). A new resolution brings its own ranges
  for both streams: the hub keeps each frame rate, bit rate and keyframe
  interval where the new resolution allows it and takes the camera's
  defaults where it doesn't, so a read after the change can show other
  values than before.
- The picture (`GetImage` / `SetImage`, where `GetAbility` lists each):
  `brightness`, `contrast`, `saturation`, `sharpness`, `hue` (`number`,
  0-255 on Reolink; the E1 Pro has no `hue`).
- The image processor (`GetIsp` / `SetIsp`): `dayNight`,
  `dayNightThreshold`, `mirror`, `flip`, `antiFlicker`, `backlight` and its
  level for the mode that uses it (`backlightLevel` while `backlight` is
  `BackLightControl`, `dynamicRangeLevel` while `DynamicRangeControl`),
  `exposure` and, while it's `Manual`, `gainMin` / `gainMax` /
  `shutterMin` / `shutterMax` (a lowest above its highest is `400`),
  `whiteBalance` and, while it's `Manual`, `redGain` / `blueGain`,
  `noiseReduction`, `hdr`, `constantFrameRate` (`toggle`: the frame rate
  stays up in low light). A level's field appears in the answer to the
  write that switches its mode on.
- The overlays (`GetOsd` / `SetOsd`): as before.

**After an encoder change** (`recordAudio`, `hdResolution`, `hdFps`,
`hdBitrate`, `hdKeyframe` and their `sd…` fields) the hub reconnects the
streams, reads the camera's `streams` again and sends the camera on the
WebSocket (`camera` message, new `width`/`height`/`fps`/`bitrateKbps`).
Live viewers stay connected and get the new picture from its first
keyframe (decoders follow the new size). Recordings in progress end at the
first frame of the new picture and go on in new files: a 24/7 minute is
cut there with no gap, an event clip ends and the next detection starts
another, a manual recording stops by itself (`recordingStopped` with
`stream_changed`), a time lapse goes on in a new clip. Cloud recording's
measured bit rate for that camera starts again from the next minute's
measurement (`GET /v1/cloud-recording`'s usage uses the encoder's new bit
rate until then).

## Detection settings

What counts as a detection, as the camera decides it: which kinds are on,
how sensitive, where in the picture, how big and for how long. Shown when
`capabilities.detectionSettings` is true (Reolink: `GetMdAlarm` /
`GetAlarm`, `GetAiAlarm` per AI type, `GetAiCfg`; ONVIF, RTSP and external
drivers: not yet, `409 unsupported`). Owners and admins read; **only the
owner writes** (a zone decides what alerts everyone gets).

### `GET /v1/cameras/{id}/detection` (owner, admin) → `DetectionSettings`
```json
{ "types": [
  { "kind": "motion", "revision": "5f0c1e2d3a4b6978",
    "sensitivity": { "value": 41, "min": 1, "max": 50 },
    "zone": { "cols": 90, "rows": 50, "cells": "0000…1111" },
    "periods": [ { "enabled": false, "start": "00:00", "end": "06:00", "sensitivity": 41 }, … ] },
  { "kind": "person", "revision": "a1b2c3d4e5f60718", "enabled": true,
    "sensitivity": { "value": 60, "min": 0, "max": 100 },
    "delay": { "value": 0, "min": 0, "max": 8 },
    "zone": { "cols": 90, "rows": 50, "cells": "…" },
    "targetSize": { "minWidth": 0, "minHeight": 0, "maxWidth": 100, "maxHeight": 100 } } ] }
```
(`fixtures/hub/detection_settings.json`, with a 12 × 6 grid.)
- `types`: one per kind the camera detects (`motion`, `person`, `vehicle`,
  `pet`); kinds the hub doesn't name yet (Reolink's `face`) aren't listed.
- Anything the camera doesn't have, or gives no range for, is absent:
  `enabled` when it can't be switched off (motion on the E1 Pro is always
  on), `delay`, `zone`, `targetSize`, `periods`.
- `sensitivity`: higher is more sensitive, whatever the camera counts
  (Reolink's motion `sensDef` counts down; the hub mirrors it in its range).
- `delay`: seconds something must stay in view before it counts ("stay
  time").
- `zone`: the camera's grid over the whole picture, `cells` row by row from
  the top left, `1` where detections count. Each kind has its own.
- `targetSize`: the smallest and largest objects that count, percent of the
  picture's width and height; a largest of 100 is no upper limit.
- `periods` (motion): times of day, in the camera's clock, with their own
  sensitivity (same range as `sensitivity`). On Reolink the alarm
  schedules are per action (recording, push, email, FTP, siren), not
  detection settings.
- `revision`: changes whenever anything of that kind changes, here or in
  another app.

### `PUT /v1/cameras/{id}/detection` (owner) `DetectionPatch` → `DetectionSettings`
One kind at a time; what's left out stays as it is
(`fixtures/hub/detection_patch.json`, `detection_patch_periods.json`):
```json
{ "kind": "person", "revision": "a1b2c3d4e5f60718", "enabled": true, "sensitivity": 70, "delay": 2,
  "zone": "0000…1111", "targetSize": { "minWidth": 5, "minHeight": 5, "maxWidth": 100, "maxHeight": 80 } }
```
`periods`, when sent, are all of them, in the order read. The hub reads the
camera again, checks `revision` against it, validates every value against
the camera's ranges, writes only what changed (unknown vendor fields kept),
and answers with everything read back. Errors: `409 setting_changed` (the
revision is stale, or the camera didn't keep the change: reload),
`400 invalid_request` (out of range, a zone of the wrong size, a period
that ends before it starts, an unknown field), `409 unsupported` (a kind or
setting the camera doesn't have), `409 camera_offline` (no answer; a write
may still have landed: reload, never replay), `403 forbidden` (not the
owner). Activity log: `cameraSettings` with detail `detection`.

## Sound detection

Sound alerts the hub hears itself in the camera's sound (2026-12-04, ADR
0117), for every brand whose stream carries sound: `sound` (a loud sound,
by level, against the room's usual quiet) and `cry` (crying, by a small
classifier on the hub). Stored on the hub per camera, off until chosen.
While a kind is on, the camera's `capabilities.detections` lists it (and
`activity` has it), so history filters, automations, pushes, mail, MQTT
and Home Assistant take it like any detection. The hub's kinds join the
camera's own: neither ends the other's events. `cry` is pushed in Home
too, `sound` follows Home and Away like motion. Nothing of the sound is
stored, logged or sent.

### `GET /v1/cameras/{id}/sound-detection` (owner, admin) → `SoundDetection`

```json
{ "loud": true, "cry": true, "sensitivity": 50 }
```

(`fixtures/hub/sound_detection.json`; `sound_detection_unavailable.json`,
`sound_detection_slow.json`; a camera listing them:
`fixtures/hub/camera_sound.json`.)

- `loud`, `cry`: each kind on or off. `sensitivity` 1..100 (50): higher
  hears softer sounds and less certain crying.
- `unavailable` (omitted when it can listen): `on_demand` (a battery
  camera, or video through the maker's cloud: its stream isn't kept
  open) or `no_video`. The choices are kept but nothing is heard.
- `cryUnavailable` (omitted when crying works): `slow` (one check takes
  over 250 ms on this hub), `no_model` (a hub built without the
  classifier), `failed`. Known once the classifier was first needed;
  loud sound still works.
- An older hub answers 404: the app hides the row.

### `PUT /v1/cameras/{id}/sound-detection` (owner, admin) `SoundDetectionPatch` → `SoundDetection`

```json
{ "cry": true, "sensitivity": 70 }
```

(`fixtures/hub/sound_detection_patch.json`.) Each field given changes;
a sensitivity outside 1..100 is `400 invalid_request`. Turning `cry` on for
the first time loads the classifier before the answer (under a second),
so the answer's `cryUnavailable` is known. Audited: each kind switched as
`soundSwitched` (`loud on`, `cry off`), a new sensitivity as camera settings.

## Privacy masks

Areas blacked out of the picture by the camera itself, so of live video,
recordings, snapshots and anything that watches them. Shown when
`capabilities.privacyMasks` is true (Reolink `GetMask`/`SetMask`). Owners
and admins read; only the owner writes.

### `GET /v1/cameras/{id}/privacy-masks` (owner, admin) → `PrivacyMasks`
```json
{ "revision": "9c8b7a6f5e4d3c2b", "enabled": true, "maxAreas": 4,
  "areas": [ { "x": 0.0, "y": 0.0, "width": 0.25, "height": 0.5 } ] }
```
(`fixtures/hub/privacy_masks.json`, `privacy_masks_off.json`.) Areas are
fractions of the picture from its top left; `maxAreas` is how many the
camera keeps. `enabled` false keeps the areas but shows the whole picture.

### `PUT /v1/cameras/{id}/privacy-masks` (owner) `PrivacyMasksPatch` → `PrivacyMasks`
The whole list (`fixtures/hub/privacy_masks_patch.json`):
```json
{ "revision": "9c8b7a6f5e4d3c2b", "enabled": true, "areas": [ { "x": 0.1, "y": 0.1, "width": 0.3, "height": 0.2 } ] }
```
Areas lie inside the picture and have a size; at most `maxAreas`. The
answer is read back: the camera's own grid may move an edge by a fraction
of a percent (an area that was already there is written as the camera had
it). The hub drops its cached pictures. Errors as for detection; activity
log detail `privacyMasks`.

## Hub zones

Motion zones, a sensitivity and privacy zones the hub applies itself, on
any camera (ADR 0112). The camera's own zones and masks are "Detection
settings" and "Privacy masks": the app opens those where the camera has
them (`capabilities.detectionSettings`, `privacyMasks`) and these
otherwise. Owners and admins read; **only the owner writes**.

### `GET /v1/cameras/{id}/hub-zones` (owner, admin) → `HubZones`
```json
{ "revision": "3f2a1b0c9d8e7f60",
  "motion": { "enabled": true, "sensitivity": 7,
              "zone": { "cols": 32, "rows": 18, "cells": "1111…0000" } },
  "privacy": { "enabled": true, "areas": [ { "x": 0.6, "y": 0.0, "width": 0.4, "height": 0.3 } ] },
  "maxPrivacyZones": 8,
  "status": { "motion": "pixels", "cpuPercent": 3.5 } }
```
(`fixtures/hub/hub_zones.json`, `hub_zones_unavailable.json`.) A camera
never set has motion zones off, sensitivity 5, every cell on and no
privacy zones.
- `motion.zone`: 32 × 18 cells over the whole picture, row by row from the
  top left, `1` where detections count. `sensitivity`: 1–10, higher sees
  smaller changes.
- `privacy.areas`: up to `maxPrivacyZones` rectangles in fractions of the
  picture. With `enabled`, every picture the hub serves or keeps of this
  camera (snapshots, event and alert pictures, clip thumbnails, mail, MQTT)
  has them painted black; a picture that can't be masked is refused, never
  sent unmasked. The `Camera` carries them as `privacyZones` for the apps
  to draw over video. **The video itself, live and recorded, still holds
  them**: downloads, exports and time lapses show them.
- `status` (read-only, not in `revision`): `motion` is `off`, `positions`
  (boxes are filtered), `pixels` (the hub decodes every frame of the sub
  stream), `keyframes` (keyframes only: the hub can't afford more) or
  `unavailable` with a `reason`: `h265`, `battery`, `on_demand`,
  `no_stream`, `no_decoder`; detections then pass unfiltered. `cpuPercent`:
  the detector's measured share of one core.

**What counts with motion zones on** (`camstead_core::hub_zones::filter`):
- A kind with boxes (below): only while a box counts — its bottom centre
  on a cell that's on, or a quarter of it over such cells — and never from
  under a privacy zone.
- No boxes, the hub's detector running: motion is the hub's own; a person,
  vehicle or pet counts when the hub saw motion in the zone within 3 s, and
  stays until the camera ends it.
- A doorbell press and crying are never filtered.
- Otherwise the camera's detections as they come.

### `PUT /v1/cameras/{id}/hub-zones` (owner) `HubZonesPatch` → `HubZones`
`motion`, `privacy` or both, each whole; a part left out stays
(`fixtures/hub/hub_zones_patch.json`, `hub_zones_patch_privacy.json`).
Errors: `409 setting_changed` (a stale `revision`), `400 invalid_request`
(a grid that isn't 32 × 18 of `0`/`1`, a sensitivity outside 1–10, more
than 8 areas, an area outside the picture). The hub drops its cached
pictures. Activity log: `cameraSettings` with detail `hubZones`.

### Boxes (`Position`)

Where a detection is, from any source: the camera's events (Dahua's IVS
boxes, `DriverEvent::Positions`), a camera's analytics metadata, or the
hub's own detectors (`CameraManager::report_positions(id, source,
positions)`). Not an API route: the shape every source gives the filter
(`fixtures/hub/positions.json`):
```json
[ { "kind": "person", "x": 1200, "y": 2500, "width": 900, "height": 4300, "score": 87 } ]
```
- `x`, `y`, `width`, `height`: 0–10,000 of the picture's width and height
  from its top left; `x + width` and `y + height` at most 10,000.
- `kind`: a detection kind; `score`: percent, when the source says.
- A list is every box of that source now; an empty list clears its boxes.
  The camera's are held while the camera holds their kind; another
  source's count for 2 s after it sent them (send them again while the
  object is seen). Boxes of a kind make that kind active by themselves
  when they count (a hub detector's boxes are its detections).

## Email alerts and FTP uploads

What a camera mails and uploads by itself (Reolink `GetEmailV20` /
`SetEmailV20` / `TestEmail`, `GetFtpV20` / `SetFtpV20` / `TestFtp`), and the
hub's own mail for cameras that can't. Shown when `capabilities.cameraEmail`
/ `capabilities.cameraFtp` are true (ONVIF, RTSP and external drivers: not
yet, `409 unsupported`); any camera can use the hub's own mail.

- **Passwords are write-only.** They are never in a reply or a log; replies
  say `hasPassword`. A patch's `password` replaces it, `""` clears it, and
  leaving it out keeps it.
- **A camera can mask what it shows** (`masked: true`; Reolink reads its
  login and addresses back as `ca**ra@…`): such a field is only replaced,
  never written back as shown. Left out of a patch (or `null` in
  `recipients`), it stays as it is.
- Like detection settings, each reply has a `revision`; a write is checked
  against a fresh read (`409 setting_changed` when it's stale), validated
  against the camera's choices, sends only what changed, and answers with
  everything read back.
- **Schedules** (`schedule`) are one week per trigger: `hours` is 168
  characters, `1` where it's on, Sunday 00:00 first, in the camera's own
  clock. Triggers: `motion`, `person`, `vehicle`, `pet`, and `timer` (around
  the clock, FTP only). A patch's `schedule` lists the weeks it changes.
- **Tests** check what's saved (Save first): the camera mails or uploads its
  test with its own saved login. `TestOutcome`: `{"ok": true}` or
  `{"ok": false, "reason": "…"}` with `unreachable`, `tls`, `login`,
  `refused` or `failed` (`fixtures/hub/test_outcome.json`,
  `test_outcome_failed.json`). A camera that doesn't answer is `409
  camera_offline` (a test can take up to a minute).
- Owners and admins read a camera's; **only the owner** changes them or
  sends a test. The hub's own mail is the owner's alone. Activity log:
  `cameraSettings` with detail `email` or `ftp`, and `emailSaved` (`on` |
  `off`).

### `GET /v1/cameras/{id}/email` (owner, admin) → `CameraEmail`
```json
{ "revision": "3f2a9c1e5b7d4a60", "enabled": true, "server": "smtp.example.com", "port": 587, "tls": true,
  "username": "ca**ra@example.com", "hasPassword": true, "senderName": "Front Door",
  "recipients": ["o***r@example.com", "", ""],
  "attachment": "picture", "attachments": ["none", "picture", "video"],
  "intervalSeconds": 300, "intervals": [30, 60, 300, 600, 1800],
  "schedule": [ { "trigger": "motion", "hours": "1111…" }, { "trigger": "person", "hours": "…" } ],
  "masked": true }
```
(`fixtures/hub/camera_email.json`.)
- `tls`: encrypted (the E1 Pro: STARTTLS on a plain port).
- `username`: the sender's address, also the login. `senderName`: the name
  mails come from.
- `recipients`: one per slot the camera has (3 on Reolink), `""` empty.
- `attachment`: what alert mails carry, one of `attachments`; `null` when
  the camera's choice isn't one the hub names.
- `intervalSeconds`: at most one mail this often, one of `intervals`.

### `PUT /v1/cameras/{id}/email` (owner) `CameraEmailPatch` → `CameraEmail`
```json
{ "revision": "3f2a9c1e5b7d4a60", "enabled": true, "tls": true, "password": "…",
  "recipients": [null, "family@example.com", ""], "attachment": "video", "intervalSeconds": 60,
  "schedule": [ { "trigger": "pet", "hours": "…" } ] }
```
(`fixtures/hub/camera_email_patch.json`.) `recipients`: one per slot, an
address, `""` to empty it, `null` to keep it. Turning mail on needs a
server. Errors: `400 invalid_request` (a host that isn't one, a recipient
that isn't an address, a line break in any field, a choice the camera
doesn't offer, a week that isn't 168 hours), `409 unsupported` (a trigger
the camera doesn't have), `409 setting_changed`, `409 camera_offline` (a
write may still have landed: reload, never replay).

### `POST /v1/cameras/{id}/email/test` (owner) → `TestOutcome`
The camera's own test mail, with what it has saved. `400` without a server
or a recipient.

### `GET /v1/cameras/{id}/ftp` (owner, admin) → `CameraFtp`
```json
{ "revision": "a17c3e9b20d45f81", "enabled": true, "server": "nas.example.com", "port": 21,
  "security": "ftps", "securities": ["ftp", "ftps"], "transfer": "passive", "anonymous": false,
  "username": "ca**ra", "hasPassword": true, "folder": "cameras/front-door",
  "stream": "sub", "streams": ["main", "sub"],
  "content": "videoAndPictures", "contents": ["videoAndPictures", "video", "pictures"],
  "pictureIntervalSeconds": 60, "pictureIntervals": [2, 5, 10, 15, 30, 60, 300, 600, 1800],
  "schedule": [ { "trigger": "motion", "hours": "…" }, { "trigger": "timer", "hours": "…" } ],
  "masked": true }
```
(`fixtures/hub/camera_ftp.json`.)
- `security`: `ftps` (explicit TLS only) or `ftp` (plain: the login crosses
  the network unencrypted), one of `securities` (Reolink: `onlyFtps`).
- `transfer`: `auto`, `active` or `passive`.
- `folder`: on the server, `a/b` (no leading or trailing `/`, no `..`). A
  Reolink camera may also make dated folders under it (its own setting).
- `stream` (`main` | `sub`, one of `streams`) and `content` (one of
  `contents`): what the camera uploads; `pictures` alone have no stream.
  `pictureIntervalSeconds`: a picture this often while pictures upload.
- `schedule`: which detections upload; `timer` uploads around the clock.
- **`cloudRecording: true`** (`fixtures/hub/camera_ftp_cloud_recording.json`):
  the camera has one FTP destination, and Camstead's cloud recording uses
  it (Phone only, ADR 0034). Until the plan ends, `PUT` and the test answer
  `409 ftp_in_use`.

### `PUT /v1/cameras/{id}/ftp` (owner) `CameraFtpPatch` → `CameraFtp`
```json
{ "revision": "a17c3e9b20d45f81", "security": "ftps", "username": "front-door", "password": "…",
  "folder": "cameras/porch", "content": "video", "stream": "main",
  "schedule": [ { "trigger": "timer", "hours": "…" } ] }
```
(`fixtures/hub/camera_ftp_patch.json`.) Errors as for email, and `409
ftp_in_use`.

### `POST /v1/cameras/{id}/ftp/test` (owner) → `TestOutcome`
The camera uploads its test file (Reolink: a small `.txt`) with what it has
saved. `400` without a server, `409 ftp_in_use`.

### Cloud recording and the camera's one FTP destination (Phone only)
- While cloud recording uses the camera's FTP, `GET …/ftp` says
  `cloudRecording: true` and nothing can change it there.
- Cloud recording never replaces the owner's own upload: while the camera's
  FTP is on with a server it didn't set, the plan waits, and `GET
  /v1/cloud-recording` gives that camera `upload.lastError` "the camera
  uploads to its owner's FTP server: turn that off to record to the cloud".
  The app asks first ("Replace your FTP upload?"), then turns the owner's
  upload off (`PUT …/ftp` with `enabled: false`); the hub then sets the
  camera at once.
- When the plan ends the hub clears what it set (off, no server, no login);
  the owner's own server isn't put back (the camera never gave its password).

### `GET /v1/hub/email` (owner) → `HubEmail`
### `PUT /v1/hub/email` (owner) `HubEmailRequest` → `HubEmail`
### `POST /v1/hub/email/test` (owner) → `TestOutcome`
The hub mails alerts itself, for any camera (`fixtures/hub/hub_email.json`):
```json
{ "available": true, "enabled": true, "server": "smtp.example.com", "port": 465, "security": "tls",
  "username": "hub@example.com", "hasPassword": true, "from": "hub@example.com",
  "recipients": ["me@example.com", "family@example.com"], "intervalSeconds": 300, "picture": true,
  "quietHours": { "days": ["mon", "tue", "wed", "thu", "fri"], "start": "23:00", "end": "07:00", "timeZone": "Europe/Lisbon" },
  "cameras": [ { "cameraId": "0192…", "kinds": ["person", "visitor"] } ],
  "lastSentAt": "2026-10-17T19:04:31.000Z", "lastError": null }
```
- `security`: `tls` (TLS from the first byte, 465), `starttls` (required,
  587) or `none` (no encryption; a login then only to a server on the home
  network: a private or loopback address, `localhost`, `.local`, `.lan`,
  `.home.arpa`). Certificates are checked against Mozilla's roots.
- `username` empty: the server takes mail without a login. `from` is the
  sender; up to 5 `recipients`.
- **When:** the alerts the hub pushes (Away mode; a doorbell ring in any
  mode), for the `cameras` and `kinds` listed; none in `quietHours` (the
  same rules as a device's, in its own time zone) except doorbell rings.
- **How often:** one mail per camera every `intervalSeconds` (30, 60, 300,
  600, 1800 or 3600), and at most 20 a minute and 500 a day in all, like
  pushes through the relay. A test counts too, at most one every 10 s.
- `picture`: the event's picture attached, when it comes within 10 s.
- `lastSentAt` / `lastError` (a `TestOutcome` reason): the last alert mail,
  kept until the hub restarts.
- `available` false (`fixtures/hub/hub_email_phone_only.json`): the hub
  inside the app in Phone only, which runs only while the app does. `PUT`
  and the test then answer `409 unsupported`; cameras that mail by
  themselves still can.
- The request (`fixtures/hub/hub_email_request.json`) is the whole settings
  with an optional write-only `password`. `400 invalid_request` for a host
  or an address that isn't one, a line break in a header field, on with no
  server, sender or recipient, an unknown camera or one twice, quiet hours
  that can't be read, a login without encryption off the home network.
- The SMTP password is kept with the settings in the hub's database (`meta`
  `hub_email`, 0600, in backups), like camera passwords; it never leaves
  except to the mail server. A removed camera is dropped from `cameras`.

## PTZ presets, guard and patrol

<!-- PTZ presets, guard, patrol, calibration (2026-10-17) -->
Saved positions, the position a camera goes back to, and tours between
presets, as the camera has them (`capabilities.ptz`). Reolink:
`GetPtzPreset`/`SetPtzPreset`, `GetPtzGuard`/`SetPtzGuard`,
`GetPtzPatrol`/`SetPtzPatrol` and `PtzCtrl`, `PtzCheck`. ONVIF (ADR 0051):
`GetPresets`, `SetPreset`, `RemovePreset`, `GotoPreset`, and the home
position as the guard (`GotoHomePosition`, `SetHomePosition`, where the
camera's PTZ node says `HomeSupported`); no patrol. RTSP and external
drivers: `409 unsupported` (external drivers can go to a preset by
number). Going to a preset or the guard position is `POST …/ptz`
(above).

ONVIF names presets by a token the camera chooses. Its `id` here is the
token when that's a plain number (`"3"` is 3), else a number made from
the token, 2³¹ or more, the same for as long as the preset lives.
`maxPresets` is the camera's `MaximumNumberOfPresets`, `maxNameLength`
32.

**Who:** owners, admins and members read the presets (to go to one);
owners and admins change presets, the guard and the patrol, and
calibrate, like the camera's other settings (they change the camera for
everyone, but not what alerts anyone gets or what's hidden: detection
and masks stay the owner's). Activity log: `cameraSettings` with detail
`ptzPresets`, `ptzGuard`, `ptzPatrol` or `ptzCalibrate`.

### `GET /v1/cameras/{id}/ptz/presets` (owner, admin, member) → `PtzPresets`
```json
{ "presets": [ { "id": 0, "name": "Front door" }, { "id": 3, "name": "Sofa" } ],
  "maxPresets": 64, "maxNameLength": 31 }
```
(`fixtures/hub/ptz_presets.json`.) `id` is what `{"action":"preset"}`
goes to; `maxNameLength` is in bytes (UTF-8).

### `POST /v1/cameras/{id}/ptz/presets` (owner, admin) `PresetRequest` → `201 PtzPreset`
`{ "name": "Front door" }` (`fixtures/hub/preset_request.json`): saves
where the camera points now as a new preset, in the camera's first free
slot. The name is trimmed: not empty, one line, at most `maxNameLength`
bytes. `400 invalid_request` for a bad name or a camera with every slot
taken.

### `PATCH /v1/cameras/{id}/ptz/presets/{presetId}` (owner, admin) `PresetRequest` → `PtzPreset`
A new name; the position stays. A Reolink or ONVIF camera saves a
preset's name with the position it's at, so **the camera first turns to
the preset** and renames it once it stopped (up to ~25 s; the app waits
60 s). It stays there.

### `DELETE /v1/cameras/{id}/ptz/presets/{presetId}` (owner, admin) → `204`
`400 invalid_request` for a preset that isn't saved.

### `GET /v1/cameras/{id}/ptz/guard` (owner, admin) → `PtzGuard`
```json
{ "revision": "3f9a0c1d2e4b5a67", "enabled": true, "set": true,
  "returnAfter": { "value": 60, "min": 10, "max": 300 } }
```
(`fixtures/hub/ptz_guard.json`.) `set`: a guard position is saved;
`enabled`: the camera goes back to it by itself after `returnAfter`
seconds without a move.

An ONVIF camera's home position (`fixtures/hub/ptz_guard_home.json`):
`set` true, `enabled` false and `returnAfter` 0 to 0. It is there to set
(`setHere`) and to go to; ONVIF has no return by itself, so `enabled`
true answers `400 invalid_request`, and the app shows no switch for it.

### `PUT /v1/cameras/{id}/ptz/guard` (owner, admin) `GuardPatch` → `PtzGuard`
```json
{ "revision": "3f9a0c1d2e4b5a67", "enabled": true, "returnAfter": 120, "setHere": true }
```
(`fixtures/hub/guard_patch.json`.) What's left out stays; `setHere` saves
the current position as the guard position. Switching it on needs a
position (`set`, or `setHere`): else `400 invalid_request`. A Reolink
camera can't forget a saved guard position (only switch it off).

### `GET /v1/cameras/{id}/ptz/patrol` (owner, admin) → `PtzPatrol`
```json
{ "revision": "a0b1c2d3e4f50617", "running": false,
  "stops": [ { "preset": 0, "dwellSeconds": 10, "speed": 32 }, { "preset": 3, "dwellSeconds": 5, "speed": 20 } ],
  "dwell": { "min": 1, "max": 300 }, "speed": { "min": 1, "max": 64 } }
```
(`fixtures/hub/ptz_patrol.json`.) The camera tours its stops in order,
waiting `dwellSeconds` at each. Reolink: the camera's first patrol (its
"cruise").

### `PUT /v1/cameras/{id}/ptz/patrol` (owner, admin) `PatrolPatch` → `PtzPatrol`
```json
{ "revision": "a0b1c2d3e4f50617", "stops": [ … ], "running": true }
```
(`fixtures/hub/patrol_patch.json`.) `stops`, when sent, are all of them
(none: no patrol): saved presets, each once, with dwell and speed in
range. `running` starts or stops the tour (two stops at least).

### `POST /v1/cameras/{id}/ptz/calibrate` (owner, admin) → `204`
The camera recalibrates its motors: it turns to its limits and back
(Reolink `PtzCheck`). `capabilities.ptz.calibrate`, else `409 unsupported`.

**Tracking** (`capabilities.ptz.tracking`): the camera follows a person
or pet it detects. Its switch (`autoTracking`) and times (`trackingStop`,
`trackingLost`) are the `tracking` camera settings section (Reolink
`GetAiCfg`'s `bSmartTrack`).

All of these: errors as for detection settings (`409 setting_changed`
for a stale `revision`, `409 camera_offline`: a write may have landed,
reload, never replay); `409 privacy` to save a position or start a tour
while privacy mode is on.

## Siren settings

<!-- siren settings (2026-10-17) -->
Whether the camera sounds its siren on its own alarms, which detections
do and when, its volume, and how many times it plays when someone sounds
it. **Reading and writing them never sounds the siren** (Reolink:
`GetAudioAlarmV20`/`SetAudioAlarmV20`, or `GetAudioAlarm` for the switch
alone on older firmware, and `GetAudioCfg`/`SetAudioCfg`; never
`AudioAlarmPlay`). Owners and admins read and change them (they're
camera settings, and the siren button is the members' too); activity log
detail `sirenSettings`.

### `GET /v1/cameras/{id}/siren-settings` (owner, admin) → `SirenSettings`
```json
{ "revision": "7e6d5c4b3a291807", "enabled": false,
  "volume": { "value": 90, "min": 0, "max": 100 },
  "schedule": [ { "kind": "motion", "hours": "1111…(168)" }, { "kind": "person", "hours": "0000…111111" }, { "kind": "pet", "hours": "…" } ],
  "plays": { "value": 2, "min": 1, "max": 10 } }
```
(`fixtures/hub/siren_settings.json`; a camera with a siren but no settings
of its own: `siren_settings_hub_only.json`.)
- Every camera with `capabilities.siren` answers; `enabled`, `volume` and
  `schedule` only with `capabilities.sirenSettings`.
- `enabled`: the camera sounds it on its own alarms.
- `volume`: the camera's speaker, so talk and the camera's sounds too
  (the `sounds` section's `speakerVolume`).
- `schedule`: for each detection that can sound it (`motion`, `person`,
  `vehicle`, `pet`), the hours of the week it does, in the camera's clock:
  168 characters, `1` where it does, Sunday 00:00 first.
- `plays`: the hub's own setting, per camera: how many times it plays
  (about 5 s each) when `POST …/siren` gives no duration.

### `PUT /v1/cameras/{id}/siren-settings` (owner, admin) `SirenPatch` → `SirenSettings`
```json
{ "revision": "7e6d5c4b3a291807", "volume": 70, "schedule": [ { "kind": "person", "hours": "…" } ], "plays": 3 }
```
(`fixtures/hub/siren_patch.json`.) What's left out stays; `schedule` lists
only the detections that change. Errors as for detection settings
(`409 unsupported` for a detection that can't sound it or a setting the
camera doesn't have).

## Light settings

<!-- light settings (2026-10-17) -->
The floodlight's own settings (`capabilities.lightSettings`): brightness,
when it comes on by itself, which detections switch it on and for how
long. Switching it on now is `PUT …/light` (above). Reolink:
`GetWhiteLed`/`SetWhiteLed` (brightness, mode, `LightingSchedule`,
`wlAiDetectType`) and the Baichuan floodlight task (cmds 289/290: the
on-time after a detection). Owners and admins; activity log detail
`lightSettings`.

### `GET /v1/cameras/{id}/light-settings` (owner, admin) → `LightSettings`
```json
{ "revision": "5a4b3c2d1e0f9a8b", "brightness": { "value": 85, "min": 0, "max": 100 },
  "mode": "motion", "modes": ["off", "motion", "night", "schedule"],
  "schedule": { "start": "18:00", "end": "06:00" },
  "triggers": [ { "kind": "person", "on": true }, { "kind": "pet", "on": false } ],
  "duration": { "value": 180, "min": 30, "max": 900 } }
```
(`fixtures/hub/light_settings.json`.)
- `mode`: `off` (only by hand), `motion` (at night, when a `triggers`
  detection happens, for `duration` seconds), `night` (whenever night
  vision is on), `schedule` (from `schedule.start` to `.end`, the camera's
  clock, past midnight when the end is earlier), or `other` (a mode set
  in another app; never written). `modes`: what the camera offers
  (Reolink: `supportFLKeepOn` for `night`, `supportFLSchedule` for
  `schedule`, and the mode it's in).
- What the camera doesn't have is absent.

### `PUT /v1/cameras/{id}/light-settings` (owner, admin) `LightSettingsPatch` → `LightSettings`
```json
{ "revision": "5a4b3c2d1e0f9a8b", "mode": "schedule", "schedule": { "start": "22:30", "end": "05:00" },
  "triggers": [ { "kind": "pet", "on": true } ], "duration": 60, "brightness": 100 }
```
(`fixtures/hub/light_settings_patch.json`.) What's left out stays;
`triggers` lists only those that change. Errors as for detection settings.

## Video codec

<!-- ONVIF v2 (2026-10-18, ADR 0051) -->
What the camera's video encoders send, and a switch from H.265 to H.264
(phones play H.264 everywhere). Shown when `capabilities.codecSwitch` is
true; else `409 unsupported`. ONVIF: the encoders as Media 2 lists them
(Media 1 where the camera has no Media 2), `GetVideoEncoderConfigurationOptions`
and `SetVideoEncoderConfiguration`. Hikvision (ADR 0053): the main and sub
streams, each `StreamingChannel` and its capabilities; a switch sets
`videoCodecType` to H.264 with Smart Codec (H.265+) and SVC off, the rest
of the stream as it was. Dahua (ADR 0054): the main and each
switched-on extra stream of the `Encode` table, what each takes from
`encode.cgi?action=getConfigCaps`, and one `setConfig` that sets H.264
with the Main profile and keeps size and rates. Xiongmai (ADR 0057): the
main and extra encoders of `Simplify.Encode`, what each takes from
`EncodeCapability`, and the device's own table written back with only
`Compression` set to H.264. Owners and admins read it; **only the
owner switches** (the camera's own recordings, and any other app watching
it, change too). Activity log: `cameraSettings` with detail `codec`.

### `GET /v1/cameras/{id}/codec` (owner, admin) → `CameraCodec`
```json
{ "encoders": [
    { "codec": "h265", "width": 2560, "height": 1440, "fps": 20, "codecs": ["h264", "h265"] },
    { "codec": "h264", "width": 640, "height": 360, "fps": 20, "codecs": [], "stream": "main" } ],
  "canSwitch": true }
```
(`fixtures/hub/camera_codec.json`.) Encoders largest first, one entry
each (profiles can share one). `codec`: `h264`, `h265`, `jpeg` or
`unknown`; `codecs`: what an H.265 encoder can send instead, as the
camera lists it (empty for the others); `stream`: the hub's stream that
comes from it, left out when none does. `canSwitch`: an H.265 encoder can
send H.264. Here the hub streams the small H.264 encoder until the
switch.

### `PUT /v1/cameras/{id}/codec` (owner) `CodecRequest` → `CameraCodec`
`{ "codec": "h264" }` (`fixtures/hub/codec_request.json`; another codec
is `400 invalid_request`). Every H.265 encoder that can send H.264 is
switched to it: the same size where H.264 takes it (else the largest it
takes that's no bigger), the frame rate and bit rate within its ranges,
the same time between keyframes, High, then Main profile. The answer is
the encoders read back (`fixtures/hub/camera_codec_h264.json`). The
camera's streams start again, and a moment later (~5 s) the hub reads the
camera again: its streams can come from other encoders now, and `camera`
on the WebSocket has them, with `codecSwitch` gone. `409 camera_offline`
when the camera doesn't answer in time (reload to check, never resend);
`409 unsupported` when nothing is left to switch, or the camera's login
may not change its encoders.

<!-- media and storage (2026-10-17) -->
## The camera's card

The camera's own card: whether one is in and usable, its space, what the
camera does when it's full, which streams it records, and a format.
Shown when `capabilities.card` is true (Reolink: `GetHddInfo`,
`GetRecV20`'s `overwrite`, `Format`; a camera on its own; others `409
unsupported`). Owners and admins read and change the settings; **only the
owner formats**. Its recordings are under "SD card recordings", its week
under "The card's recording schedule".

### `GET /v1/cameras/{id}/card` (owner, admin) → `CameraCard`
```json
{ "revision": "7944e56469dd2829", "state": "ready", "capacityMib": 488095, "freeMib": 304570,
  "overwrite": true, "streams": ["main", "sub"] }
```
(`fixtures/media/camera_card.json`, `camera_card_unformatted.json`,
`camera_card_none.json`.)
- `state`: `ready` (it records), `unformatted` (a new card, or one from
  another device: nothing is recorded until it's formatted), `unmounted`
  (in, but the camera can't use it), `none` (no card; `capacityMib` and
  `freeMib` absent).
- `capacityMib`, `freeMib`: MiB.
- `overwrite`: when the card is full the camera deletes its oldest
  recordings (true) or stops recording (false); absent when it has no
  such setting.
- `streams`: what it records to the card (Reolink: both, with no setting).
- `revision`: names the card and its settings, not its free space (which
  changes with every recording).

### `PUT /v1/cameras/{id}/card` (owner, admin) `CardPatch` → `CameraCard`
`{ "revision": "…", "overwrite": false }` (`fixtures/media/card_patch.json`).
Errors as for detection settings; activity log `cameraSettings` with detail
`card`.

### `POST /v1/cameras/{id}/card/format` (owner) `FormatRequest` → `CameraCard`
`{ "revision": "…" }` (`fixtures/media/format_request.json`): the card the
owner saw. **Every recording on the card is erased.** The app asks twice,
saying so. The hub reads the card again and refuses `409 setting_changed`
when it's another card or its settings changed, `409 unsupported` with no
card; then formats it (Reolink: up to 2 minutes for an answer) and answers
with the card read again once it's mounted (up to a minute more). The
hub forgets what it had read of the card's recordings (History → Day's
card lane, the recordings screen). No answer is `409 camera_offline`: it
may still be formatting; reload, never repeat. `403` for anyone but the
owner. Activity log `cardFormatted`.

## Sounds

The camera's sounds: its volumes as it reports them, a doorbell's button
sound, the tunes a Reolink Home Hub or NVR plays for it, and a doorbell's
chimes. Shown when `capabilities.sounds` is true (Reolink: `GetAudioCfg` /
`SetAudioCfg`, `GetDeviceAudioCfg` / `SetDeviceAudioCfg`, the chimes'
`GetDingDongList`, `DingDongOpt` and Baichuan 486 / 487). Owners and admins.
**Nothing here plays a sound**: the hub never sends a test play (Reolink
`AudioAlarmPlay`, `QuickReplyPlay`, a chime's ring); changing a volume or a
tune is silent.

### `GET /v1/cameras/{id}/sounds` (owner, admin) → `CameraSounds`
```json
{ "revision": "3be8b1b48b7b0b50",
  "volumes": [ { "kind": "speaker", "value": 90, "min": 0, "max": 100 }, { "kind": "talk", "value": 80, "min": 0, "max": 100 } ],
  "doorbellButton": true,
  "tunes": [ { "event": "alarm", "tune": "alarm" }, { "event": "visitor", "tune": "citybird" } ],
  "chimes": [ { "id": 3, "name": "Hall", "online": true, "volume": { "value": 3, "min": 0, "max": 4 }, "led": true,
                "tunes": [ { "kind": "visitor", "tune": "pianokey" }, { "kind": "motion", "tune": null } ] } ] }
```
(`fixtures/media/camera_sounds.json`; the E1 Pro's, its speaker only:
`camera_sounds_speaker.json`.) Everything the camera hasn't got is absent.
- `volumes[].kind`: `speaker` (the camera's speaker: siren, talk and other
  sounds; the same level as the siren settings' `volume`), `talk` (the
  voice from the app and quick replies), `doorbell` (a doorbell's own
  sound), `alarm` and `message` (a Home Hub's or NVR's alarm and spoken
  prompts). Each with the camera's range.
- `doorbellButton`: the doorbell plays its own sound when pressed.
- `tunes`: what a Home Hub or NVR plays for this camera's `alarm`s and, for
  a doorbell, its `visitor` presses. Choices: `alarm` (the siren's sound)
  and the melodies `citybird`, `originaltune`, `pianokey`, `loop`,
  `attraction`, `hophop`, `goodday`, `operetta`, `moonlight`,
  `waybackhome`.
- `chimes`: Reolink chimes paired with the doorbell. `online` false: shown,
  not changeable. `volume` (0-4 on Reolink), `led`, and per detection kind
  it rings for, a melody or `null` (silent for that).

### `PUT /v1/cameras/{id}/sounds` (owner, admin) `SoundsPatch` → `CameraSounds`
What's left out stays as it is (`fixtures/media/sounds_patch.json`):
```json
{ "revision": "3be8b1b48b7b0b50", "volumes": { "speaker": 55, "talk": 75 }, "doorbellButton": false,
  "tunes": [ { "event": "visitor", "tune": "goodday" } ],
  "chimes": [ { "id": 3, "volume": 2, "led": false, "tunes": [ { "kind": "motion", "tune": "loop" }, { "kind": "visitor", "tune": null } ] } ] }
```
`volumes` names only the levels that change, `tunes` the events, a chime's
`tunes` the kinds. The hub reads the camera again, checks `revision`,
validates against the ranges, writes only what changed and answers with
what it reads back. Errors: `400 invalid_request` (out of range, an event
or kind twice, `alarm` for a chime, an offline or unknown chime), `409
unsupported` (something the camera hasn't got), `409 setting_changed`,
`409 camera_offline` (reload, never replay). Activity log `cameraSettings`
with detail `sounds`.

## Camera administration

<!-- camera administration (2026-10-17, ADR 0041) -->
The camera's own users and passwords, its time zone and clock, its
firmware, restarting it and resetting it (`capabilities.admin`: `users`,
`time`, `firmware`, `restart`, `factoryReset`;
`fixtures/hub/camera_admin.json`). Owners and admins read them; only the
owner changes them. Reolink: a camera on its own (an NVR's or Home Hub's
belong to the recorder). Passwords are write-only: no reply carries one,
and the hub logs none. Every write is in the activity log (`cameraSettings`,
details `userAdded`, `userPassword`, `userDeleted`, `secured`, `time`,
`timeSync`, `firmwareCheck`, `firmware`, `restart`, `factoryReset`,
`network`; the hub's own `moved` and `found`).

### `GET /v1/cameras/{id}/users` (owner, admin) → `CameraUsers`
```json
{ "users": [ { "name": "admin", "level": "admin", "hub": true }, { "name": "family", "level": "guest" } ],
  "levels": ["admin", "guest"], "nameLength": { "min": 1, "max": 31 },
  "passwordLength": { "min": 6, "max": 31 }, "factoryPassword": true }
```
(`fixtures/hub/camera_users.json`.)
- `hub`: the account the hub logs in with. It is never deleted, and its
  password changes only through `POST …/secure`.
- `factoryPassword`: the hub logs in with the camera's factory password
  (none): the app offers "Secure this camera". Absent when false.
- Reolink: `GetUser` (with ranges). Levels `admin` (everything) and
  `guest` (watch only).

### `POST /v1/cameras/{id}/users` (owner) `NewCameraUser` → `201 CameraUsers`
```json
{ "name": "family", "password": "…", "level": "guest" }
```
(`fixtures/hub/new_camera_user.json`.) A name of letters, digits, `.`, `_`
or `-` that no user has (names compare without case), a level from
`levels`, a password of printable characters without spaces within
`passwordLength`; `400 invalid_request` otherwise. Reolink: `AddUser`.

### `PUT /v1/cameras/{id}/users/{name}/password` (owner) `PasswordRequest` → `204`
```json
{ "password": "…" }
```
(`fixtures/hub/password_request.json`.) Another user's password.
`409 hub_login` for the hub's own login; `404` for no such user. Reolink:
`ModifyUser` with `newPassword` (the E1 Pro answers `-4 param error` to the
`password` older guides name; the driver tries both).

### `DELETE /v1/cameras/{id}/users/{name}` (owner) → `CameraUsers`
`409 hub_login` for the hub's login, `409 last_admin` for the only admin.
Reolink: `DelUser`.

### `POST /v1/cameras/{id}/secure` (owner) → `CameraUsers`
"Secure this camera": the hub sets a strong password on its own login.
1. It makes 24 letters and digits (at least one capital, small letter and
   digit) from its randomness source, within the camera's length.
2. It keeps them in its database *beside* the old password (a pending
   password), so a hub that stops from here on still knows both.
3. It sets them on the camera (Reolink: `ModifyUser` with `oldPassword`
   and `newPassword` on its own user).
4. It logs in afresh (a new Baichuan and HTTPS session, never one already
   open) and checks the camera's serial.
5. Only then is the new password the camera's in the database, and the
   camera's connection starts again with it.

All or nothing: when the camera refuses it, or the new one doesn't log in
(the hub puts the old one back), the old password stays: `409
secure_failed` (or the camera's own error). When neither works (the
camera dropped off), both stay and the hub tries again until one does,
also after a restart (`409 camera_offline`). `409 camera_offline` too when
the camera isn't online, `409 busy` while another change to it runs. The
password is never shown; a camera whose hub is gone is reset to get in.
In Phone only the same happens in the hub inside the app, which keeps
camera passwords in the app's private storage (ADR 0018), sealed with a
key the phone's Keychain or Keystore holds (ADR 0044).

### `GET /v1/cameras/{id}/time` (owner, admin) → `CameraTime`
```json
{ "revision": "5f2c0d8e9a1b3c4d", "utcOffsetMinutes": -300, "offsets": { "min": -720, "max": 780 },
  "dst": { "enabled": true, "offsetMinutes": 60,
           "start": { "month": 3, "week": 2, "weekday": 0, "hour": 2, "minute": 0 },
           "end": { "month": 11, "week": 1, "weekday": 0, "hour": 2, "minute": 0 } },
  "dstOffsets": [60, 120], "hourFormat": "12h", "dateFormat": "MDY", "dateFormats": ["MDY", "YMD", "DMY"],
  "localTime": "2026-10-17T17:34:10", "dstNow": true, "driftSeconds": -2, "ntp": true }
```
(`fixtures/hub/camera_time.json`, `camera_time_bare.json`.)
- `utcOffsetMinutes`: standard time, minutes east of UTC (Reolink's
  `timeZone` is seconds *west*: 28800 is UTC-8).
- `dst`: when it starts and ends: the `week`th `weekday` (0 Sunday) of
  `month`, week 5 the last, at `hour:minute` local time (standard time for
  the start, summer time for the end, as POSIX zones).
- `hourFormat` `24h` | `12h`, `dateFormat` `DMY` | `MDY` | `YMD`: on the
  camera's picture. What the camera hasn't got is absent.
- `localTime`: the camera's clock as read; `driftSeconds`: it minus what it
  should say by the hub's clock in the camera's zone (positive: fast);
  `dstNow`: the camera says summer time is on; `ntp`: it sets its clock
  from a time server (the `time` settings section). None of these four are
  in the revision.
<!-- camera time from the hub (2026-10-17, ADR 0043) -->
- `follows`: the hub keeps this camera's zone, summer time and clock in
  step with its own zone ("Camera time from the hub" below;
  `fixtures/hub/camera_time_follows.json`):
  `{ "timeZone": "America/New_York", "state": "inStep" }`, `state` and
  `reason` as in `CameraTimeSync`. Absent when it doesn't (switched off,
  the hub doesn't know its zone yet, older hubs). Not in the revision.

### `PUT /v1/cameras/{id}/time` (owner) `CameraTimePatch` → `CameraTime`
```json
{ "revision": "5f2c0d8e9a1b3c4d", "zone": "America/New_York", "hourFormat": "24h" }
```
(`fixtures/hub/camera_time_patch.json`, `camera_time_patch_rules.json`.)
`zone` (an IANA name) sets the offset and this year's daylight saving rule
from the hub's time zone database; or `utcOffsetMinutes` (whole quarter
hours) and `dst` by hand, not both. Every write also sets the camera's
clock from the hub's. Reolink `SetTime` reads the clock's fields in the
zone the camera had *before* the write (checked on the E1 Pro), so the
driver sends the hub's time in that zone. Errors as for detection settings.
While the camera `follows` the hub, `zone`, `utcOffsetMinutes` and `dst`
answer `409 follows_hub` (the hub would put them back); the formats still
change. Switch "Camera time from the hub" off first.

### `POST /v1/cameras/{id}/time/sync` (owner) → `CameraTime`
The camera's clock from the hub's, its settings as they are.

### `GET /v1/cameras/{id}/firmware` (owner, admin) → `Firmware`
```json
{ "version": "v3.1.0.4417_2412122130", "buildDate": "2412122130", "hardware": "IPC_NT1NA45MP",
  "model": "E1 Pro", "onlineCheck": true, "upload": true, "fileTypes": ["pak", "paks"],
  "lastCheck": { "checkedAt": "2026-10-17T22:20:00.000Z", "available": false },
  "installing": { "file": "IPC_NT1NA45MP.4417.E1-Pro.pak", "state": "installing", "since": "2026-10-17T22:25:00.000Z" } }
```
(`fixtures/hub/firmware.json`, `firmware_bare.json`.) `onlineCheck`: the
camera can ask its maker's servers (Reolink: `upgrade` ability ver ≥ 2).
`upload`: it takes a file through the hub. `lastCheck` and `installing` are
the hub's memory (`installing.state`: `sending`, `installing`, `failed`;
gone once the version changed, or after 20 minutes).

### `POST /v1/cameras/{id}/firmware/check` (owner) → `FirmwareCheck`
```json
{ "checkedAt": "2026-10-17T22:20:00.000Z", "available": true, "version": "v3.1.0.5000" }
```
(`fixtures/hub/firmware_check.json`.) Only when the owner asks: the camera
asks Reolink's servers (`CheckFirmware`, as reolink_aio; it installs
nothing). `available` absent: it couldn't tell. The hub itself never asks
anyone outside.

### `POST /v1/cameras/{id}/firmware?name=<file>` (owner) firmware bytes → `202 Firmware`
The file as the body (`application/octet-stream`, at most 128 MB) and the
header `X-Camstead-Confirm: install` (`400` without it). The name: letters,
digits, `.`, `_`, `-`, with one of `fileTypes`; 64 KB to 128 MB. The hub
answers once it has the file and sends it in the background (Reolink:
`UpgradePrepare` keeping the settings, then `Upgrade` in 40 960-byte
multipart chunks named `name&id&chunk&length`, as reolink_aio); the camera
installs it and restarts by itself. `409 busy` while another runs. Away
from home the API's data channel takes requests up to 60 KB, so a firmware
file is sent on the home network (the app says so on `request_too_large`).

### `POST /v1/cameras/{id}/restart` (owner) → `204`
Restarts the camera now (Reolink: `Reboot`, else Baichuan's reboot). It is
offline for about a minute. Scheduled restarts are the `maintenance`
settings section.

### `POST /v1/cameras/{id}/factory-reset` (owner) `FactoryResetRequest` → `204`
```json
{ "confirm": "0192a8f0-0000-7000-8000-0000000000c1" }
```
(`fixtures/hub/factory_reset_request.json`.) `confirm` is the camera's id
(`400` otherwise). The camera goes back to its factory settings, users and
password (Reolink: `Restore`); on Wi-Fi it also forgets the network. So
the hub then removes it, with its history, as `DELETE /v1/cameras/{id}`.

## Camera time from the hub

<!-- camera time from the hub (2026-10-17, ADR 0043) -->
The hub keeps every camera's time zone, summer time and clock in step with
its own time zone, on by default. The hub's zone is the Home & Away
settings' `timeZone` (`ModeAutomation`, an IANA name); in Phone only, the
phone's (the app sends it whenever the hub inside the app starts).

- **When:** a camera comes online (added, or back after being offline:
  20 s later, at most every 5 minutes), the hub's zone changes, the switch
  goes on, and once a day; a camera whose zone doesn't fit its settings
  (`nearest`) also at the zone's next change of offset; a failed check
  again after 10 minutes.
- **The zone:** the hub reads the camera's time and compares it with the
  zone's standard offset and this year's summer time rule (as
  `PUT …/time` with `zone`), and writes them only when they differ
  (activity `cameraSettings`, detail `timeZone`, by "Hub time").
- **When the zone doesn't fit** what the camera takes (summer time that
  moves clocks by other than its steps, such as Lord Howe's 30 minutes; an
  offset past its range; a camera without summer time settings; changes
  that this year's month, week and weekday rule doesn't give), the camera
  gets the zone's offset now with its summer time off (`nearest`, with the
  `reason`), and the hub writes the next offset when the zone changes. The
  hub logs it.
- **The clock:** when it's more than 30 s off, the hub sets it from its
  own (NTP on the camera stays on; detail `timeSync`). A zone write also
  sets the clock; if the camera still reads more than 30 s off afterwards
  (Reolink reads the clock in the zone it had before the write), the hub
  sets the clock once more in the new zone. A hub whose own clock says
  before 2026 hasn't set it yet: it leaves cameras' clocks alone.
- One camera at a time, one request at a time, never while another
  administration change to it runs (`busy`: it tries again in 10 minutes).
- A fresh hub doesn't know its zone (Home & Away's is still the default
  `UTC`, never chosen): `timeZone` is absent, the hub keeps only the
  clocks right (`noZone`), and the app sends its phone's zone when its
  owner connects.
- Reolink cameras on their own (`capabilities.admin.time`); an NVR's or
  Home Hub's channels and other brands are `unsupported`.

### `GET /v1/hub/time` (owner, admin) → `HubTime`
```json
{ "timeZone": "America/New_York", "syncCameras": true,
  "cameras": [
    { "cameraId": "0192a8f0-0000-7000-8000-0000000000c1", "state": "inStep",
      "checkedAt": "2026-10-17T22:40:05.000Z", "changedAt": "2026-10-17T22:40:05.000Z",
      "nextCheckAt": "2026-10-18T22:40:05.000Z" },
    { "cameraId": "0192a8f0-0000-7000-8000-0000000000c2", "state": "nearest", "reason": "dstStep",
      "checkedAt": "2026-10-17T22:40:09.000Z", "nextCheckAt": "2026-10-18T22:40:09.000Z" },
    { "cameraId": "0192a8f0-0000-7000-8000-0000000000c3", "state": "failed", "error": "camera_offline",
      "checkedAt": "2026-10-17T22:40:30.000Z", "nextCheckAt": "2026-10-17T22:50:30.000Z" },
    { "cameraId": "0192a8f0-0000-7000-8000-0000000000c4", "state": "unsupported" },
    { "cameraId": "0192a8f0-0000-7000-8000-0000000000c5", "state": "pending" } ] }
```
(`fixtures/hub/hub_time.json`, `hub_time_unknown.json`.)
- `timeZone`: absent while the hub doesn't know its zone.
- `syncCameras`: the switch. Off: the hub checks nothing and `cameras` is
  empty; cameras keep what they have.
- `cameras[]` (`CameraTimeSync`), every camera the caller sees:
  - `state`: `pending` (not checked yet: offline since the hub started, or
    just added), `inStep` (zone, summer time and clock right; `changedAt`
    says when the hub last wrote them), `nearest` (the zone's offset now,
    see above; `reason`: `noDst`, `dstStep`, `offsetRange` or
    `irregular`), `noZone` (the hub doesn't know its zone: the clock only),
    `failed` (`error`: an API error code), `unsupported`.
  - `checkedAt`, `changedAt`, `nextCheckAt`: when it was last checked, last
    written, and will be checked next.

### `PUT /v1/hub/time` (owner) `HubTimePatch` → `HubTime`
```json
{ "timeZone": "America/New_York", "syncCameras": true }
```
(`fixtures/hub/hub_time_patch.json`.) What's left out stays. `timeZone`
must be in the hub's time zone database (`400 invalid_request`); it is
Home & Away's `timeZone`, so schedules, the hub's mail and cloud recording
follow it too, and once sent here even `UTC` counts as chosen. A new zone,
or the switch turned on, checks every camera now. Activity log:
`hubTimeChanged`, detail the new zone, or `on` | `off`.

## Advanced network

<!-- advanced network (2026-10-17, ADR 0041) -->
The camera's address, DNS, services, UPnP and P2P
(`capabilities.admin.network`). Owners and admins read; only the owner
changes them. Reolink: `GetLocalLink`/`SetLocalLink`,
`GetNetPort`/`SetNetPort`, `GetUpnp`/`SetUpnp`, `GetP2p`/`SetP2p`.

### `GET /v1/cameras/{id}/network` (owner, admin) → `NetworkSettings`
```json
{ "revision": "9a8b7c6d5e4f3a2b", "mode": "static", "address": "192.168.1.60", "mask": "255.255.255.0",
  "gateway": "192.168.1.1", "dnsAuto": false, "dnsPrimary": "192.168.1.1", "dnsSecondary": "",
  "mac": "02:00:00:00:00:01", "link": "wifi",
  "services": [ { "kind": "http", "enabled": false, "port": 80 },
                { "kind": "https", "enabled": true, "port": 443, "needed": true },
                { "kind": "rtsp", "enabled": true, "port": 554, "needed": true },
                { "kind": "rtmp", "enabled": false, "port": 1935 },
                { "kind": "onvif", "enabled": true, "port": 8000 },
                { "kind": "media", "enabled": true, "port": 9000, "needed": true, "alwaysOn": true } ],
  "upnp": false, "p2p": true,
  "moving": { "state": "following", "from": "192.168.1.157", "to": "192.168.1.60", "since": "2026-10-17T22:30:00.000Z" } }
```
(`fixtures/hub/network_settings.json`, `network_settings_bare.json`.)
- `mode`: `dhcp` (the router gives `address`, `mask`, `gateway`) or `static`.
- `services[].kind`: `http`, `https`, `rtsp`, `rtmp`, `onvif`, `media`
  (the maker's own protocol: Reolink's Baichuan). `needed`: the hub reaches
  the camera through it, so it stays on, on its port. `alwaysOn`: the
  camera has no switch for it.
- `upnp`: UPnP asks the router to open ports: it can only be switched off.
  `p2p`: the maker's cloud connection (Reolink's UID: Reolink's own app
  reaches the camera away from home through Reolink's servers). The owner
  switches it either way; off is recommended (ADR 0043). Camstead never
  forwards router ports or uses a maker's relay.
- `moving`: the hub is following the camera to a new address (`following`),
  found it there (`moved`), or didn't (`lost`; it stays where the hub knew
  it and `POST …/locate` looks again). `fixtures/hub/network_move.json`.

### `PUT /v1/cameras/{id}/network` (owner) `NetworkPatch` → `NetworkSettings`
```json
{ "revision": "9a8b7c6d5e4f3a2b", "mode": "static", "address": "192.168.1.60", "mask": "255.255.255.0",
  "gateway": "192.168.1.1", "dnsAuto": false, "dnsPrimary": "192.168.1.1", "dnsSecondary": "1.1.1.1",
  "services": [ { "kind": "onvif", "enabled": true, "port": 8000 }, { "kind": "http", "enabled": false } ],
  "upnp": false }
```
(`fixtures/hub/network_patch.json`, `network_patch_p2p.json`.) What's
left out stays. Checked first (`400`): strict dotted quads; a mask of /8 to
/30; an address that can be a device's, on its gateway's network and not
the gateway; DNS servers by hand with a fixed address; each service once, a
port 1-65535 no other service has; a `needed` service on, on its port;
`upnp` never switched on; `p2p` only on a camera that has it
(`unsupported` otherwise). Then what only the hub knows (`409`):
- `not_hub_network`: a fixed address on a network the hub isn't on;
- `address_in_use`: the hub's own, another camera's, or one something
  answers at;
- `cant_follow`: DHCP, when the hub couldn't find the camera again (not on
  the hub's /24, or neither its MAC nor its serial known).

<!-- the maker's cloud connection (2026-10-17, ADR 0043) -->
`p2p` (owner) switches the maker's cloud connection: Reolink `SetP2p`
(`{"P2p": {"enable": 0}}`), read back with `GetP2p`; the UID it also
answers is never passed on or logged. Off, the camera keeps working on the
home network (the hub reaches it over HTTPS, RTSP and Baichuan, checked
on the E1 Pro), and Reolink's own app reaches it only at home. Nothing in
Camstead uses it: Phone only's remote viewing through the camera's UID
(ADR 0012's opt-in) was never built (ADR 0018). Activity log:
`cameraSettings`, detail `network`.

The camera's services are written first, its address last (its link
restarts). A change that keeps the address answers what the camera reads
back. One that moves it answers with `moving`: the hub logs in afresh at
the new address (or, under DHCP, at addresses its neighbour table has for
the MAC, then the brand's discovery), checks the serial, and only then
stores the new address and starts the camera there. Each other device is
tried once (a wrong guess costs it one failed login). After 3 minutes
without it: `lost`. Details in ADR 0041.

### `POST /v1/cameras/{id}/locate` (owner, admin) → `NetworkMove`
The hub looks for the camera now, as after a DHCP move (it moved by
itself, or was lost after a change). `409 busy` while it already looks.

## The camera's Wi-Fi

<!-- the camera's Wi-Fi (2026-10-18, ADR 0045) -->
The network the camera is on, its signal and band, the networks it sees,
and a switch to another one (`capabilities.admin.wifi`). Owners and
admins read; only the owner switches. Reolink: `GetWifi`, `GetWifiSignal`,
`GetLocalLink`'s `activeLink`, `ScanWifi`, `TestWifi`, `SetWifi` (HTTP API
guide v8, 3.3.21 to 3.3.25) and Baichuan 115 for dBm. Other drivers answer
`409 unsupported`.

### `GET /v1/cameras/{id}/wifi` (owner, admin) → `CameraWifi`
```json
{ "revision": "5e4f3a2b9a8b7c6d", "link": "wifi", "ssid": "Home-5G",
  "signal": { "bars": 4, "raw": 4, "dbm": -29 }, "band": "5GHz", "canTest": true, "canScan": true,
  "change": { "state": "joined", "ssid": "Home-5G", "since": "2026-10-18T14:02:30.000Z", "address": "192.168.1.60" } }
```
(`fixtures/hub/camera_wifi.json`, `camera_wifi_switching.json`,
`camera_wifi_bare.json`.)
- `link`: `wifi` or `lan` (a cable), when the camera says. `ssid`: the
  network it joins, empty when none is set.
- `signal` (on Wi-Fi only): `bars` 0 to 4; `raw` what the camera reports
  as it reports it (Reolink: its own level, `GetWifiSignal`); `dbm` when
  it says (Reolink: Baichuan 115).
- `band`: `2.4GHz` or `5GHz`, where the camera says (Reolink: `GetWifi`'s
  `freq` 1 or 2, an unverified reading: ADR 0045).
- `canTest`: the camera tries a network before it switches (Reolink
  `wifiTest`). `canScan`: `GET …/wifi/networks` works.
- `change`: the hub's last switch (shown 10 minutes after it ends).
  `state`: `switching` (the hub is looking for the camera on the new
  network; the rest is what the camera had before), `joined` (on the new
  network, found at `address`), `stayed` (found, still on its old
  network), `saved` (on its cable: kept for later), `lost` (not found in 3
  minutes; it stays where the hub knew it, and `POST …/locate` looks
  again; once it answers, the state is how it ended).
- The password is never answered (Reolink answers its own masked; it isn't
  read).

### `GET /v1/cameras/{id}/wifi/networks` (owner, admin) → `WifiNetworks`
```json
{ "networks": [ { "ssid": "Home-5G", "bars": 4, "secured": true }, { "ssid": "Cafe", "bars": 1, "secured": false } ] }
```
(`fixtures/hub/wifi_networks.json`.) What the camera sees now (Reolink
`ScanWifi`): strongest first, each name once, hidden networks left out.
`secured`: it asks for a password. `409 busy` while a switch is going.

### `PUT /v1/cameras/{id}/wifi` (owner) `WifiChange` → `CameraWifi`
```json
{ "revision": "9a8b7c6d5e4f3a2b", "ssid": "Home-5G", "password": "not-a-real-password" }
```
(`fixtures/hub/wifi_change.json`.) `password` is empty for an open network
and write-only: it goes to the camera and nowhere else (never answered,
stored, logged, audited or sent to the cloud; the logs don't name the
network either). Checked first (`400`): a name of 1 to 32 bytes without
control characters; no password, or 8 to 63 printable ASCII characters,
or 64 hex digits. Then (`409`): `setting_changed` (another revision),
`busy`, `cant_follow` (on Wi-Fi with neither its MAC nor its serial
known), `wifi_test_failed` (its own test couldn't join: nothing changed),
`camera_offline` (no answer to the test: nothing changed).

The answer comes once the camera took it: `change.state` `switching`, or
`saved` for a camera on its cable (it stays there). A lost answer to the
switch itself counts as taken. The camera then leaves the network the hub
reaches it on. After 10 s the hub looks for it as after a new address
(ADR 0041: its MAC in the neighbour table, the brand's discovery, where it
was; a fresh login and its serial at each, every other device tried once
in all), starts it where it's found and reads its Wi-Fi. Found on its old
network 3 times: `stayed`. `GET …/network` shows the move too. The new
network must be one the hub is on (for the hub inside the app, this
phone). Activity log: `cameraSettings`, detail `wifi`.

## Live video (WebRTC)

### `POST /v1/cameras/{id}/live` → `LiveAnswer`
Request `LiveOffer`:
```json
{ "stream": "sub", "sdp": "v=0…" }
```
The SDP is a complete (non-trickle) offer with `recvonly` video (and
optionally audio). Response:
```json
{ "sessionId": "0192…", "sdp": "v=0…", "stream": "sub", "codec": "h264" }
```
- The hub answers with host candidates for each LAN address. Video is the
  stream's own codec, never transcoded: H.264 (packetization-mode 1,
  profile from the camera) or H.265 (RFC 7798, the camera's profile),
  with Opus camera audio when supported. The answer names only that codec.
- **Codecs (ADR 0049):** the hub sends H.265 only when the offer has an
  `H265/90000` payload type. The app puts H.265 first in its offer where
  the phone decodes it (`getRtpReceiverCapabilities`), H.264 next. When
  the offer can't take the asked stream's codec, the hub serves another
  stream of the camera it can (an H.265 main and an H.264 sub: HD is
  served from sub). `stream` and `codec` say what is served (left out by
  older hubs: the asked stream, H.264; `fixtures/hub/live_answer_codec.json`).
  No stream the offer can take: `409 codec_unsupported`; the app says the
  phone can't play the camera's H.265 and to set the camera to H.264 (where
  `capabilities.codecSwitch` says so, "Video codec" below does it). A
  session whose stream starts sending another codec than it was answered
  for (the camera was switched) is closed; the app connects again.
- An RTSPS camera whose certificate changed (`certificateChanged`, ADR
  0055) answers `409 certificate_changed`: the app says so in one line,
  and offers the owner to accept the new certificate.
- A camera whose video comes through its maker's cloud (a Ring camera,
  ADR 0061) answers `409 cloud_video_off` until the owner turned that on
  (`cloudVideo`). The app asks the owner the first time (`cloudVideo`
  `ask`), and otherwise shows a calm state pointing at the camera's
  settings. Once on, the hub opens one session with the maker's video
  servers for all its viewers and recordings, the first frame takes a few
  seconds (the maker's session starts), and it ends that session about
  10 s after the last viewer leaves.
- **The first frame arrives in ~0.3 s**: the hub keeps the last GOP of every
  active stream and sends it immediately, then live frames.
- Switching sub → main: open a second session, swap when its first frame
  renders, then close the first.

### `DELETE /v1/live/{sessionId}` → `204`
Sessions also end when ICE disconnects for 10 s.

### Camera audio and talk

An optional `capabilities.audio: true` advertises supported camera listening.
The app receives Opus and starts muted. Video (H.264 or H.265) and audio use the same
WebRTC session; cameras without supported audio continue to send video.
AAC-LC mono/stereo is currently supported. Saved clips remain video-only.

When `capabilities.talk` is true, a send/receive audio offer can use:

- `POST /v1/live/{sessionId}/talk` → `204`: reserve the camera speaker.
- `PUT /v1/live/{sessionId}/talk` → `204`: renew its two-second lease.
- `DELETE /v1/live/{sessionId}/talk` → `204`: release it.

Only the paired device that owns this live session may control it. A second
speaker session gets `409 talk_busy`; renewing an ended lease gets
`409 talk_expired`. A camera whose video comes through its maker's cloud
(Ring, ADR 0061) talks through it too, only while the owner has it on
(`409 cloud_video_off`). Renew every 500 ms while talking. Release on stop,
background, navigation or peer loss. The hub drops stale microphone packets,
expires abandoned leases and closes the RTSP backchannel. A late renewal
never opens the microphone or camera speaker. Microphone permission/capture
begins only after the user presses Talk.

## Manual recording

- `GET /v1/cameras/{id}/recording` → `ManualRecording` (owners, admins and
  members, like starting one).
- `POST` to that path with `{"stream":"sub"}` or `{"stream":"main"}` starts
  a kept clip, independently of event recording. One manual recording per
  camera; a duplicate start from its device returns the same clip. Another
  device gets `409 recording_busy`.
- `DELETE /v1/cameras/{id}/recording/{clipId}` stops that recording and returns
  its finished clip. Only its device, the owner or an admin may stop it; a stale
  clip id cannot stop a newer recording.

`ManualRecording` is `{"clip":null,"canStop":false,"limitSeconds":1800,"limitBytes":2147483648}`
when idle. `clip` otherwise contains normal clip metadata, with `manual: true`.
`limitBytes` is left out by older hubs (their limit was 120 s and 60 MiB).
`canStop` describes the caller's permission. A stop response can contain a
completed clip with `recording:false`; it is already playable and kept in
History.

Capture begins at the stream's next keyframe received after the press
(never video from before it), uses the selected stream and continues on the
hub after navigation/backgrounding. Until then the clip is
`recording: true, capturing: false` (fixture `manual_recording_starting.json`):
the app shows "Starting…", with no timer. When the keyframe is written the
hub moves `startedAt` to it, sets `capturing: true` and announces the clip
on the WebSocket (`ws_clip_capturing.json`); the timer counts from that
`startedAt`. The wait is at most one keyframe interval of a running stream
(1 s on the E1 Pro's sub, 2 s on its main), plus the connection when nothing
was watching the stream; the app records the stream its live view shows, so
it is already running. If the camera then sends no frame for 2 s,
`capturing` turns false until frames come back (announced both ways): the
app says it's waiting for video. Stopping before anything was captured
answers `409 no_video` (nothing is kept).

<!-- longer manual recordings (2026-10-17) -->
**Limits.** A manual recording carries the camera's sound (see "Clips")
and runs until it's stopped, for at most `limitSeconds` (1800: 30 minutes)
and `limitBytes` (2 GiB: a fragment that would pass it isn't written). It
also stops when the hub's disk fills (Clip storage's keep-free rule, the
same as `recordingPaused`) and when privacy mode starts. What was recorded
up to then is kept, and the hub announces why on the WebSocket:
`{"type":"recordingStopped","cameraId":"…","clipId":"…","reason":"time_limit"}`
(`fixtures/clips/ws_recording_stopped.json`), `reason` one of `time_limit`,
`size_limit`, `disk_full`, `privacy`, and (2026-10-17) `stream_changed`:
the camera's picture changed (a new resolution or other encoder settings,
`fixtures/media/ws_recording_stream_changed.json`). A stop the user asked
for sends none. A recording that large is downloaded in parts (`Range`, also through
the remote tunnel: `contracts/signaling.md`). Empty/failed recordings are deleted and announced
with `ClipDeleted`; stopping an empty recording returns `409 no_video`.
Completed fragments update stored duration/size during recording. Lost
mutation responses must be reconciled with GET, never automatically replayed.

## Events

### `Event`
```json
{
  "id": "0192…",
  "cameraId": "0192…",
  "kind": "person",
  "startedAt": "2026-10-04T20:15:12.829Z",
  "endedAt": "2026-10-04T20:15:26.268Z",
  "hasSnapshot": true,
  "hasClip": true,
  "clipId": "0192…"
}
```
`kind` is one of the `detections` values. `endedAt` is null while ongoing.
`hasClip` is true when a video clip exists (it may still be growing while
the event is ongoing); `clipId` names it (see "Clips"), or is null.
`ai` (absent until the hub's local AI looked, or with it off; "Local AI"):
`labels`, the most specific words for what its picture shows, most sure
first (`dog`, `truck`, `person`); `boxes`, where ("Boxes (`Position`)");
`caption`, one line about the picture, when captions are on; `byHub` when
the hub's detection, not the camera, raised the event. An event the hub
raised has its labels and boxes from the start; others get them in a
`WsMessage` `event` update a moment after their picture
(`fixtures/hub/event_ai.json`).

### `GET /v1/events?cameraId=&kind=&before=&limit=` → `{ "events": [Event], "nextBefore": "…" | null }`
Newest first. `limit` default 50, max 200. `before` is an `Event.id`.

### `GET /v1/events/search?q=&cameraId=&limit=` → `EventSearch`
Events by what their picture shows (ADR 0113), scoped like `GET
/v1/events` (`403 history_off` alike). `q`: 1–200 characters, `400
invalid_request` otherwise; `limit` default 50, max 200. Limits
(2026-12-10): 20 searches a minute per device, then `429 rate_limited`;
one or two run at once on the whole hub (two with 8 cores or more), and
one that can't start within 3 s answers `429 busy`.
```json
{ "by": "pictures", "results": [ { "event": { …Event… }, "score": 0.3125 } ] }
```
(`fixtures/hub/event_search.json`.) `by`: `pictures` with the search model
on and downloaded (the newest 20,000 events with a picture embedding,
5,000 on a machine with fewer than 8 cores;
best match first, `score` the cosine similarity, matches under 0.2
dropped); otherwise `words`: events whose labels, caption or kind hold
every word of `q` (short words like "a" and "the" left out), newest first,
`score` 1.

### `GET /v1/events/counts?since=&until=` (owner, admin) → `EventCounts`
```json
{ "since": "2026-12-14T12:00:00.000Z", "until": "2026-12-15T12:00:00.000Z",
  "cameras": [ { "cameraId": "…", "total": 412,
                 "kinds": { "motion": 320, "person": 14, "pet": 2, "vehicle": 75, "visitor": 1 } } ] }
```
(`fixtures/hub/event_counts.json`, ADR 0123.) How many events started in
`since <= startedAt < until`, per camera and kind: for "a busy camera" and
before and after tuning. Both are RFC 3339 and optional: `until` is now,
`since` 24 hours before `until`. The window is at most 31 days: an older
`since` is moved up, and the answer says the window it counted. Every camera
the device sees is listed, in the camera list's order, with `total` 0 and no
`kinds` when nothing happened; a kind with no events is left out. Events the
hub no longer keeps (`retentionDays`) aren't counted. `400 invalid_request`
for a time it can't read or a `since` not before `until`; `403 forbidden`
for members and guests. An older hub answers `404` or `405`: the app hides
the counts.

### `GET /v1/events/{id}` → `Event`
The event as it is now, `ai` included as in `GET /v1/events`: an alert
carries it as it started, before its end, picture and clip. Scoped like
its snapshot and clip: a camera the device doesn't see, or an unknown or
malformed id, is `404 not_found`; history off is `403 history_off`. Hubs
from 2026-12-10; an older hub answers `405`, and the app keeps the copy
it has.

### `GET /v1/events/{id}/snapshot` → `image/jpeg`
Frame captured when the event started.

### `GET /v1/events/{id}/clip` → `video/mp4`
The event's clip: fragmented MP4, the camera's sub stream as it sent it (H.264
`avc1` or H.265 `hvc1`, ADR 0049; no
transcoding), starting ~3 s before the event and ending ~5 s after it (max
2 min). Events that happen together share one clip. Supports `Range`
requests. 404 when there is no clip.

### `DELETE /v1/events/{id}` (owner, admin) → `204`

## Local AI

Free AI on the hub's own CPU (ADR 0113): detection (people, vehicles,
animals and their boxes), smart search and captions. Nothing leaves the
hub; each task is off until the owner turns it on, which downloads its
model once (then it works offline). Owners and admins read; **only the
owner writes**.

### `GET /v1/ai` (owner, admin) → `AiStatus`
```json
{ "tier": "desktop", "tierReason": "a computer",
  "machine": { "cores": 8, "memoryMib": 16384, "arch": "x86_64", "os": "linux" },
  "tasks": [ { "task": "detection", "on": true, "allowed": true,
               "model": { "id": "yolox-tiny", "title": "YOLOX-Tiny", "licence": "Apache-2.0", "size": 20219662 },
               "state": "ready", "downloaded": 20219662 }, … ],
  "queue": { "waiting": 2, "dropped": 14, "analysed": 5120, "lastMs": 91 } }
```
(`fixtures/hub/ai_status.json`, `ai_status_phone.json`.)
- `tier`: what the machine affords: `off` (under 1.5 GB of memory),
  `phone` (the hub in the app: detection on event pictures), `small` (under
  4 cores or 6 GB, small ARM boards: detection, a look every 2 s while a
  camera is busy), `desktop` (all three, every 1 s). `tierReason` says why
  in a few words.
- `tasks`: always `detection`, `search`, `captions` in that order. `allowed`
  false (and `model` null): the tier doesn't run it. `state`: `absent`,
  `downloading` (`downloaded` bytes of `model.size`), `ready`, `failed`
  (`error` says why; turning it on again retries).
- `queue`: pictures waiting, skipped because the AI was busy (a camera's
  newer picture replaces one not looked at; event pictures and captions
  wait 64 deep, oldest dropped), analysed since the hub started, and the
  last one's time.

**What it does with them:** while a camera says anything is active, the
hub looks at the newest keyframe of the video it already receives (never
an extra request to the camera) once per tier interval; each event's
picture is looked at once (labels, boxes, search embedding, then its
caption). A person seen makes `person` active, a vehicle `vehicle`, a
cat or dog `pet` (no other animal names anything), alongside the camera's own detections, for 10 s after it was
last seen. A kind the camera reports itself (its driver's detections) is
raised only by the camera: the hub's AI labels those events, never starts
one. What belongs to the scene (a parked car, a fixed thing taken for a
person) raises nothing and is in no label or box, and raising a kind needs
a score of 60 or more. Events it raises carry `ai.byHub`.

### `PUT /v1/ai` (owner) `AiPatch` → `AiStatus`
```json
{ "detection": true, "search": false }
```
(`fixtures/hub/ai_patch.json`.) A task left out stays. On: its model
downloads (from its pinned URL, or `CAMSTEAD_AI_MIRROR/<model id>/<file>`
when the hub sets that), checked by size and SHA-256. Off: its model is
deleted. `409 unsupported` for a task the tier doesn't run.

### `GET /v1/cameras/{id}/ai` (owner, admin) → `CameraAi`
### `PUT /v1/cameras/{id}/ai` (owner, admin) `CameraAi` → `CameraAi`
```json
{ "on": true, "describe": "everything" }
```
(`fixtures/hub/camera_ai.json`, 2026-12-05.) Whether the hub's AI looks at
this camera: on until turned off, and it does nothing while the hub's
tasks are off. Cloud AI follows it too: off, the camera's pictures never
go to Cloud AI. Off: no samples of its video, its event pictures aren't
looked at, and what the AI saw on it ends at once (the camera's own
detections stay). Owners and admins write it, like sound alerts. An older
hub answers 404: the app hides the row.

`describe` (ADR 0123, `fixtures/hub/camera_ai_describe.json`): which of this
camera's events Cloud AI describes.
- `everything` (the default): every kind, by the hub's scene rule
  (`ai.md`);
- `vehicles`: rings, people, pets, packages, crying and vehicles;
- `people`: the same without vehicles.

Always in the answer. Optional in `PUT`: left out, it stays as it was.
**Only the owner changes it** (`403 forbidden` for an admin who sends
another value); `400 invalid_request` for a value the hub doesn't know. It
touches Cloud AI only: events, alerts, clips and the hub's local AI don't
change. A hub that answers without it doesn't have the choice: the app hides
it. A change is a `cameraSettings` line in the activity log (`cloud AI`).

### `GET /v1/ai/cloud` (any role) → `CloudAiSwitch`
### `PUT /v1/ai/cloud` (owner) `CloudAiSwitch` → `CloudAiSwitch`
```json
{ "on": true }
```
(`fixtures/hub/cloud_ai.json`, 2026-12-10.) The owner's yes to Cloud AI
(ADR 0116, `ai.md`) **on the hub itself**: off until the owner turns it
on, and the hub decides. An event's picture goes to the helper only when
all four hold: this switch is on; the helper still says the home has
Cloud AI on (`POST /v1/ai/hub`); that camera's AI switch is on (`GET
/v1/cameras/{id}/ai`, below); and the helper is reached over https
(plain http only to the hub's own machine, for tests and local
development). The helper's answer alone never sends a picture. Every
role reads it (whether pictures leave the home is everyone's to know);
only the owner switches it. The app turns it on with the home's Cloud AI
switch (after the consent sheet) and off with it. An older hub answers
`404`: it sends pictures whenever the helper says so, as before.

**Activity log:** each task switched with `PUT /v1/ai` is an `aiSwitched`
line with no subject (`detection on`); Cloud AI switched on the hub is
`aiSwitched` with no subject, `cloud on` | `cloud off`; a camera switched is `aiSwitched`
with the camera as the subject (`on` | `off`). Sound alerts switched are
`soundSwitched` (`loud on`, `cry off`); a new sensitivity is
`cameraSettings` (`sound detection`).

## Clips (history videos)

Every event that has video belongs to a **clip**: a fragmented MP4 from the
camera's sub stream (no transcoding). Events that happen together share one
clip. Clips are deleted automatically after the retention period
(`retentionDays`, 30 by default) **unless kept**. Events and their snapshots
follow the same period; an event whose clip is kept stays with it. Edits never re-encode: a trim cuts at keyframes (about 1 s
precision on the sub stream).

<!-- clip audio (2026-10-17) -->
**Sound.** Event clips, manual recordings and continuous segments carry
the camera's own AAC-LC as a second track (`mp4a`, timescale = its sample
rate; track 1 is always the video, H.264 `avc1` or H.265 `hvc1` with
every parameter set in its `hvcC`, as iOS plays it), copied as the camera sent it:
never transcoded. It's there when the camera's stream has AAC-LC audio
(`capabilities.audio`), the camera's own Record audio isn't off, and the
camera's recording plan keeps sound (`LocalRecordingPlan.audio`, on by
default; see "Recording to the hub"). Every AAC frame is placed by the
camera's own timestamps against the video (one RTSP session, one clock):
a file's sound starts where its first frame was heard (up to one AAC
frame, 64 ms at 16 kHz, after the picture's start), and from there each
frame plays with the picture it was heard with, as the camera stamped
them. Where the camera's audio stops or loses packets, the hole is filled
with silent AAC frames (after a hole, within half a frame), so the sound
runs as long as the video: up to a frame short or half a frame over (the
frame heard across a minute's cut stays with that minute; the sound that
comes after the keyframe that cut it is still added to it). A camera
clock that drifts between audio and video is put right a frame at a time. Trims and exports keep both
tracks in step. Cloud recording's segments stay video only. Older clips
have only the video track.

### `Clip`
```json
{
  "id": "0192…",
  "cameraId": "0192…",
  "startedAt": "2026-10-04T21:51:48.300Z",
  "durationMs": 14674,
  "sizeBytes": 358256,
  "kinds": ["person"],
  "kept": false,
  "title": null,
  "recording": false,
  "capturing": false,
  "manual": false,
  "hasThumbnail": true,
  "expiresAt": "2026-11-03T21:51:48.300Z"
}
```
- `kinds`: what was detected during the clip (`detections` values). Empty
  for a manual recording.
- `recording`: still growing (its event is ongoing, or a manual recording
  runs); `durationMs` and `sizeBytes` are so far (complete fragments).
- `capturing`: only while `recording`: video is being written right now.
  False until a manual recording's first keyframe, and while the camera
  sends nothing for 2 s (see "Manual recording"). Always false once
  `recording` is false. An older hub leaves it out: treat a recording clip
  as capturing.
- `manual`: recorded with Record (`POST /v1/cameras/{id}/recording`), not
  for an event; the app labels it as a recording, not by kind. Clips from
  before the field are manual when they have no kinds and no event picture.
- `title`: set by the user, or null.
- `expiresAt`: when the hub deletes it; null when `kept`.
- `continuous`: a minute of continuous video ("Recording to the hub"),
  written only when true; listed by `GET /v1/clips` only once saved.
- `timelapse`: a time lapse ("Time lapse"), written only when true
  (`fixtures/timelapse/clip_timelapse.json`). Kept, listed in History,
  left out of the timeline (its length isn't the time it covers);
  `durationMs` is its playback length. The app labels it "Time lapse".
- An automation's clip ("Automations" → `record`) is an ordinary clip with
  no kinds, `manual: false`, and the rule's name as its `title`.

### `GET /v1/clips?cameraId=&kind=&kept=&before=&limit=` → `{ "clips": [Clip], "nextBefore": "…" | null }`
Newest first. `kept=true` lists only saved clips. `limit` default 50, max 200.

### `GET /v1/clips/{id}/meta` → `Clip`
### `GET /v1/clips/{id}` → `video/mp4` (supports `Range`)
### `GET /v1/clips/{id}/thumbnail` → `image/jpeg` (404 if none)
A clip still `recording` has no thumbnail of its own yet (it's written when
the clip ends): until then this is the picture of its first event that has
one, and `hasThumbnail` says whether there is such a picture.

### `PATCH /v1/clips/{id}` → `Clip`
`ClipPatch`: `{ "title": "Package delivered", "kept": true }`. Either field may
be omitted; `"title": ""` clears the title. Owners, admins and members may keep and
rename clips.

### `POST /v1/clips/{id}/trim` → `Clip`
`TrimRequest`: `{ "startMs": 2000, "endMs": 9000, "saveAsNew": true }`.
Keeps the part from `startMs` to `endMs` (rounded outwards to keyframes).
`saveAsNew: true` creates a new clip (kept, same kinds and thumbnail) and
leaves the original; `false` replaces the original in place. Errors:
`invalid_request` (empty or out-of-range selection), `clip_recording`
(409: wait until it finishes).

### `DELETE /v1/clips/{id}` (owner, admin) → `204`
Events that used it keep their snapshot and get `hasClip: false`.

### `GET /v1/storage` (owner, admin) → `Storage`
```json
{ "clipCount": 42, "clipBytes": 15000000, "keptCount": 3, "keptBytes": 1200000,
  "retentionDays": 30, "diskFreeBytes": 230000000000, "diskTotalBytes": 500000000000,
  "recordingPaused": false }
```

### Storage target: a NAS folder or a bucket

The hub records to its own disk first. With a target set, a background task
(every 30 s) copies each finished clip and its thumbnail to
`camstead/<cameraId>/<yyyy>/<mm>/<dd>/<clipId>.mp4` (and `.jpg`) on the
target. `hubDays` after a clip is copied, the hub drops its own video; the
thumbnail stays on the hub. `GET /v1/clips/{id}` (and the event clip) then
streams the copy, `Range` included. A trim brings the video back first, and
a clip trimmed in place is copied again. Deleting a clip in any way (delete,
retention, its event or camera removed) also removes its copy, retried until
the target answers. Each copy remembers its target, so changing the target
never strands older clips.

#### `StorageTarget`
```json
{ "target": { "kind": "s3", "endpoint": "https://s3.eu-west-1.amazonaws.com", "region": "eu-west-1",
              "bucket": "family-clips", "prefix": "home", "accessKeyId": "AKIA…", "hasSecret": true },
  "retentionDays": 30, "hubDays": 2, "whenFull": "delete_oldest", "keepFreePercent": 10,
  "status": { "pending": 3, "copied": 120, "lastCopyAt": "…", "lastError": null } }
```
- `target.kind`:
  - `hub`: only the hub's disk.
  - `folder` (`path`): a folder on the hub machine, such as a mounted NAS
    share or Home Assistant's `/share` or `/media`. It must already exist.
  - `s3`: any S3-compatible service (AWS, Cloudflare R2, Backblaze B2, Wasabi,
    a NAS with an S3 app). An empty `endpoint` means AWS for `region`. Paths
    are path-style. `http://` endpoints are allowed for the LAN.
- `secretAccessKey` is **write-only**: send it to save, and it never comes
  back (`hasSecret` instead). Leaving it out keeps the saved secret for the
  same access key.
- `retentionDays` (1–3650) is when unkept clips, and events without a kept
  clip, are deleted everywhere.
  `hubDays` (0–365) is how long the hub keeps its own video once copied.
- `keepFreePercent` (1–50, default 10) and `whenFull` say what the hub does
  when less of its disk is free (checked every minute):
  - First, clips already on the folder or bucket give up the hub's own
    video; they still play from the target.
  - Then `delete_oldest` (the default) deletes the oldest unsaved clips,
    and `stop_recording` keeps every clip and records no new ones until
    there's room. Saved clips are never deleted.
  - Below 2 % or 512 MB free, new clips always wait.
  - While new clips wait, events are still saved (without video),
    `GET /v1/storage` says `recordingPaused`, and a manual recording answers
    `507 disk_full`.
- `status` is read-only and present only for `folder` and `s3`.
  `lastError` is the latest copy failure, cleared by the next success.

#### `GET /v1/storage/target` (owner, admin) → `StorageTarget`
#### `PUT /v1/storage/target` (owner, admin) `StorageTarget` → `StorageTarget`
Before saving, the hub writes, reads back and deletes a small test file on
the target. If that fails, nothing is saved and the call returns
`502 storage_unreachable` with the target's one-line reason (a wrong folder,
key or bucket). Invalid fields give `400 invalid_request`.

## Home / Away

### `Mode`
```json
{ "mode": "away", "since": "2026-10-04T20:15:12.000Z", "changedBy": "Pixel 9" }
```
`mode`: `home` | `away`. In `away`, events notify every paired device; in
`home`, events are kept quietly in the timeline.

### `GET /v1/mode` (owner, admin, member) → `Mode`
### `PUT /v1/mode` (owner, admin, member) `{ "mode": "away" }` → `Mode`

### `ModeAutomation`
```json
{
  "presence": true,
  "schedule": [{ "days": ["mon", "tue"], "start": "09:00", "end": "17:30", "mode": "away" }],
  "timeZone": "Europe/Lisbon"
}
```
- `presence`: the household rule. Away when every phone that shares its
  presence has left, Home when one comes back.
- `schedule`: up to 20 rules. `days` are `mon` … `sun`, and times are `HH:MM`
  in `timeZone` (IANA). A rule whose `end` is earlier than its `start` runs
  past midnight and belongs to the day it starts. A local time skipped by
  DST moves forward by the gap; a time that happens twice is the first one.
  When rules overlap, the last listed wins.
- The hub switches the mode only when something changes: a rule starts or
  ends, or the household changes. A manual `PUT /v1/mode` lasts until then.
  When a rule ends, the household decides; if presence is off, the mode goes
  back to `home`. `changedBy` is `"Schedule"`, `"Everyone left"` or
  `"<device> is home"`.
- Defaults: `{ "presence": false, "schedule": [], "timeZone": "UTC" }`.
- `timeZone` is the hub's time zone: cameras' clocks follow it too
  ("Camera time from the hub"; `PUT /v1/hub/time` changes the same one).

### `GET /v1/mode/automation` (owner, admin, member) → `ModeAutomation`
### `PUT /v1/mode/automation` (owner, admin) `ModeAutomation` → `ModeAutomation`
The hub applies the new settings at once (a rule active now, or presence just
turned on). An unknown time zone, a rule with no days, a repeated day, a time
that isn't `HH:MM`, or `start == end` gives `400 invalid_request`.

### `GET /v1/alerts/cloud` (owner, admin) → `CloudAlerts`
### `PUT /v1/alerts/cloud` (owner) `{ "enabled": true }` → `CloudAlerts`
Alerts through Camstead cloud (ADR 0018, `contracts/alerts.md`), for the hub
inside the app ("Phone only"), which runs only while the app does. When on,
each camera with `capabilities.alertWebhook` gets a channel on the cloud and
posts its own alerts there; the cloud pushes them to the phones (push v1,
sealed as from this hub). They follow Away mode like the hub's own: the
camera's webhook is set in Away and cleared at home. The `PUT` answers once
every camera is set up (or failed; the hub tries again every 15 minutes). The
hub inside the app turns them off before it's erased and when it becomes the
home's hub ("Use as hub", which sends its own alerts).
```json
{ "enabled": true, "cameras": [ { "cameraId": "0192…", "state": "armed" } ] }
```
`state`: `armed` (posting, Away) | `home` (set up, quiet at home) | `noPhone`
(no phone registered for FCM push) | `unsupported` | `failed`.

### `PUT /v1/devices/current/presence` (owner, admin, member) `{ "home": false }` → `204`
### `DELETE /v1/devices/current/presence` → `204`
A phone reports whether it is at home. The app decides this from geofencing
and its connection to the hub. `DELETE` means the phone stops sharing and no
longer counts. Reports are kept while `presence` is off.

## SD card recordings

For cameras with `capabilities.sdCard`, the hub reads what the camera saved
on its own card. The camera is the only store: the hub proxies, never copies.
A camera in privacy mode answers `409 privacy`; one without a card,
`409 unsupported`.

### `GET /v1/cameras/{id}/recordings/days?month=YYYY-MM[&stream=sub|main]` → `{ "days": [4, 5, 8] }`
Days of the month (camera-local) with recordings.

### `GET /v1/cameras/{id}/recordings?date=YYYY-MM-DD[&stream=sub|main]` → `{ "recordings": [Recording] }`
<!-- HD card files (2026-10-17) -->
`stream` (default `sub`): which of the card's files. A Reolink camera
records both streams to its card at once (it has no setting to choose
one), so `main` lists the same moments in HD: about three times the size,
and slower to open at the card's 300–550 KB/s. Each stream is a search
of its own (one pauses the E1 Pro's video for about 10 s).
```json
{ "id": "TXA0UmVj…", "start": "2026-10-08T10:51:52.000Z", "end": "2026-10-08T10:52:21.000Z",
  "sizeBytes": 897029, "stream": "sub" }
```
- `date` is camera-local. Times are UTC: the hub places the camera's local
  times using its clock and DST setting.
- On a Reolink E1 Pro these are motion recordings of about 30 s.
- `id` is opaque.

### `GET /v1/cameras/{id}/recordings/{recordingId}` → `video/mp4` (supports `Range`)
Streamed from the camera. Ids the camera couldn't have given are a 404.
Opening one from the start is logged as `watched` with detail `sd`.

<!-- the card's week (2026-10-17) -->
### The card's recording schedule
When the camera records to its card, hour by hour, per trigger (Reolink
`GetRecV20` / `SetRecV20`'s `schedule.table`). Cameras with
`capabilities.sdCard`; others, or a card without schedules, `409
unsupported`. Owners and admins (camera settings); activity log
`cameraSettings` with detail `sdSchedule`. The switches in the `recording`
settings section (on, overwrite, pre/post recording, `recordAlways`) stay
there; `recordAlways` is `timer`'s week all on.

#### `GET /v1/cameras/{id}/sd-schedule` (owner, admin) → `SdSchedule`
```json
{ "revision": "5c1d9e2a7b3f4068",
  "schedule": [ { "trigger": "motion", "hours": "1111…(168)" }, { "trigger": "person", "hours": "…" },
                { "trigger": "pet", "hours": "…" }, { "trigger": "timer", "hours": "0000…" } ],
  "streams": ["main", "sub"] }
```
(`fixtures/clips/sd_schedule.json`.)
- `schedule`: one week per trigger the camera has, as for email and FTP
  (`AlarmWeek`: 168 characters, `1` where it records, Sunday 00:00 first,
  in the camera's clock). `motion`, `person`, `vehicle`, `pet` record
  while that's detected (with the pre/post recording seconds); `timer`
  records around the clock in those hours. Triggers the hub doesn't name
  stay as they are.
- `streams`: what the card records each time (Reolink: both, always; HD
  files are `GET …/recordings?stream=main`).

#### `PUT /v1/cameras/{id}/sd-schedule` (owner, admin) `SdSchedulePatch` → `SdSchedule`
```json
{ "revision": "5c1d9e2a7b3f4068", "schedule": [ { "trigger": "timer", "hours": "…" } ] }
```
(`fixtures/clips/sd_schedule_patch.json`.) Lists only the weeks that
change; the reply is read back from the camera. Errors as for detection
settings: `400 invalid_request` (a week that isn't 168 hours of `0`/`1`, a
trigger twice), `409 unsupported` (a trigger the camera doesn't have),
`409 setting_changed` (stale `revision`), `409 camera_offline` (a write may
have landed: reload, never replay).

## Cloud recording

Clips uploaded to Camstead cloud's bucket, paid per camera by the hub
owner's account (ADR 0029, `contracts/recording.md`: plans, prices, the
storage layout, sealing). The hub asks the cloud what to upload (every 15
minutes, at once after `refresh`), writes 60-second segments or event clips
to a local spool, seals each one with its own key and uploads it with
short-lived credentials limited to that camera's streams. Its own recording
(History clips, the storage target) never changes: when a plan ends, uploads
stop, the spool is dropped, and the hub records only to its own storage, as
before. Cloud clips stay playable here until their `deleteAt`.

### `GET /v1/cloud-recording` → `CloudRecording`
Every camera in the device's scope, with or without a plan (the plan builder
prices from `usage`).
```json
{
  "available": true, "checkedAt": "2026-10-12T18:00:00.000Z", "lastError": null,
  "timeZone": "America/New_York",
  "cameras": [
    { "cameraId": "0192…", "state": "active",
      "streams": [ { "stream": "sub", "record": "continuous", "retentionDays": 7, "schedule": null } ],
      "recording": ["sub"], "singleStream": false, "endedAt": null, "deleteAt": null,
      "usage": { "mainBps": 3000000, "subBps": 1000000, "eventsPerDay": 50, "eventSecondsPerDay": 1250,
                 "awayPermille": 500, "estimated": ["awayPermille"] },
      "upload": { "pending": 0, "uploaded": 12, "uploadedBytes": 90000000,
                  "lastUploadAt": "2026-10-12T17:59:00.000Z", "lastError": null } }
  ]
}
```
- `available`: the hub's helper offers cloud recording (false for a home-only
  hub or a self-hosted helper, which answers `404`). False with no `checkedAt`:
  no answer yet (`lastError` says why, a `401` right after linking), not
  "not offered".
- `state`: `active` | `ended` (no uploads; clips playable until `deleteAt`) |
  `off` (no plan). `recording`: the streams writing a segment now.
- `singleStream`: the camera serves one stream at a time (the E1 family,
  `CameraDriver::single_stream`): a plan for it has one stream.
- `upload.pending`: segments waiting in the spool (at most 1 GiB; the oldest
  go first when it's full, or when the cloud can't be reached for 24 h).
- `timeZone`: the hub's (Home/Away settings), for schedules and dates.

### `POST /v1/cloud-recording/refresh` (owner) → `CloudRecording`
Asks the cloud now (after the plan changed), then answers like `GET`. The
hub also asks again for the rest that follows the plan, behind the answer
(`homes.md` §9 "When the plan changes"; hubs after 1.0.6). Asking twice
changes nothing, so the app retries it on another address or away.

### `GET /v1/cameras/{id}/cloud-clips/days?month=YYYY-MM` → `{ "days": [11, 12] }`
### `GET /v1/cameras/{id}/cloud-clips?date=YYYY-MM-DD` → `{ "clips": [CloudClip] }`
Listed from the bucket (the day is the hub's local day), newest first. `409
cloud_unavailable` when the hub has no read credentials (no plan, or the
cloud can't be reached and its last ones expired).
```json
{ "id": "r7~sub~2026-10-12~1791828000000_60000_c_0192a8f0-0000-7000-8000-00000000c101.mp4.sealed",
  "cameraId": "0192…", "stream": "sub", "kind": "continuous",
  "startedAt": "2026-10-12T18:00:00.000Z", "durationMs": 60000, "sizeBytes": 7500210,
  "sealed": true }
```
`kind`: `event` | `continuous`. `id` is opaque.

### `GET /v1/cameras/{id}/cloud-clips/{clipId}` → `video/mp4` (supports `Range`)
Fetched from the bucket and, when sealed, decrypted by the hub. A clip
whose seal doesn't check out is `502 cloud_clip_damaged`.

A clip the ingest sealed with the owner's key (`….mp4.sealed` in `CSA1`,
ADR 0035; cameras that upload themselves) opens only with that key: without
it, `409 needs_key` with the key's id, so the app can ask for the recovery
code or a key file.
```json
{ "error": { "code": "needs_key", "message": "…", "details": { "keyId": "7t2IPaCpRRWT3Ao45YP7dw" } } }
```

### `PUT /v1/cloud-recording/keys` (owner) → `204`
The hub inside the app only (Phone only; any other hub: `409
not_this_phone`). The app hands it the keyring it holds; the hub keeps it in
memory, never on disk, and replaces what it had.
```json
{ "keys": [ { "keyId": "7t2IPaCpRRWT3Ao45YP7dw", "seed": "<32 bytes, base64url>" } ] }
```
`400` when a seed isn't 32 bytes or its public key's id isn't `keyId`
(`contracts/recording.md`, "Encrypted with your key"). Fixtures:
`cloud_recording_keys.json`, `error_needs_key.json`.

## Recording to the hub

Per camera (ADR 0036): no video, event clips (the default, as before),
24/7, or a schedule. Continuous video is cut into one-minute segments, kept
on the hub's disk like clips and copied to the storage target with them
(`Clip.continuous`; `GET /v1/clips/{id}` plays one from the hub or the
target). History (`GET /v1/clips`) leaves them out unless saved; the
timeline shows them. Fixtures: `fixtures/timeline/` (its own manifest,
round-tripped from Rust and Dart).

### `GET /v1/cameras/{id}/local-recording` (owner, admin) → `LocalRecording`
### `PUT /v1/cameras/{id}/local-recording` (owner, admin) `LocalRecordingPlan` → `LocalRecording`
```json
{ "plan": { "record": "continuous", "stream": "sub", "retentionDays": 7, "schedule": null, "audio": true },
  "singleStream": true, "continuous": true, "streams": ["main", "sub"],
  "audio": { "available": true, "followsCamera": true },
  "status": { "recording": true, "capturing": true, "stream": "sub", "waitingSince": null, "reason": null,
              "segments": 1440, "bytes": 5832000000, "oldestAt": "2026-10-16T14:00:00.000Z" } }
```
<!-- clip audio (2026-10-17) -->
- `plan.audio`: the camera's sound in the hub's video of it (event clips,
  manual recordings, 24/7; see "Clips"). On by default; a plan saved
  before the field reads as on.
- `audio.available`: the hub can keep the camera's sound now: its stream
  carries AAC-LC (`capabilities.audio`) and, where the camera has its own
  Record audio, that is on. `audio.followsCamera`: the camera has its own
  Record audio (Reolink: Camera settings → `sounds` → `recordAudio`, which
  is the card's too). The hub follows it: with it off, the hub's clips
  leave the sound out, even though the E1 Pro's RTSP keeps sending it. The
  hub reads it about every 10 minutes and at once when it's changed
  through the hub. `plan.audio` off leaves sound out of the hub's copies
  only. Older hubs leave `audio` out (video only).
- `plan.record`: `off` (events keep their pictures, no video), `events`
  (each event's clip), `continuous` (24/7) or `schedule`; the last two
  record event clips too. `schedule` is the cloud plans' own
  (`contracts/recording.md` → `StreamPlan`: hours on days in the hub's time
  zone, or `{ "kind": "mode", "mode": "away" }`), `null` otherwise.
- `plan.stream`: where continuous video comes from, one per camera. On a
  camera that serves one stream at a time (`singleStream`, the E1 family)
  a `sub` plan never holds the sub stream: it records what flows, sub, or
  main while someone watches HD (each segment says which). A `main` plan
  holds main as HD does.
- `plan.retentionDays` (1–365): how long continuous video is kept,
  everywhere (event clips follow Clip storage's own days). When the disk is
  full, "delete oldest" frees the oldest segments before any event clip;
  "stop recording" stops continuous video too (a `disk_full` gap).
- `continuous` false: a battery camera, which records events only
  (`409 unsupported` for 24/7 or a schedule). A stream the camera doesn't
  have is `409 unsupported`; a bad plan `400 invalid_request`.
- `status`: `recording` while continuous video is wanted (24/7, or the
  schedule is on); `capturing` while video is written; otherwise
  `waitingSince` and `reason` (below). `segments`, `bytes`, `oldestAt`:
  what's kept (saved segments are History clips and not counted).
- The hub inside the app (Phone only) records like any hub, but only while
  the app runs: the app says so.

**Segments.** A segment ends at the first keyframe past 60 s and the next
starts with that keyframe: contiguous, no frame lost or repeated. Each is
placed by the camera's own clock (its RTP timestamps, anchored to the
hub's), so frames a camera catches up with after a pause land where they
were filmed; a camera clock that drifts is put right at the next segment.
A segment ends early, and a gap begins, when the camera sends nothing for
3 s, its timestamps jump over 2 s or start again (a reboot, a reconnect),
privacy mode starts, the disk is full, the hub falls behind or was paused
(Phone only in the background). The wait for the first keyframe when
recording starts isn't a gap unless it lasts 10 s; holes under 1 s never
are. `GET /v1/storage` counts unsaved segments apart (`continuousCount`,
`continuousBytes`, left out when there are none).

### `GET /v1/cameras/{id}/timeline?date=YYYY-MM-DD[&sources=hub,cloud,sd]` → `Timeline`
One camera's day (the hub's local day, `ModeAutomation.timeZone`) from
every source the hub knows, in order. Any device that sees the camera.
```json
{ "cameraId": "0192…", "date": "2026-10-17", "timeZone": "America/New_York",
  "from": "2026-10-17T04:00:00.000Z", "to": "2026-10-18T04:00:00.000Z",
  "items": [
    { "source": "continuous", "start": "…", "end": "…", "stream": "sub", "segments": 41, "recording": false },
    { "source": "clip", "start": "…", "end": "…", "clipId": "0192…", "kinds": ["person"], "manual": false, "kept": false, "recording": false },
    { "source": "event", "start": "…", "end": "…", "eventId": "0192…", "kind": "motion" },
    { "source": "sd", "start": "…", "end": "…", "recordingId": "TXA0…", "stream": "sub" },
    { "source": "cloud", "start": "…", "end": "…", "cloudClipId": "r7~sub~…", "stream": "sub", "kind": "event" },
    { "source": "gap", "start": "…", "end": "…", "reason": "no_video", "ongoing": false }
  ],
  "sources": { "hub": "ok", "sd": "ok", "cloud": "ok" } }
```
- `from`/`to`: midnight to midnight (23 or 25 hours across DST).
- `continuous`: segments within 1 s of each other joined into a run;
  `recording` while its last one is written. Played from a moment with
  `GET /v1/cameras/{id}/segments?at=`.
- `clip`: an event clip or a manual recording (`GET /v1/clips/{id}`).
  `event`: an event with no video (recording off, the disk full; `end`
  null while it goes on).
- `sd`: the camera's SD card (`GET /v1/cameras/{id}/recordings/{id}`),
  `cloud`: Camstead cloud (`GET /v1/cameras/{id}/cloud-clips/{id}`).
- `gap`: continuous video was wanted and the hub got none. `reason`:
  `no_video` (the camera sent nothing), `privacy`, `disk_full`,
  `hub_paused` (the hub wasn't running or fell behind). `ongoing` is the
  wait going on now (`end` is now).
- `sources`: `ok`, `off` (no card, no cloud plan), `unavailable` (there,
  not readable now: the camera offline or asleep, the cloud out of reach)
  or `skipped` (not in `sources=`). An unreadable source never fails the
  day.
- The card is slow, and a search pauses the E1 Pro's video for about 10 s
  (which a camera recording 24/7 shows as a gap): the hub keeps a day's
  card listing 2 minutes for today and 30 for past days, and the app asks
  for `hub,cloud` first, then `sd` alone.

### `GET /v1/cameras/{id}/segments?at=<RFC 3339>&limit=5` → `{ "segments": [Clip] }`
Continuous segments in order (`limit` 1–50): the one holding `at` (or the
next one after it), then those after it. Each is a `Clip` with
`continuous: true`, played with `GET /v1/clips/{id}` (`Range` supported).
A segment can be saved (`PATCH /v1/clips/{id}` `kept`), which makes it a
History clip, or cut into a new clip (`POST …/trim` with `saveAsNew`;
in place is `400`: the minutes join up).

## Time lapse

<!-- time lapse (2026-10-17, ADR 0039) -->
Per camera, built by the hub for any camera and driver, with no
re-encoding: one of the stream's keyframes (which decode on their own)
every `intervalSeconds` for `spanMinutes`, each written as one frame of an
MP4 that plays at `fps`. It's a kept clip (`Clip.timelapse`), so History
lists it and the storage target copies it once it ends. Started and
stopped by hand, or every day at a local time. Reolink's own time lapse
isn't used: nothing in its documented API or in reolink_aio starts one or
reads one back (ADR 0039). Fixtures: `fixtures/timelapse/` (its own
manifest, round-tripped from Rust and Dart).

**Who:** owners and admins, like recording to the hub. Activity log:
`cameraSettings` with detail `timelapse` (settings saved),
`recordingStarted` / `recordingStopped` with detail `timelapse`.

### `GET /v1/cameras/{id}/timelapse` (owner, admin) → `Timelapse`
### `PUT /v1/cameras/{id}/timelapse` (owner, admin) `TimelapseSettings` → `Timelapse`
```json
{ "settings": { "intervalSeconds": 10, "spanMinutes": 60, "fps": 30, "stream": "sub", "daily": null },
  "running": { "clipId": "0192…", "startedAt": "…", "endsAt": "…", "frames": 42, "stream": "sub",
               "scheduled": false, "capturing": true },
  "singleStream": true, "streams": ["main", "sub"], "available": true }
```
(`fixtures/timelapse/timelapse.json`; idle with a daily time:
`timelapse_idle.json`; the request: `timelapse_settings.json`,
`timelapse_settings_daily.json`.)
- `intervalSeconds` 1–3600: at most one frame each, the first keyframe at
  or after it is due (a camera with a keyframe every 4 s gives at most one
  frame every 4 s). After a hole (the camera offline, privacy mode) it
  goes on from the next keyframe, never with a burst.
- `spanMinutes` 1–10080 (a week); `fps` one of 10, 12, 15, 20, 24, 25, 30,
  50, 60. At most 50,000 frames (`400 invalid_request`); the file stops at
  1 GiB (the clip ends early).
- `stream`: `sub` (Standard) or `main` (HD). On a camera that serves one
  stream at a time (`singleStream`, the E1 family) a `sub` time lapse holds
  nothing: it takes sub's keyframes while sub flows, so the minutes someone
  watches HD are missing from it. A `main` one holds main, as HD does. A
  stream the camera doesn't have is `409 unsupported`.
- `daily`: every day at `start` (`HH:MM`) in `timeZone` (a time skipped by
  DST moves forward; one that happens twice is the first), for at most a
  day. A hub that was off at the start time still takes what's left of
  that day's span. `null`: only by hand.
- `running`: the time lapse being taken (its clip is `recording` until it
  ends); `capturing` while frames come (false while the camera sends
  nothing, is in privacy mode, or serves HD on a single-stream camera).
  A hub that restarts goes on with the same clip.
- `available` false: a battery camera (it would stay awake); `PUT` and
  `start` answer `409 unsupported`.
- Saving settings while one runs changes the next one, not this one.

### `POST /v1/cameras/{id}/timelapse/start` (owner, admin) → `Timelapse`
Starts one now with the saved settings (ending `spanMinutes` from now).
Starting while one runs answers the running one. `409 privacy`,
`507 disk_full` (Clip storage's rule).

### `POST /v1/cameras/{id}/timelapse/stop` (owner, admin) → `Timelapse`
Ends it now; what it took is kept. A time lapse that never got a frame is
deleted (`clipDeleted` on the WebSocket). Stopping when none runs is a
no-op.

## Automations

<!-- automations (2026-10-17, ADR 0038) -->
"When this, do that", run by the hub for every camera and driver. A rule
has a trigger (**when**), optional conditions (**if**) and up to 10 steps
(**then**), run in order, each after an optional delay. Fixtures:
`fixtures/automations/` (its own manifest, round-tripped from Rust and
Dart). The hub inside the app (Phone only) runs them only while the app
runs; the app says so.

**Who:** owners and admins read and change them (like Home & Away's
automation and the camera settings: they act on every camera, and
webhooks send what happened outside the hub). Activity log:
`automationChanged` (detail `created`, `changed`, `on`, `off` or
`deleted`, the rule as the subject) and `automationRan` (detail `ok`,
`failed` or `test`; actor `Automation`). What a run does is logged too,
with actor `Automation: <name>`: `mode`, `privacy`, `light`, `siren`.

### `Automation`
```json
{ "id": "0192…", "name": "Person at night", "enabled": true,
  "trigger": { "kind": "detection", "detections": ["person"], "cameras": ["0192…"] },
  "conditions": { "hours": { "days": ["mon", …], "start": "22:00", "end": "06:00", "timeZone": "Europe/Lisbon" } },
  "cooldownSeconds": 60,
  "actions": [
    { "action": "light", "camera": "trigger", "seconds": 60, "brightness": 100 },
    { "action": "push" },
    { "action": "record", "camera": "0192…", "seconds": 30 },
    { "action": "webhook", "url": "http://192.168.1.20:8123/api/webhook/porch", "header": "X-Camstead-Secret", "hasSecret": true },
    { "action": "preset", "camera": "trigger", "preset": 3, "delaySeconds": 2 } ],
  "lastRun": { "at": "…", "cause": { "kind": "detection", "cameraId": "0192…", "cameraName": "Porch",
               "detection": "person", "eventId": "0192…" },
               "ok": false, "results": [ { "action": "light", "outcome": "ok" },
               { "action": "webhook", "outcome": "failed", "reason": "timeout" } ] },
  "createdAt": "…" }
```
(`fixtures/automations/automation.json`, `automation_mode.json`.)

**When** (`trigger.kind`):
- `detection`: one of `detections` (`motion`, `person`, `vehicle`, `pet`,
  `visitor` = a doorbell press, `cry`) starts on one of `cameras` (empty:
  any camera). Every press is a trigger, also those the doorbell's ring
  limit keeps quiet.
- `mode`: the hub switches to `mode` (`home` | `away`), whoever switched it
  (someone arrives, everyone left, a schedule, a person, MQTT).
- `combined` (ADR 0042, `fixtures/automations/automation_combined.json`,
  `automation_request_combined.json`, `automation_request_any.json`):
  2–5 `triggers`, each a `detection` or a `mode` (never another
  `combined`).
  ```json
  { "kind": "combined", "match": "all", "withinSeconds": 30, "inOrder": true,
    "triggers": [ { "kind": "detection", "detections": ["person"], "cameras": ["<porch>"] },
                  { "kind": "detection", "detections": ["person"], "cameras": ["<driveway>"] } ] }
  ```
  - `match: "any"`: any one of them sets the rule off (one cooldown for
    all). No `withinSeconds` or `inOrder`.
  - `match: "all"`: each of them, the first to the last within
    `withinSeconds` (1–3600, required); with `inOrder`, in the order
    listed (each no earlier than the one before). The rule runs at the
    one that completes it, which is the run's `cause` (and its camera the
    `trigger` camera). Each trigger needs its own detection: one event
    never counts for two, even when the triggers overlap ("a person
    anywhere", then "a person on the porch"). Once it ran (or was held
    back) it starts afresh, so the same detections never count again.
    What it waits for is kept in memory: changing, switching or deleting
    the rule, or restarting the hub, starts it afresh.

**If** (`conditions`, left out when empty):
- `mode`: only while the hub is in that mode (not with a `mode` trigger,
  combined ones included).
- `hours`: only within these hours, a guest's hours' rules: `days` are the
  days a span starts, local `HH:MM` in `timeZone`, past midnight when the
  end is earlier, DST-safe.
- `cameras` (ADR 0042): up to 5 conditions on cameras, all of which must
  hold when the rule would run (a camera id each; not `trigger` or `all`):
  ```json
  "cameras": [ { "camera": "<indoor>", "state": "privacyOn" },
               { "camera": "<garden>", "state": "notSeen", "detections": ["person", "vehicle"], "withinSeconds": 300 } ]
  ```
  `state`: `privacyOn`, `privacyOff` (reachable and not in privacy mode),
  `online` (reachable: `online` or `privacy` status), `offline` (anything
  else: `offline`, `connecting`, `auth_failed`), `seen` (one of
  `detections` is going on, or was within `withinSeconds`, 1–3600) or
  `notSeen` (none of them). Only `seen` and `notSeen` take `detections`
  (at least one) and `withinSeconds`. What the camera saw is what the
  hub's events said since it started. A camera that's gone holds nothing,
  so the rule doesn't run (removing it switches the rule off, below).

**Then** (`actions`, 1–10; `delaySeconds` 0–3600 waits before a step):
- `camera` on a step: a camera id, `trigger` (the camera that saw it;
  detections only) or `all` (every camera that can do it; not for
  `record` and `preset`).
- `push`: the alert, through the alert pipeline: each phone's scope, muted
  cameras and kinds and quiet hours apply. In Away mode the hub pushes
  the alert anyway, so the step is `skipped` (`already_sent`). After a
  mode change or in a test it's a notice (`push.md` → Notices,
  `"notice": "automation"`, the rule's name as `deviceName`) to owners,
  admins and members, quiet hours applied.
- `email`: the hub's own mail (`/v1/hub/email`'s server and recipients,
  whether its alert mail is on or not; its rate applies), with the
  event's picture. `skipped` with `not_set_up`, or `needs_hub` in Phone
  only.
- `record`: a clip on that camera for `seconds` (5–120), from a few
  seconds before, like an event's; titled with the rule's name. It
  records even when the camera's own events don't (Recording to the hub
  off). `skipped` (`disk_full`) while new clips wait.
- `light`: the floodlight on (`brightness` 0–100, optional) and off again
  after `seconds` (5–3600; a later run extends it).
- `preset`: turn to a saved PTZ preset (`POST …/ptz` `preset`).
- `privacy`: privacy mode `on` or off.
- `mode`: switch the hub to `home` or `away` (`changedBy` "Automation:
  <name>"). It can set off other rules, at most 3 deep.
- `webhook`: POST the run (`Payload`, below) as JSON to `url` (`http` or
  `https`, no login in it), 10 s at most, no redirects followed. `secret`
  goes in the `header` header (default `X-Camstead-Secret`); it's
  write-only: never shown back (`hasSecret`), never logged, and only the
  host is logged. 2xx is `ok`, anything else `failed` (`refused`,
  `timeout`).
- `mqtt`: publish the run (`Payload`) on `<prefix>/automation/<id>`, not
  retained (`contracts/mqtt.md`). `skipped` (`mqtt_off`) without the
  bridge.
- `siren`: sound the camera's siren for `seconds` (1–60). **Loud**: the
  app marks it, and a test run never sounds it (`skipped`, `test`).

**Loops and noise:** a rule doesn't run again while it runs (its delays,
a light still on) nor within `cooldownSeconds` (10–86400, default 60)
after it started or finished, so a floodlight that sets off motion, or a
preset that turns the camera, can't set the same rule off again. A mode
change made by an automation sets off other rules at most 3 deep, and the
hub runs at most 30 automations a minute in all. A rule held back is
logged, not run later.

**Results** (`lastRun`, null before the first run, kept with the rule):
`cause` is `detection` (with the camera and event), `mode` (with
`changedBy`) or `test`; each step's `outcome` is `ok`, `failed` or
`skipped`, with a `reason`: `camera_offline`, `unsupported`, `privacy`,
`not_set_up`, `mqtt_off`, `needs_hub`, `already_sent`, `test`, `nobody`
(no phone took the push), `rate`, `refused`, `timeout`, `disk_full`,
`unchanged`, `failed`. Clients show unknown reasons generically. `ok`
when no step failed.

### `GET /v1/automations` (owner, admin) → `AutomationList`
`{ "automations": [Automation], "mqtt": true, "email": false }`
(`fixtures/automations/automation_list.json`), in the order they were
made. `mqtt`: the bridge is on; `email`: the hub's email can send (a
server, a sender and a recipient, and not Phone only).

### `POST /v1/automations` (owner, admin) `AutomationRequest` → `201 Automation`
### `PUT /v1/automations/{id}` (owner, admin) `AutomationRequest` → `Automation`
```json
{ "name": "Person at night", "enabled": true,
  "trigger": { "kind": "detection", "detections": ["person", "visitor"], "cameras": ["0192…"] },
  "conditions": { "mode": "away", "hours": { … } }, "cooldownSeconds": 120,
  "actions": [ { "action": "webhook", "url": "https://…", "header": "Authorization", "secret": "Bearer 7f3a9c" }, … ] }
```
(`fixtures/automations/automation_request.json`,
`automation_request_mode.json`.) `enabled` defaults to true and
`cooldownSeconds` to 60. A webhook step without `secret` keeps the one
saved for the same `url` and `header` (a new address never gets an old
secret); `""` clears it. `400 invalid_request`: a name that isn't 1–60
characters on one line, no detection, a camera the hub doesn't have or
named twice, `trigger` as the camera of a mode rule, a mode condition on a
mode rule, a switch to the mode that set it off, hours that can't be read,
numbers out of range, a webhook address or header that can't be used, 50
rules already; a `combined` trigger with fewer than 2 or more than 5
triggers, one inside another, `all` without `withinSeconds`, `any` with a
window or an order; a camera condition that isn't one of the hub's
cameras, `seen`/`notSeen` without detections or a time, more than 5 of
them.

### `PATCH /v1/automations/{id}` (owner, admin) `{ "enabled": false }` → `Automation`
Switches a rule on or off (`fixtures/automations/automation_patch.json`).

### `DELETE /v1/automations/{id}` (owner, admin) → `204`

Removing a camera (`DELETE /v1/cameras/{id}`) takes it out of every rule
that names it: a rule whose trigger named only it, or left with nothing
to do, is switched off (an empty camera list would mean any camera). So
is a rule with a condition on it (the condition goes: kept, it would
never hold; dropped, the rule would run more than it did).

### `POST /v1/automations/{id}/test` (owner, admin) → `AutomationRun`
Runs the steps now, whatever the conditions, cooldown or the rule's
switch, and answers when they're done (delays are skipped). `cause` is
`test`; a `trigger` camera is the rule's first camera (a `combined`
trigger's first detection's; none for "any camera": those steps are
`skipped`, `unsupported`); the siren is never
sounded (`skipped`, `test`); `push` sends a notice. Becomes `lastRun`
(`fixtures/automations/automation_run_test.json`). `409 automation_running`
while the rule runs.

### `Payload` (webhooks and MQTT)
```json
{ "v": 1, "hubId": "0192…", "hubName": "Home",
  "automation": { "id": "0192…", "name": "Person at night" }, "at": "…",
  "cause": { "kind": "detection", "cameraId": "0192…", "cameraName": "Porch", "detection": "person", "eventId": "0192…" } }
```
(`fixtures/automations/payload.json`, `payload_mode.json`.) Headers:
`Content-Type: application/json`, `User-Agent: Camstead-Hub/<version>`
and the secret's. No pictures, passwords or addresses.

<!-- exporting 24/7 video (2026-10-17) -->
### Exporting a span of continuous video
One MP4 from a camera's continuous segments between two moments, joined
without re-encoding (the segments are cut at keyframes), to save or share.
Any device that sees the camera, like the segments. Fixtures:
`fixtures/clips/` (its own manifest, from Rust and Dart).

#### `POST /v1/cameras/{id}/exports` `ExportRequest` → `201 Export`
```json
{ "from": "2026-10-17T18:37:00.000Z", "to": "2026-10-17T18:40:00.000Z", "stream": "sub" }
```
- At most **1 hour** (`to - from`, 1 s to 3600 s); `stream` is optional
  (the one with the most video in the span; one stream per export).
- The segments overlapping the span, cut to it at keyframes (so up to a
  keyframe interval more on each side: 1–4 s on the E1 Pro), joined in
  order: the export's length is the sum of what it holds. Holes in the
  span (gaps, the other stream's minutes) are left out and counted in
  `skippedMs`. Video and sound stay in step across every join (sound,
  when the segments have it: missing sound is silence).
- The hub writes the file in the background: `state` is `preparing`
  until it's `ready` (or `failed`, with `error`). Poll
  `GET /v1/exports/{id}` about once a second.
- Errors: `400 invalid_request` (a time that isn't one, `to` not after
  `from`, over an hour, a stream the camera doesn't have), `409 no_video`
  (no continuous video in the span), `409 disk_full` (no room for the
  copy under Clip storage's keep-free rule), `409 busy` (this device
  already prepares one; four at most kept at once, the oldest ready one
  goes first).

#### `GET /v1/exports/{id}` → `Export`
```json
{ "id": "0192…", "cameraId": "0192…", "state": "ready", "error": null,
  "from": "2026-10-17T18:37:00.000Z", "to": "2026-10-17T18:40:00.000Z", "stream": "sub",
  "startedAt": "2026-10-17T18:36:58.932Z", "durationMs": 182000, "sizeBytes": 1480211,
  "segments": 4, "skippedMs": 0, "audio": true, "expiresAt": "2026-10-17T19:41:02.000Z" }
```
- `startedAt`: where the video begins (the first keyframe kept);
  `durationMs`, `sizeBytes`: the file's; `segments`: how many it joined;
  `audio`: it has a sound track.
- Kept for an hour after it's ready (`expiresAt`), or until `DELETE`, or
  until the hub restarts. Only its device (and the owner or an admin)
  reads or deletes it.

#### `GET /v1/exports/{id}/video` → `video/mp4` (supports `Range`)
`409 export_preparing` while it isn't ready. Large files are fetched in
parts with `Range` (through the remote tunnel too).

#### `DELETE /v1/exports/{id}` → `204`

<!-- the camera's own rules (2026-10-17, ADR 0042) -->
## The camera's own rules

Some cameras keep "when this, do that" rules themselves, made in their
maker's app (Reolink's smart linking: `supportIfttt` or the Baichuan
`linkages` ability; reolink_aio lists them with Baichuan 685 and 668 and
switches them with 667). The hub lists them and switches them on or off;
what they do can't be read, so it isn't shown or changed (the hub's own
automations do that for every camera). Where `capabilities.cameraRules`
says so; elsewhere `409 unsupported`.

### `GET /v1/cameras/{id}/camera-rules` (owner, admin) → `CameraRules`
```json
{ "rules": [ { "id": 0, "name": "Night alarm", "enabled": true },
             { "id": 3, "name": "Porch light", "enabled": false } ] }
```
(`fixtures/hub/camera_rules.json`; none: `camera_rules_none.json`.) Read
fresh from the camera each time; `id` is the camera's own number for the
rule, `name` as the camera has it.

### `PUT /v1/cameras/{id}/camera-rules/{ruleId}` (owner) `{ "enabled": false }` → `CameraRules`
(`fixtures/hub/camera_rule_patch.json`.) Switches one rule, then answers
with the rules read back. The camera's own reply is sent back with only
the switch changed, so what the hub can't read stays as it was. `404` for
a rule the camera doesn't have. Activity log: `cameraSettings` with detail
`cameraRules`, the camera as the subject.

## Activity log

### `GET /v1/audit?before=&limit=` (owner, admin) → `{ "entries": [AuditEntry], "nextBefore": "…" | null }`
Newest first. Entries are kept 90 days.
```json
{ "id": "0192…", "at": "…", "actor": "Pixel 9", "deviceId": "0192…", "action": "watched",
  "subject": "Front door", "subjectId": "0192…", "detail": "main" }
```
- `actor` is a device's name, or what the hub did by itself (`"Schedule"`,
  `"Everyone left"`, `"Sam is home"`). For those, `deviceId` is null.
- `subject` is the camera or device the action was done to, with its name
  at the time.
- `action` values, with their `detail`:
  - `paired` (the role), `deviceRemoved`, `inviteCreated` (the role it
    gives), `hubRenamed` (the new name), `cloudChanged` (`camstead` |
    `custom` | `off`).
  - `mode` (`home` | `away`), `automationSaved` (Home & Away's
    automation).
  - `automationChanged` (`created` | `changed` | `on` | `off` |
    `deleted`), `automationRan` (`ok` | `failed` | `test`), with the rule
    as the subject ("Automations").
  - `cameraAdded`, `cameraRenamed`, `cameraRemoved`, `cameraSettings` (the
    section).
  - `cardFormatted`: the camera's card was formatted (2026-10-17), with the
    camera as the subject.
  - `hubTimeChanged` (the hub's new zone, or `on` | `off` for camera time
    from the hub); the hub's own writes to a camera's time are
    `cameraSettings` (`timeZone`, `timeSync`) by "Hub time".
  - `privacy`, `light`, `siren` (`on` | `off`).
  - `watched` (live video: `main` | `sub`; a recording from the SD card:
    `sd`), `talked`.
  - `recordingStarted`, `recordingStopped`.
  - `eventDeleted` (the kind), `clipDeleted`.
  - `storageSaved` (`hub` | `folder` | `s3`).
  - `roleChanged` (the new role), `accessChanged` (`all` | `some`), with
    the device as the subject.
  - `groupCreated`, `groupChanged`, `groupDeleted`, with the group as the
    subject.
  - `emailSaved` (`on` | `off`): the hub's own email settings.
  - `accountLinked` (the account's masked email), `accountUnlinked` (by
    "Camstead account" when the account unlinked it), `rejoined` (the
    role), `restored` (the backup's date), `joinApproved` (the role, with
    the camera as the subject) (`homes.md`).
  - Access requests (ADR 0107): `pairRequested` (the asking phone's name
    as actor and subject, `subjectId` the request, `deviceId` null;
    detail `away` through the rendezvous), `pairApproved` (the role, the
    new device as the subject), `pairDenied` (the asking phone as the
    subject).
  - `aiSwitched`: the hub's local AI (`detection on`, `search off`,
    `captions on`; no subject) or a camera's use of it (`on` | `off`, the
    camera as the subject); `soundSwitched` (`loud on` | `loud off` |
    `cry on` | `cry off`, the camera as the subject) (2026-12-05).

  Clients show unknown actions generically.

## People: roles, scopes and guests (ADR 0009)

Each paired device has one **role**, and a **scope** that narrows which
cameras the role applies to. The hub enforces both on every route, live
session, WebSocket message and push, so a modified app learns nothing more.

| | Owner | Admin | Member | Viewer | Guest |
|---|---|---|---|---|---|
| See cameras, snapshots, live video (and its audio), events, clips, SD recordings | all | all | scope | scope | scope, in hours |
| … with live view or history off (`permissions`, ADR 0042), camera by camera (`cameraPermissions`, ADR 0046) | – | – | can be | can be | can be |
| PTZ, siren, light, privacy, talk, manual recording, keep/rename/trim clips | ✓ | ✓ | scope | – | – |
| Read and set Home/Away, read automation, share presence | ✓ | ✓ | ✓ | – | – |
| Add, remove, rename and configure cameras; discovery; delete events and clips; storage (`/v1/storage*`); `PUT` automation; groups; the activity log | ✓ | ✓ | – | – | – |
| Invite and edit people | any role but owner | member, viewer, guest | – | – | – |
| Hub name, away access (`/v1/hub/cloud`), handing over ownership | ✓ | – | – | – | – |
| The Camstead account link, backups and restore (`/v1/hub/account`, `/v1/hub/backup*`, `/v1/hub/restore`) | ✓ | – | – | – | – |
| The hub's own email (`/v1/hub/email*`); changing and testing a camera's own email and FTP (reading them: owners and admins) | ✓ | – | – | – | – |
| Switching a camera's codec (`PUT /v1/cameras/{id}/codec`; reading it: owners and admins) | ✓ | – | – | – | – |
| Accepting an RTSPS camera's new certificate (`POST /v1/cameras/{id}/certificate`, ADR 0055) | ✓ | – | – | – | – |
| Approve a request to join (`/v1/join-requests/{id}/approve`), the alert history's key (`/v1/hub/history`) | ✓ | ✓ | – | – | – |
| Its own device: `GET /v1/devices/current`, push, presence (above), `GET /v1/ice`, removing itself | ✓ | ✓ | ✓ | ✓ | ✓ |

- **Out of scope is invisible.** A camera outside a device's scope answers
  `404` on every camera route, and its events and clips answer `404` too.
  Lists (`/v1/cameras`, `/v1/events`, `/v1/clips`, `/v1/groups`) leave them
  out.
- **No permission is `403 forbidden`.**
- **One owner per hub.** The first device to pair is the owner. Owners and
  admins always have `scope: {"all": true}`.
- **Viewers' and guests' presence** never counts for Home/Away: their
  `PUT /v1/devices/current/presence` answers `403`.

<!-- share device v2 (2026-10-17, ADR 0042) -->
### `Permissions`: live view and history
```json
{ "live": true, "history": false }
```
(`fixtures/hub/device_limited.json`, `device_access_patch_permissions.json`,
`invite_request_live_only.json`.) What a member, viewer or guest may do
with the cameras in its scope. Owners and admins always have both, and a
device with both leaves `permissions` out (older apps and hubs see the same
JSON as before). At least one is on, else `400 invalid_request`.

- **`live`**: live view (`POST /v1/cameras/{id}/live`, its talk), the
  camera's picture now (`GET …/snapshot`), pan and tilt and presets
  (`POST …/ptz`, `GET …/ptz/presets`) and manual recording (`…/recording`,
  which also needs `history`: it makes a clip). Off: these answer
  `403 live_off` (`fixtures/hub/error_live_off.json`), live sessions
  close at once, and doorbell rings (`ring` messages, ring pushes) don't
  reach it.
- **`history`**: events (`/v1/events*`: list, picture, clip), clips
  (`/v1/clips*`), the card's recordings (`…/recordings*`), the timeline and
  its segments, cloud clips and exports. Off: these answer
  `403 history_off` (`fixtures/hub/error_history_off.json`), and it gets
  no `event`, `clip`, `clipDeleted` or `recordingStopped` messages and no
  alert pushes (an alert opens the event).
- The rest (the camera list and status, privacy, the floodlight, the
  siren for members, Home/Away) follows the role as before.

<!-- per-camera permissions (2026-10-18, ADR 0046) -->
### `CameraPermissions`: live view and history per camera
```json
{ "0192…c2": { "live": false, "history": true } }
```
(`fixtures/hub/device_camera_permissions.json`,
`invite_request_camera_permissions.json`,
`device_access_patch_camera_permissions.json`: live view and history on
the porch, history only on the garden.) Camera id → `Permissions` for the
cameras whose live view or history differ from the device's
`permissions`. Every other camera in its scope, a camera added later
included, follows `permissions`. Owners and admins have none.

- Each entry has at least one on, else `400 invalid_request`.
- An entry for a camera that isn't the hub's is `400 invalid_request`.
- Entries that say what `permissions` says, or name a camera outside the
  scope (groups resolved), are left out when saved.
- Removing a camera removes its entries.
- The checks above, the `403 live_off` and `history_off` answers, the
  closing of live sessions and what reaches the WebSocket and pushes all
  go camera by camera.
- `/v1/events` and `/v1/clips` list only the cameras it may look back
  at. They answer `403 history_off` when none of its cameras allows
  history, or when `cameraId` names one that doesn't.
- `cameraPermissions` is left out when empty, so older apps and hubs see
  the same JSON as before.

### `Scope`
```json
{ "all": true, "groups": [], "cameras": [] }
{ "all": false, "groups": ["0192…"], "cameras": ["0192…"] }
```
- Some groups plus some cameras; requests may leave out empty lists.
- Sharing a group shares the cameras added to it later, and removing a
  camera from the group removes the access.
- Ids of deleted groups and cameras are dropped from every scope.

### `GuestAccess`
```json
{ "until": "2026-10-31T23:59:00.000Z",
  "hours": { "days": ["mon", "tue", "wed", "thu", "fri"], "start": "09:00", "end": "17:00", "timeZone": "Europe/Lisbon" } }
```
- A guest is a viewer with an end date (`until`, at most 366 days ahead)
  and optional set hours.
  - Hours work like `ModeAutomation` rules: local `HH:MM` on `days` (the
    days they start); an `end` before `start` runs past midnight; DST
    follows the same rules.
- **Outside the hours**, camera, event, clip, recording, live and group
  routes answer `403 outside_hours`. Live sessions close, and WebSocket
  messages and pushes stop until the hours start again.
- **After `until`,** the hub removes the device within a minute (activity
  log: `deviceRemoved` by "Guest access ended"). Its token then gets `401`.

### `Device`
```json
{ "id": "0192…", "name": "Pixel 9", "platform": "android", "role": "guest", "pairedAt": "…", "lastSeenAt": "…", "current": true,
  "presence": { "home": true, "at": "…" },
  "scope": { "all": false, "groups": ["0192…"], "cameras": [] },
  "guest": { "until": "…", "hours": { … } },
  "access": "outsideHours", "accessFrom": "2026-10-09T08:00:00.000Z" }
```
- `presence` is only there for devices that share it (see Home / Away).
- `guest` is only there for guests.
- `access`: `active` | `outsideHours`. `accessFrom` is when a guest's hours
  next start; it's absent when no hours start before `until`.
- `lastSeenAt`: its last request, to the minute.
- `permissions` (ADR 0042): only when live view or history is off.
- `watching` (ADR 0042): the cameras it has live sessions on now, left out
  when none (`fixtures/hub/device_limited.json`):
  ```json
  { "id": "0192…", "name": "Nanny phone", "role": "guest", …,
    "guest": { "until": "2026-10-18T08:00:00.000Z" },
    "permissions": { "live": true, "history": false }, "watching": ["0192…"] }
  ```
- `cameraPermissions` (ADR 0046): only when some camera's live view or
  history differ from `permissions`
  (`fixtures/hub/device_camera_permissions.json`). A device reads its own
  in `GET /v1/devices/current` and `access` messages; an older app reads
  `permissions` alone, and the hub still enforces each camera's.

### `GET /v1/devices` → `{ "devices": [Device] }`
Owners and admins get every device; everyone else gets only their own.

### `GET /v1/devices/current` → `Device`
The calling device: its role, scope and access. The app reads it when it
connects and after an `access` message. It also works outside a guest's
hours.

### `PATCH /v1/devices/{id}` (owner, admin) `DeviceAccessPatch` → `Device`
```json
{ "role": "guest", "scope": { "all": false, "groups": ["0192…"] }, "guest": { "until": "…" } }
```
- **Fields:** each one is optional and absent ones stay.
  - `scope` and `permissions` (ADR 0042: `{ "live": true, "history":
    false }`) are ignored for owners and admins; a device made admin
    loses its limits. Between member, viewer and guest it keeps the ones
    it had unless the patch says otherwise.
  - `cameraPermissions` (ADR 0046) replaces every camera's entry. A patch
    with `permissions` and without `cameraPermissions` (an older app's)
    sets every camera to `permissions`, removing the entries. A patch with
    neither keeps the entries for cameras still in scope.
  - `guest` is required when the role becomes `guest`, and dropped when
    it becomes something else.
- **Who may edit whom:**
  - Admins edit members, viewers and guests, and give only those roles.
  - Nobody edits themselves; that's `403`.
- **Handing over ownership:** the owner sends `{"role": "owner"}` for
  another device. That device becomes the owner, and the caller becomes an
  admin. If another change wins the race, the answer is `409 owner_changed`:
  reload and try again.
- **Errors:** unknown group or camera ids, or invalid guest access, give
  `400 invalid_request`.
- **It takes effect at once:**
  - live sessions (and talk) on cameras the device no longer sees close,
    and on every camera whose live view goes off (only those: ADR 0046);
  - the device gets an `access` WebSocket message;
  - the activity log gets `roleChanged` (detail: the new role) and/or
    `accessChanged` (detail: `all` | `some`, also when only `permissions`
    changed).

### `DELETE /v1/devices/{id}` → `204`
- **Who may remove whom:** owners remove anyone but themselves, and admins
  remove members, viewers and guests.
- Every device may remove itself, except an owner while other devices are
  paired: that's `409 owner_must_hand_over`.
- The device's WebSockets, remote sessions and live sessions close at once.

### `POST /v1/invites` (owner, admin) `InviteRequest` → `PairingCode`
```json
{ "role": "viewer", "scope": { "all": false, "groups": ["0192…"], "cameras": [] },
  "guest": null, "expiresInMinutes": 1440 }
```
- A one-time pairing link (`{ "uri": "camstead://pair?…", "expiresAt": "…" }`)
  that gives its role, scope and guest access to the device that uses it.
- `role` must be one the caller may give (not `owner`). `guest` is
  required for guests.
- `expiresInMinutes`: 10–10080, 1440 when absent. Each link works once.
- `permissions` (ADR 0042): what the new device may do, both when absent
  (`fixtures/hub/invite_request_live_only.json`: a guest for a day, live
  view only). The link's own life (`expiresInMinutes`) is separate from
  the guest's (`guest.until`, any time up to 366 days ahead: 24 hours for
  a visitor). When `until` passes the hub removes the device by itself
  within a minute, closing its live sessions.
- `cameraPermissions` (ADR 0046): the cameras that differ from
  `permissions` (`fixtures/hub/invite_request_camera_permissions.json`),
  checked as in `PATCH`.
- Activity log: `inviteCreated` (detail: the role).

### `POST /v1/pairing-codes` (owner, admin) → `PairingCode`
Kept for older apps: a 10-minute link for a member who sees every camera
(what a console code gave a later phone before ADR 0107; QA scripts pair
second phones with it).

### `POST /v1/join-requests/{id}/approve` (owner, admin) `JoinApproval` → `204`
Someone whose hub found one of this hub's cameras claimed asked to join
(`homes.md` §3). `{ "role": "viewer" }` (the default, or `member`;
`fixtures/hub/join_approval.json`). The hub reads the request from
Camstead cloud, makes a 7-day invite for that role scoped to the camera,
seals its link to the asker's phone (push v1 sealing, `info =
"camstead-join:" + id`) and leaves it with the cloud. `404` when the
request isn't pending for one of this hub's cameras, `409 not_linked`,
`502 cloud_unreachable`. Activity log: `inviteCreated` and `joinApproved`.

### `PUT /v1/devices/current/push` → `204`
`PushRegistration`: `{ "provider": "fcm", "token": "…", "publicKey": "base64url" }`,
or for UnifiedPush `{ "provider": "unifiedpush", "token": "<distributor endpoint URL>",
"publicKey": "base64url", "webPush": { "p256dh": "base64url", "auth": "base64url" } }`.
`provider`: `fcm` | `apns` | `unifiedpush`. `publicKey` is the device's X25519 key
for end-to-end encrypted push payloads (see `push.md`). Send `{ "provider": null }`
to stop pushes to this device. UnifiedPush needs an https endpoint (or http
to a private address) and valid `webPush` keys (65-byte P-256 point, 16-byte
secret), else `400`; the hub sends to it directly (`push.md`).

A push about an event goes only to devices that see its camera at that
moment (scope, and a guest's hours), and that didn't ask not to hear about
it (below). Alerts need `permissions.history`, doorbell rings
`permissions.live` (ADR 0042), on that camera (`cameraPermissions`,
ADR 0046); Away alerts through the cloud (`/v1/alerts/cloud`, rings
included) need `history` on it.

### `POST /v1/devices/current/push/test` → `200 { "sent": 1 }`
Any role, its own phone: a test alert (the setup guide's "Send test"), a
notice `"notice": "test"` (`push.md` → Notices) through the same path as
alerts, quiet hours ignored. `sent` is `0` when the phone has no push
address yet or the push didn't go. One every 20 s per phone with a push
address (2026-12-10): sooner is `429 rate_limited`, nothing sent.

### `GET /v1/devices/current/notifications` → `NotificationSettings`
### `PUT /v1/devices/current/notifications` → `200 NotificationSettings`
What this device hears about, any role (ADR 0019). `cameras` (hubs from
2026-12-13) has a switch for each camera, mode and kind
(`fixtures/hub/notification_settings_alerts_default.json`, and
`notification_settings_alerts.json` with everything set):
```json
{ "cameras": {
    "0192…c1": { "home": { "visitor": true, "person": true, "vehicle": false, "pet": false, "motion": false },
                 "away": { "visitor": true, "person": true, "vehicle": false, "pet": true, "motion": false },
                 "snoozedUntil": "2026-12-13T22:00:00.000Z" } },
  "pictures": true,
  "quietHours": { "days": ["mon", "tue", "wed", "thu", "fri"], "start": "22:00", "end": "07:00", "timeZone": "Europe/Paris" },
  "mutedKinds": [], "mutedCameras": [], "homeCameras": ["0192…c1"], "cameraMutedKinds": { "0192…c1": ["motion"] } }
```
- **The answer names every camera the device sees**, and in `home` and
  `away` every kind that camera can report (its `capabilities.detections`,
  and people, vehicles and pets where the hub's own AI looks at it), with
  the defaults filled in: an app never works one out. `snoozedUntil` is
  there only while it's ahead.
- **Defaults.** Home: `visitor` and `cry` on; `person` too on a camera that
  has `visitor` (a doorbell); the rest off. Away: everything on, except
  `motion` on a camera that itself also reports people, vehicles or pets,
  and `vehicle` on a doorbell (it faces the street). The hub keeps only
  what differs from them, so a kind a camera gains later follows its own.
- **`PUT` with `cameras`:** each camera named is replaced, the others keep
  what they have; a kind left out follows its default; cameras that don't
  exist or the device doesn't see are dropped. The older lists in the same
  body are ignored. `snoozedUntil` absent or null: not snoozed; more than 7
  days ahead is `400`. `pictures` and `quietHours` are always what the body
  says (left out: on, and none).
  (`fixtures/hub/notification_settings_alerts_put.json`)
- **Who hears a new event:** the device sees the camera, the kind is on for
  the home's mode now (no mode known: Home), it isn't its quiet hours and
  the camera isn't snoozed. A doorbell ring (`visitor`) comes through a
  snooze, and quietly in quiet hours (`push.md` → Doorbell rings); turning
  `visitor` off silences rings for that mode. Pushes and the live updates'
  `notify` follow the same choice. A busy camera alerts each device once a
  spell per kind, then every 15 minutes while it keeps going, and events
  that start together on a camera alert a device once, as the most specific
  kind it has on (`notify` below). An automation's Alert step goes only to
  the devices that don't get the event's own alert, and never to one that
  turned that kind off itself in both modes, snoozed the camera or is in
  its quiet hours.
- `pictures`: a picture with each alert, sealed and left with the hub's
  helper for an hour (`push.md` → Pictures). Off: text only. When no phone
  wants one, no picture leaves the hub.
- `quietHours`: no alerts then, with a guest's hours' rules: `days` are the
  days a night starts, an end at or before the start runs past midnight,
  local time in the device's IANA `timeZone`. Hours that can't be read (an
  unknown time zone, no day, the same start and end) are `400`.
- Events are still kept and shown in the app.
- Alerts through the cloud (`alerts.md`) carry each phone's kinds off in
  Away on that camera, and its quiet hours; a phone with nothing on there
  isn't told at all. A snooze isn't carried: those alerts come while no hub
  runs to end it.

**Older apps** (no `cameras`) use four lists, which stay in the answer as
the closest to `cameras` they can say
(`fixtures/hub/notification_settings.json`, `notification_settings_cameras.json`):
- `mutedKinds`: kinds off for every camera. `mutedCameras`: cameras with
  nothing on. `homeCameras`: cameras it hears in Home mode too (left out
  when empty); a ring and crying come in any mode either way.
  `cameraMutedKinds`: kinds off on one camera only, camera id to kinds (left
  out when empty). Sorted, without repeats, at most 256 cameras each (`400`
  past that), only cameras the device sees.
- **A `PUT` without `cameras`** is turned into switches, camera by camera:
  a kind is on in Away unless a list mutes it, and at Home when the camera
  is also in `homeCameras`, or the kind is `visitor` or `cry`. Switches for
  which the lists say the same as the last answer stay as they are, so an
  older app that changes only its quiet hours loses nothing. Snoozes stay.
- Lists saved before 2026-12-13 keep that meaning until the device changes
  something; a device that had none gets the defaults above.

### `POST /v1/devices/current/notifications/snooze` → `200 NotificationSettings`
```json
{ "cameraId": "0192…c1", "minutes": 60 }
```
Holds that camera's alerts on this device, rings aside, for `minutes` from
now: 1 to 10080 (7 days), 0 ends it, else `400`. Any role; a camera the
device doesn't see is `404`. For an alert's "Snooze 1 hour" button
(`fixtures/hub/notification_snooze.json`; hubs from 2026-12-13).

## Camera groups (ADR 0009)

Named sets of cameras, shown as sections of the grid. A camera can be in
several groups. Groups are listed in the owner's order.

### `Group`
```json
{ "id": "0192…", "name": "Outside", "cameraIds": ["0192…", "0192…"] }
```

### `GET /v1/groups` → `{ "groups": [Group] }`
- Owners and admins get every group.
- Everyone else gets the groups that contain at least one camera they see,
  with `cameraIds` cut down to those cameras.

### `POST /v1/groups` (owner, admin) `GroupRequest` → `201 Group`
```json
{ "name": "Outside", "cameraIds": ["0192…"] }
```
- `name`: 1–32 characters, trimmed, unique (ignoring case), else
  `409 name_taken`.
- Unknown camera ids give `400`.
- At most 50 groups (`409 too_many_groups`).
- A new group goes last.

### `PUT /v1/groups/{id}` (owner, admin) `GroupRequest` → `Group`
Replaces the name and the cameras.

### `DELETE /v1/groups/{id}` (owner, admin) → `204`
Scopes that named the group lose it. A scoped device left with nothing
sees no cameras.

### `PUT /v1/groups/order` (owner, admin) `{ "ids": ["0192…", …] }` → `{ "groups": [Group] }`
Every group id exactly once, else `400`.

### When groups change
- Every device gets a `groups` WebSocket message with its own view, and
  should refetch `/v1/cameras`.
- Live sessions on cameras that left a device's scope close.
- Removing a camera also takes it out of every group and scope.
- Activity log: `groupCreated`, `groupChanged` (renamed or its cameras),
  `groupDeleted`, with the group as the subject.

## Live updates: `GET /v1/ws` (WebSocket)

Auth with the bearer token in the `Authorization` header (native clients) or
as the subprotocol `camstead.bearer.<token>`. Server → client messages:

```json
{ "type": "camera", "camera": { …Camera… } }
{ "type": "event",  "event":  { …Event… }, "notify": false }
{ "type": "mode",   "mode":   { …Mode… } }
{ "type": "clip",   "clip":   { …Clip… } }     (started, finished, kept, renamed, trimmed)
{ "type": "clipDeleted", "clipId": "0192…", "cameraId": "0192…" }
{ "type": "groups", "groups": [ …Group… ] }   (this device's view)
{ "type": "access", "device": { …Device… } }  (this device's role, scope or access changed, a guest's hours included)
{ "type": "ring", "event": { …Event… }, "cameraName": "Front Door", "quiet": false, "notify": true }
{ "type": "recordingStopped", "cameraId": "0192…", "clipId": "0192…", "reason": "time_limit" }
{ "type": "pairRequest", "request": { …PairRequestInfo… } }
{ "type": "pairRequestClosed", "requestId": "0192…", "state": "approved" }
{ "type": "ping" }
```
- **`pairRequest` and `pairRequestClosed`** (ADR 0107,
  `fixtures/hub/ws_pair_request*.json`): to owners and admins only. A
  phone asks to join; a request was `approved`, `denied`, `cancelled` (its
  phone gave up, or asked again) or `expired`. Older apps ignore them.
- **`recordingStopped`** (2026-10-17, `fixtures/clips/ws_recording_stopped.json`):
  a manual recording ended on its own (see "Manual recording" → Limits);
  its final `clip` message follows. Older apps ignore it.
- **`ring`** (ADR 0023, `fixtures/hub/ws_ring.json`): a doorbell rang, as
  the app's ring sheet shows it. It follows the `visitor` event's own
  `event` message. The hub sends it for a press that rings, at most once
  every 30 s per camera, in any mode. Each device gets it only if it sees
  the camera and has `visitor` on for it in the home's mode now; `quiet`
  is true in its quiet hours. Older apps ignore it.
- **`notify`** (ADR 0109, `fixtures/hub/ws_event_notify.json`): this
  device may show the `event` or `ring` as an alert. The desktop app,
  which has no push, alerts this way while it runs. The hub decides it
  for each device by the rules its pushes follow:
  - the camera in the device's view (history for an event, live view for
    a ring);
  - its switch for that camera, kind and the home's mode now, quiet hours
    and snooze ("Who hears a new event" above); quiet hours drop an event's
    alert and make a ring `quiet`.
  - `sound` and `cry` (ADR 0117): three in a row per camera and kind,
    then one each 20 minutes; the events are all kept.
  - one alert a spell per camera and kind, for each device (ADR 0019,
    2026-12-10): an event alerts when that camera and kind had no event for
    2 minutes, or the device's last alert for it was 15 minutes ago or
    more, or it had none in this spell; rings and crying aren't held by it.
    What one device hears never holds another's alert. The events, pictures
    and clips are all kept.
  - one alert a moment per camera, for each device (ADR 0019, 2026-12-10,
    2026-12-13): `motion`, `person`, `vehicle` and `pet` events that start
    within 1.5 s of the first on a camera are one moment, and each device
    is alerted for the most specific kind it has on (person, then vehicle,
    then pet, then motion; the first of equals). That kind's spell decides
    whether it alerts; the others it has on count as alerted with it.
    Rings, crying and sounds are never held. The hub's alert mail chooses
    the same way, by its own settings.

  A push registration isn't needed. Only the update that announces a new
  event can say `true`, never its later updates (its end, its picture,
  its clip). For `motion`, `person`, `vehicle` and `pet` the announcing
  update says `false`, and when the moment closes (1.5 s later) the
  alerting event comes again, as it is then, with `true` (hubs from
  2026-12-10); when devices differ in what they have on, each alerting
  event comes again, `true` only for the devices it alerts. A doorbell press's own `event` says `false`: its `ring`
  alerts instead. Hubs send it from 2026-10-26; a message without it (an
  older hub) alerts nothing. Older apps ignore it.
- **Each device hears only about cameras it sees at that moment.**
  - `mode` goes to owners, admins and members.
  - Nothing camera-related goes to a guest outside their hours.
  - With history off (ADR 0042), no `event`, `clip`, `clipDeleted` or
    `recordingStopped`; with live view off, no `ring`. Each follows its
    camera's own permissions (ADR 0046).
- **On `groups` or `access`:** refetch `/v1/cameras` (and, for `access`,
  `/v1/devices/current`).
- **When a device is removed,** its socket closes. The next request gets
  `401`, and the app unpairs.
- **The client answers nothing.** It reconnects with backoff (1, 2, 5,
  10 s) and refetches `/v1/cameras` and `/v1/mode` after a reconnect.

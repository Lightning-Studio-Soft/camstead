# Homes: hub links, rejoin, camera claims, backups, settings sync, alert history (phase 4a)

ADR 0014 §4–§5 (restore and ownership), ADR 0016 (Plus), ADR 0028 (this
design, with the backup key and the reset proof). The account side is
Camstead cloud only (`cloud/crates/homes`); a self-hosted helper has no
accounts and none of these routes. Everything here is optional: a hub
that's never linked works exactly as before (rule 1).

Fixtures: `fixtures/homes/*.json` (cloud wire types: `camstead-domain`
`homes.rs` and the app round-trip them; the `*_vector.json` files are
crypto vectors Rust and Dart both check), hub API types in
`fixtures/hub/` (listed in its manifest), the rejoin notice in
`fixtures/push/notice.json`.

Conventions are the cloud's (`accounts.md`): JSON `camelCase`, times RFC
3339 UTC with milliseconds, errors `{"error":{"code","message"}}`.
"Signed in" means `Authorization: Bearer <accessToken>`. "Hub-signed"
means the push relay's signature (`push.md`): `X-Camstead-Hub`,
`X-Camstead-Timestamp`, `X-Camstead-Signature` = Ed25519 over
`camstead-push:<timestamp>:<hex SHA-256 of the raw body>` (an empty body
for `GET`/`DELETE`), with the key the hub registered.

New cloud error codes: `plan_required` (403: the owner account's plan
doesn't include this), `not_linked` (409: the hub isn't linked to an
account), `no_email` (409: the account has no email address, §8).

## 1. Linking a hub to its owner's account

An owner links the hub from the app (Settings → Hub → Account). The app
proves the account, the hub proves itself; the hub keeps the cloud's token
keys from that moment (they sign rejoin tokens, §2).

```
app ──POST /v1/homes/link-tickets──▶ cloud            (signed in)  → ticket
app ──PUT /v1/hub/account {ticket}──▶ hub             (owner)
hub ──POST /v1/homes/link {ticket,…}──▶ cloud         (hub-signed) → account, issuer, keys
```

### `POST /v1/homes/link-tickets` (signed in) → `201 LinkTicket`
`{ "ticket": "<JWT>", "expiresAt": "…" }` (`link_ticket.json`). The ticket
is an EdDSA JWT from the account service's keys: header `typ: link+jwt`,
claims `iss`, `aud: "camstead-link"`, `sub` (account id), `iat`, `exp`
(10 minutes), `jti`. Single use. A guest account (`/v1/auth/guest`) gets
`403 forbidden`: only a signed-in person owns a hub in the cloud.

### `POST /v1/homes/link` (hub-signed) `LinkRequest` → `200 LinkResponse`
```json
{ "ticket": "…", "publicKey": "<hub Ed25519, base64url>", "name": "Home",
  "certFingerprint": "<base64url SHA-256 of the cert>", "lanAddresses": ["192.168.1.76:8443"] }
```
- A hub that never reached the rendezvous registers `publicKey` here
  (trust on first use, as the rendezvous does); a different key already
  registered for the hub id is `401 bad_signature`.
- `ticket` must be a valid unused link ticket (`400 invalid_token`).
- A hub links to one account. Linking again (to the same or another
  account) replaces the link: the hub is the authority on its owner.
- `name`, `certFingerprint` and `lanAddresses` are what a new phone needs
  to find and pin the hub at home (§2). The cloud stores nothing else
  about the hub.

`LinkResponse` (`link_response.json`):
```json
{ "accountId": "01k…", "email": "o***@example.com", "issuer": "https://api.mycamstead.com",
  "keys": { "keys": [ { "kty": "OKP", "crv": "Ed25519", "alg": "EdDSA", "use": "sig", "kid": "…", "x": "…" } ] },
  "linkedAt": "…" }
```
The hub pins `issuer` and `keys`. `email` is masked (`logging::mask_email`).

### `PUT /v1/homes/link` (hub-signed) `LinkUpdate` → `200 LinkResponse`
`{ "name", "certFingerprint", "lanAddresses", "members" }`
(`link_update.json`). The hub sends it once a day, when its name or
addresses change, and when the last phone of a member account is removed;
the answer refreshes its pinned keys (the account service rotates them).
`members` are the accounts the hub knows (§1a): the cloud forgets any other
of this hub's. Left out (an older hub): none is forgotten. `404 not_linked`
means the account unlinked it: the hub forgets the link.

### `DELETE /v1/homes/link` (hub-signed) → `204`
The owner unlinked the hub on the hub. What unlinking leaves in the cloud
is the same from either side:
- The camera claims this hub holds for the account are released. A claim
  that outlived its hub would keep the next home from adding the camera
  (§3), with no hub left to release it. Claims of the account's other hubs
  stay.
- Its backup stays restorable for 90 more days (§4), though no longer than
  the plan's own 90 days: a lost hub is unlinked before its backup goes
  onto a new one. Linking the hub to the same account again keeps it.
- Its alert history runs out by itself (§6).
- Its members (§1a) are forgotten, on the hub too.

### `GET /v1/me/homes` (signed in) → `HomeList`
```json
{ "homes": [ { "hubId": "0192…", "name": "Home", "publicKey": "…", "certFingerprint": "…",
  "lanAddresses": ["192.168.1.76:8443"], "linkedAt": "…", "updatedAt": "…", "owner": true } ] }
```
(`home_list.json`, `home_list_member.json`). The hubs linked to this account (`owner: true`), then
those it's a member of (§1a, `owner: false`; `linkedAt`: since when), each
newest first. Without `owner`, from an older cloud: true.

### `DELETE /v1/me/homes/{hubId}` (signed in) → `204`
Unlinks from the account side (a lost hub). The hub learns it at its next
`PUT /v1/homes/link`; until then it still accepts rejoin tokens, but the
cloud no longer issues any. Its claims, backup and members: as above. For
a home the account is only a member of (§1a), it leaves this list and
nothing else changes: its phones stay paired.

## 1a. The other people of a home (ADR 0126)

Someone who isn't the owner can come back on a new phone too (§2), once the
hub knows whose phone theirs is. The app does this by itself, signed in and
paired, for every hub that's linked (§1):

```
app ──GET /v1/me/account──▶ hub                          linked, and not this account yet
app ──POST /v1/homes/member-tickets {hubId}──▶ cloud     (signed in)  → ticket
app ──PUT /v1/me/account {ticket}──▶ hub                 (any paired phone, for itself)
hub ──POST /v1/homes/members {ticket}──▶ cloud           (hub-signed) → account
```

### `POST /v1/homes/member-tickets` (signed in) `{ "hubId" }` → `201 LinkTicket`
(`member_ticket_request.json`). As a link ticket (§1), with header `typ:
member+jwt`, `aud: "camstead-member"` and `hub`, the one hub that may use it.
A guest account gets `403 forbidden`.

### `POST /v1/homes/members` (hub-signed) `{ "ticket" }` → `200 HomeMember`
`{ "accountId": "01k…" }` (`home_member_request.json`, `home_member.json`).
The account becomes a member of the hub. `400 invalid_token` for a ticket
that is used, expired or another hub's; `409 not_linked` when the hub has no
owner account. The owner account's own ticket answers the same and stores
nothing. At most 32 members a hub and 32 homes an account
(`400 bad_request`).

A hub linked to another account than before forgets which account each phone
gave: the apps say so again, and the account it was linked to is then one of
the others.

The cloud stores the hub, the account and the date: no role, cameras or
phone.

## 2. Rejoining from the home network

After a reinstall or on a new phone, a phone signed in to the owner account,
or to a member's (§1a), lists its homes
(`GET /v1/me/homes`), finds the hub on the home network (it probes
`lanAddresses` with the pinned `certFingerprint`), asks the cloud for a
token and gives it to the hub.

### `POST /v1/me/homes/{hubId}/rejoin` (signed in) `{ "publicKey" }` → `201 RejoinToken`
`publicKey` is the phone's new Ed25519 pairing key (`rejoin_token_request.json`).
Answer `{ "token": "<JWT>", "expiresAt": "…" }` (`rejoin_token.json`).
`404` when the account neither owns the hub nor is a member of it. 10 tokens
per account an hour.

The token (`rejoin_vector.json` has one, with its public key):
- header `{ "alg": "EdDSA", "typ": "rejoin+jwt", "kid": "…" }`;
- claims `iss` (the issuer), `aud` = `camstead-hub:<hubId>`, `sub` (account
  id), `iat`, `exp` = `iat` + 300, `jti` (128 random bits, base64url), `dpk`
  (the phone's public key).

### `POST /v1/rejoin` on the hub (no auth) `RejoinRequest` → `200 PairResponse`
```json
{ "token": "…", "deviceName": "Pixel 9", "platform": "android", "publicKey": "base64url" }
```
(`fixtures/hub/rejoin_request.json`). The hub checks, in order:
1. **From the home network:** the request came over HTTPS (not through a
   remote session), from an IPv4 address on one of the hub's home-network
   /24s (`lanAddresses`), on the wider network one of those addresses is on,
   or in a range given with `--home-network <cidr>` (a second network at
   home, QA). Wider is what the hub's own adapter says (its mask: an eero's
   or a Deco's /22), only for a private address, and at most the /16 around
   it. VPN and point-to-point interfaces don't count. Otherwise `403
   not_home`. A hub up to 1.0.12 takes the /24s only.
2. 10 attempts a minute (`429 rate_limited`).
3. The hub is linked (`409 not_linked`).
4. The token: EdDSA with a pinned key (`kid`), `typ` `rejoin+jwt`, `iss`
   the pinned issuer, `aud` this hub, `sub` the linked account or one a
   paired phone has (§1a), `iat - 60 ≤ now < exp + 60` on the hub's clock,
   `exp - iat ≤ 600`, `dpk` equal to `publicKey`, and `jti` never used (kept
   until it expires). Any failure: `401 rejoin_refused`.
5. **The linked account:** the phone pairs as **owner**; whoever was owner
   becomes admin (one owner per hub). **Another account:** the phone gets
   what that account's phone has now: role, cameras, guest access and
   permissions. Of several, the one seen last. An owner's comes back as an
   admin. The old phone stays until someone removes it.
6. Activity log: `rejoined` (detail the role) by the new device, and
   `roleChanged` (`admin`) for a previous owner. Every other owner and
   admin with push gets a notice (`push.md` → Notices).

The answer is the same as pairing's (`hub-api.md`).

## 2a. Asking to join a home (ADR 0127)

Someone signed in whose account the hub doesn't know: their old phone never
gave it (§1a), or they were never in. On the home network the app finds the
hub, and its owner account is asked through the cloud. The hub does nothing
new: its owner's app makes an ordinary invite there and seals it.

```
app ──GET /v1/hub──▶ each address of this Wi-Fi's /24, then the /22 (no token)
app ──POST /v1/me/join-requests {hubId,…}──▶ cloud                  → the owner is emailed
owner's app ──POST /v1/invites──▶ hub                               the access they chose
owner's app ──POST /v1/me/join-requests/{id}/invite──▶ cloud        sealed to the asker's key
app ──GET /v1/me/join-requests?homes=1──▶ cloud                     opens it, pairs with the link
```

- It looks on port 8443 (a hub, or a computer that is one) and 47443 (an old
  phone that is the home's hub). A phone can't read its network's size, so
  every second look asks the rest of the /22 around it: eero and Deco routers
  give a home that much. `POST /v1/rejoin` takes the hub's whole home network
  too; a hub up to 1.0.12 takes its own /24s only (§2).
- **What the app reads from the network is only a name to show.** It isn't
  authenticated: the certificate is pinned from the invite, which the owner's
  app sealed. The app sends the hubs it finds nothing but that `GET`.
- `POST /v1/me/join-requests` `{ "hubId", "publicKey": "<X25519>", "deviceName" }`
  (`join_request_create_home.json`; `ask` instead of `hubId` is §3's, and one
  of the two is needed) → `201 OutgoingJoinRequest`, or:
  - `404`: nobody linked the hub. Only an invite works.
  - `409 conflict`: the home is this account's own.
  - `403 forbidden`: a guest account.
  - `429`: 5 requests are pending already (with §3's), or this account asked
    for this home 3 times today, or 5 requests came for it in an hour.

  Asking again while one is pending is the same request with this phone's key
  and name, and no second email.
- `GET /v1/me/join-requests?homes=1` (`join_requests_home.json`) lists these
  too, with `"home": true` and the home's name as `cameraName`; the owner's
  also have the asker's `publicKey`. Without `homes=1` they're left out: an
  older app would offer to approve them for one camera.
- `POST /v1/me/join-requests/{id}/invite` (the owner) `{ "invite": "<sealed>" }`
  (`join_invite_upload.json`) → `204`: approved. The invite is the hub's
  `camstead://pair` link sealed as in §3 (`info = "camstead-join:" + id`).
  `404` when the request isn't this account's, is about a camera, or the hub
  is no longer linked to it; `409 conflict` once it's answered.
- Deny, delete, the 7 days and what's kept are §3's. The hub never reads these
  (`GET /v1/homes/join-requests/{id}` is `404`).
- Once in, the app gives the hub their account (§1a): on their next phone
  signing in is enough.

## 3. Camera claims (ADR 0014 §5)

A camera is identified by a salted hash the hub computes from its brand
and serial; the camera's identifiers stay on the hub:

`camera = base64url(SHA-256("camstead-camera-v1\n" + brand + "\n" + SERIAL))`

where `SERIAL` is the serial as the driver reported it, trimmed and
upper-cased. Vector: brand `reolink`, serial ` abc123def456 ` →
`QO71oyWRt6NFE9YyebwmuOox1dTU4Duy2H7Y746rdAc`. Cameras without a serial
(RTSP, an NVR's channels) aren't claimed.

**A placeholder serial is never claimed.** Some cameras report `0`,
`000000`, `1234567890` or `unknown` instead of a serial: the same hash then
stands for every such camera of the brand, and the first home to claim it
would lock all the others out ("belongs to another home"). A serial is a
placeholder when, trimmed and upper-cased, it:
1. is shorter than 4 characters (`0`, `SN`, `N/A`), or
2. is one character repeated (`0000`, `FFFFFFFFFFFF`, `XXXXXXXX`), or
3. is only digits, each the next (or the previous) one, wrapping 9 to 0
   (`123456`, `1234567890`, `0123456789`, `987654321`), or
4. is one of a short list of words that devices report for "no value":
   `UNKNOWN`, `UNDEFINED`, `NONE`, `NULL`, `N/A`, `NA`, `NOT AVAILABLE`,
   `DEFAULT`, `SERIAL`, `SN`, `TBD`, `0X0`, and the all-zero and all-FF MAC
   addresses.

The hub adds such a camera as usual but doesn't ask for its claim, doesn't
claim it after linking and doesn't release it. Hubs without this rule still
send the hash, so the cloud also knows the hashes of the words and of the
sample serials marked as placeholders in the fixture, for every brand id the
hub has (`brands`, the fixture lists them; the hub's tests fail when a new
brand isn't there), and for those answers `unclaimed` and stores nothing;
a claim already stored under one is ignored (no ask to join, nothing refused).
The rule, the words, the brands and the samples with their verdicts:
`fixtures/homes/placeholder_serials.json`, read by the tests on both sides.

The hub asks when it's linked or uses Camstead cloud for away access, as
part of `POST /v1/cameras` (after the camera answered with the right
password). A cloud it can't reach never blocks adding (rule 1). Right
after linking, and after each daily link update, the hub also claims the
cameras it already has (an `elsewhere` answer then only logs: nothing is
removed).

### `POST /v1/homes/claims` (hub-signed) `ClaimRequest` → `200 ClaimResult`
`{ "camera": "<hash>", "cameraName": "Front Door", "reset": false }`
(`claim_request.json`). Answers (`claim_result.json`,
`claim_result_elsewhere.json`):
- `{ "state": "claimed" }`: the hub's account holds it (now, or already).
- `{ "state": "unclaimed" }`: nobody holds it and the hub isn't linked.
- `{ "state": "elsewhere", "ask": "<JWT>" }`: another account holds it;
  the hub doesn't add it. `ask` lets the person ask to join (below): `typ`
  `ask+jwt`, `aud` `camstead-ask`, `sub` the camera hash, `hub` the asking
  hub, `cam` its name for the camera, an hour.
- `{ "state": "takenOver" }`: with `reset: true` (the hub proved a factory
  reset, ADR 0028): the claim moved to this hub's account, and the previous
  owner was emailed. Only a linked hub takes a claim over: one that isn't
  gets `unclaimed` (it adds the camera; the claim stays where it was). An
  account and a hub take over 16 cameras a day and 32 in 30 days, and one
  camera changes hands 3 times in 30 days; past that the answer is
  `elsewhere`.

### `DELETE /v1/homes/claims/{hash}` (hub-signed) → `204`
The camera was removed from the hub: its claim is released if this hub or
its account holds it.

### Ask to join (signed in)
- `POST /v1/me/join-requests` `{ "ask": "…", "publicKey": "<X25519>", "deviceName": "Sam's Pixel" }`
  (`join_request_create.json`) → `201 OutgoingJoinRequest`. The owner
  account is emailed ("Someone asked to join"; it opens the request in the
  app). `409 conflict` if the camera is already this account's. 5 pending
  per account.
- `GET /v1/me/join-requests` → `{ "incoming": [IncomingJoinRequest], "outgoing": [OutgoingJoinRequest] }` (`join_requests.json`):
  - incoming: `id`, `state`, `hubId` (the owner's hub with the camera),
    `cameraName` (the owner's name for it), `from` (the asker's masked
    email), `deviceName`, `createdAt`, `expiresAt`;
  - outgoing: `id`, `state`, `cameraName` (the asker's name for it),
    `createdAt`, `expiresAt`, `invite` (sealed, once approved).
  - `state`: `pending`, `approved`, `denied`, `expired` (7 days).
- `POST /v1/me/join-requests/{id}/deny` (the owner) → `204`.
- `DELETE /v1/me/join-requests/{id}` (either side) → `204`.

**Approving** makes an invite on the owner's hub, not a transfer: the
owner's app calls the hub, `POST /v1/join-requests/{id}/approve` (§7),
and the hub:
1. reads `GET /v1/homes/join-requests/{id}` (hub-signed) → `{ "id",
   "camera", "publicKey", "deviceName", "state" }` (`join_request_hub.json`;
   `404` unless it's pending for one of this hub's account's claims);
2. creates an invite (`POST /v1/invites` rules) for the role asked (viewer
   by default, or member), scoped to that camera, lasting 7 days;
3. seals its `camstead://pair` link to the asker's X25519 key with push
   v1's sealing (`push.md` → Ciphertext) using
   `info = "camstead-join:" + <request id>` (`join_invite_vector.json`);
4. leaves it: `POST /v1/homes/join-requests/{id}/invite` (hub-signed)
   `{ "invite": "<sealed>" }` (`join_invite_upload.json`) → `204`.

The asker's app finds `invite` in its outgoing request, opens it and pairs
with the link (at home or through the rendezvous, like any invite).

## 4. Encrypted hub backup and restore (Plus)

The hub's configuration (identity, cameras with their passwords, people,
groups, settings) is sealed on the hub with a key the cloud never sees.

**The key** (ADR 0028):
- A **recovery code** per account: 160 random bits made on the owner's
  phone, shown as 32 Crockford base32 characters
  (`0123456789ABCDEFGHJKMNPQRSTVWXYZ`) in 8 groups of 4. Reading it ignores
  case, spaces and `-`, and takes `O` as `0`, `I` and `L` as `1`. The
  phone keeps it in its keychain (iCloud Keychain on iOS) and shows it
  once to be saved, then on demand.
- Each hub's **backup key** `K = HKDF-SHA256(ikm = the code's 20 bytes,
  salt = "camstead-backup-v1", info = hubId, length 32)`. The phone gives
  `K` to the hub (pinned HTTPS or the encrypted remote channel), never the
  code; the hub keeps it like a camera password.
- `keyId` = the first 16 characters of `base64url(SHA-256(K))`: tells
  which code a backup needs without revealing the key.

**Sealed:** `base64url(nonce(12) || ChaCha20-Poly1305(K, nonce, plaintext,
aad = "camstead-backup-v1:" + hubId))`. The plaintext is the hub's own JSON
(`HubBackup`, opaque to the cloud and the app). `backup_vector.json` has a
code, a hub id, its key, key id and a sealed backup.

### `PUT /v1/homes/backup` (hub-signed) `BackupUpload` → `200 BackupMeta`
`{ "keyId", "hubName", "cameras": 3, "sealed" }` (`backup_upload.json`).
One backup per hub, replaced each time. Needs a linked hub (`409
not_linked`) whose account's plan has `hubBackup` (`403 plan_required`).
At most 192 KiB sealed (`413 payload_too_large`).

### `GET /v1/me/backups` (signed in) → `{ "backups": [BackupMeta] }`
`BackupMeta` (`backup_list.json`): `hubId`, `hubName`, `keyId`,
`cameras`, `bytes`, `uploadedAt`, `restorableUntil` (null while the plan
lasts and the hub is linked).

### `GET /v1/me/backups/{hubId}` → `Backup` (BackupMeta + `sealed`) · `DELETE` → `204`
`backup.json`.

**After the plan ends** (ADR 0016 §6), a backup stays restorable for 90
days (`restorableUntil`); later it is gone (`404`) and deleted. Days are
86,400 s in UTC, counted from the later of the end of the plan's last
period and the last day the plan was seen paid; a refund ends the plan that
day. A plan the store is still trying to charge for (`grace`, `hold`)
hasn't ended.

**After the hub is unlinked** (§1), the same 90 days, from the unlinking,
on any plan.

**Expired backups are deleted without anyone asking**: a daily sweep looks
at every backup. It also notes each day the plan is seen paid, so a
renewal, a billing problem that gets fixed, or a store's notice that comes
late never costs a backup: it would take 90 days of them. A plan that can't
be read decides nothing that day, and a backup uploaded while the sweep
looks stays.

**Turning backups off** on the hub stops the uploads and leaves the copy:
the app asks whether to delete it (`DELETE`) or keep it.

**Restoring** onto a new hub: the owner pairs the new hub, then the app
downloads the backup, derives `K` for the backup's `hubId` from the code,
and sends both to the new hub (`POST /v1/hub/restore`, §7). The hub takes
the old identity, so every phone paired to the old hub works with it.

## 5. Settings sync (Plus)

The app's own settings (appearance and the like), shared by the account's
phones. Not end-to-end encrypted: nothing in them is private.

- `GET /v1/me/settings` (signed in) → `SyncedSettings`
  `{ "settings": { … } | null, "revision": 3, "updatedAt": "…" | null }` (`settings.json`).
- `PUT /v1/me/settings` `{ "settings": { … }, "revision": 3 }`
  (`settings_put.json`) → `SyncedSettings` with `revision` + 1, or `409
  conflict` when another phone wrote first (read again and merge).
- `settings` is a JSON object of at most 16 KiB; the app owns its keys.
- Both need `settingsSync` (`403 plan_required`).
- `DELETE /v1/me/settings` (signed in, any plan) → `204`, also when there's
  nothing: the app sends it when sync is turned off on a phone, or stops
  because the plan ended. Another phone that still syncs finds `revision` 0
  and puts its own settings there again.

## 6. Cloud alert history: the last day free, 30 days with Plus

Alerts stay end-to-end encrypted: the hub seals each one it pushes with a
**history key** `H` (32 random bytes, made by the hub, kept in its
database and its backups) that only its owners and admins get (§7). The
cloud keeps sealed entries for the plan's `alertHistoryDays`: 1 on free
(and a paid plan that has lapsed), 30 with Plus (ADR 0016, amendment
2026-12-04).

- **Stream:** `stream` = the first 22 characters of
  `base64url(HMAC-SHA256(H, "camstead-history-stream-v1"))`.
- **Entry:** `{ "id": "<event id>", "at": "…", "sealed": "…" }`, `sealed` =
  `base64url(nonce(12) || ChaCha20-Poly1305(H, nonce, plaintext, aad =
  "camstead-history-v1:" + hubId + ":" + id))`. The plaintext is the
  alert's push v1 plaintext without `picture` (`history_vector.json`).

### `POST /v1/homes/history` (hub-signed) `HistoryUpload` → `HistoryUploaded`
`{ "stream", "entries": [Entry] }` (`history_upload.json`, 1–20 entries).
The first upload binds the stream to the hub (another hub's: `403`), until
90 days after its last upload.
Needs a linked hub (`409 not_linked`). Each entry is kept the owner
plan's `alertHistoryDays` from its `at`; one already older isn't kept.
The answer is `200 { "days": 1 }` (`history_uploaded.json`): the days
the plan keeps, which the hub reports as `HistoryAccess.days`. A cloud
from before free history answered `204` (Plus only) and `403
plan_required` otherwise; the hub reads a `204` as 30 days and waits an
hour after a `403`.
Daily quotas (UTC days), counted in entries sent: 500 per hub and 1,000
per owner account on free, 5,000 and 20,000 on a paid plan. Past either,
`429 rate_limited` with `Retry-After` to midnight UTC, and nothing from that
upload is kept.

### `GET /v1/history/{stream}?before=&limit=` → `HistoryPage`
`{ "entries": [Entry], "nextBefore": "…" | null }` (`history_page.json`),
newest first, `limit` 1–100 (50). No auth: the stream id is 128 bits only
key holders can compute, and entries are sealed. Entries older than their
retention never come back. 120 requests a minute per address.

**When the account is deleted**, the history of the hubs linked to it goes
with it, within about an hour (a purge pass: it can be thousands of
entries). Entries a hub uploads later, linked to another account, stay.

## 7. On the hub (`hub-api.md`)

| Route | Who | |
|---|---|---|
| `GET /v1/hub/account` → `AccountLink` | owner | `{ "linked": true, "email": "o***@example.com", "linkedAt": "…", "available": true }` (`account_link.json`, `account_link_none.json`). `available` is false with `--no-cloud`. |
| `PUT /v1/hub/account` `{ "ticket" }` → `AccountLink` | owner | Links (§1) through the hub's Camstead cloud (`--hosted-cloud-url`), whatever its away-access choice. `400 invalid_ticket`, `409 locked` (`--no-cloud`), `502 cloud_unreachable`. Activity: `accountLinked` (masked email). |
| `DELETE /v1/hub/account` → `204` | owner | Unlinks (the cloud is told when it answers; the hub forgets the keys at once). Activity: `accountUnlinked`. |
| `POST /v1/rejoin` → `PairResponse` | anyone, at home | §2. |
| `GET /v1/me/account` → `MyAccount` | any paired phone | §1a. `{ "linked": true, "accountId": "01k…" }` (`my_account.json`): whether the hub has an owner account, and the account this phone gave (left out: none). An older hub: `404`. |
| `PUT /v1/me/account` `{ "ticket" }` → `MyAccount` | any paired phone, for itself | §1a. `400 invalid_ticket`, `409 not_linked`, `409 locked` (`--no-cloud`), `502 cloud_unreachable`. |
| `POST /v1/cameras` with `"takeOver": true` | owner, admin | Adds a camera another home claims, after a factory reset: `409 not_reset` unless the camera accepted its factory login (ADR 0028). Activity: `cameraAdded` (detail `takeOver`). |
| `POST /v1/cameras` → `409 claimed` | | Another home claims the camera: `error.claim = { "ask": "<JWT>" }` (`error_claimed.json`). Nothing is added. |
| `POST /v1/join-requests/{id}/approve` `{ "role": "viewer" }` → `204` | owner, admin | §3. `role` is `viewer` (default) or `member`. `404`, `409 not_linked`, `502 cloud_unreachable`. Activity: `joinApproved` (the role), with the camera as subject. |
| `GET /v1/hub/backup` → `BackupSettings` | owner | `{ "enabled": true, "keyId": "…", "lastAt": "…", "lastError": null, "available": true }` (`backup_settings.json`). `lastError`: `plan_required`, `not_linked`, `too_large`, `cloud_unreachable`. |
| `PUT /v1/hub/backup` `{ "enabled": true, "key": "<K>" }` → `BackupSettings` | owner | `key` (base64url, 32 bytes) is needed to turn it on the first time and replaces the stored one. Answers after the first upload. Then the hub backs up 24 h after the last good one, and after `POST /v1/hub/backup/now`. |
| `POST /v1/hub/backup/now` → `BackupSettings` | owner | Uploads now. |
| `POST /v1/hub/restore` `{ "hubId", "sealed", "key" }` → `RestoreResponse` | owner | Only on a hub with no cameras (`409 not_fresh`); `400 bad_backup` when it doesn't open; `409 unsupported` in the app's own hub. Answers `{ "deviceId", "token", "role": "owner", "hub", "certFingerprint" }` (`restore_response.json`): the calling phone's pairing with the restored hub, which restarts itself with the old identity within seconds. Activity (on the restored hub): `restored` (the backup's date). |
| `GET /v1/hub/history` → `HistoryAccess` | owner, admin | `{ "key": "<H>", "stream": "…", "days": 30, "enabled": true }` (`history_access.json`). `days`: what the cloud last answered an upload (1 before it has). `enabled`: the hub is linked and uploads. |

New activity actions: `accountLinked`, `accountUnlinked`, `rejoined`,
`restored`, `joinApproved`.

## 8. Emailing the hub setup link (ADR 0103)

The app's Set up a hub → On a computer → Email me, when signed in: the
cloud emails mycamstead.com's hub page and short steps to the account's
own address. Signed out, the app opens a mail draft instead and no server
is involved.

- **Only the account's own address.** It is the profile's email, which
  only a verified source sets: an email code, Apple's address, or Google's
  when `email_verified`. The request carries no address, link or text, so
  the route can't mail anyone else or anything else.
- **Hosted only**, in the homes service (`cloud/crates/homes`); the
  self-hosted helper has no accounts and no such route.

### `POST /v1/me/hub-setup-email` (signed in) → `202 HubSetupEmailSent`

No body (an empty body or `{}`). Answers `{ "sentTo": "o***@example.com" }`
(`hub_setup_email_sent.json`): the masked address it went to.

| Status | `error.code` | When |
|---|---|---|
| `401` | `unauthorized`, `token_expired`, `session_revoked` | Not signed in |
| `409` | `no_email` | The account has no email (the app opens a mail draft instead) |
| `429` | `rate_limited` + `Retry-After` | More than 3 a day for the account (UTC days), or 20 an hour from one address |
| `502` | `provider_error` | SES refused it (nothing is retried) |

**The email** (`cloud/crates/homes/email/en.json`, `hubSetup.*`, in the
caller's `Accept-Language`; English for now). Nothing in it comes from the
caller:

```
Subject: Set up your Camstead hub

Your hub, on a computer at home

1. On a computer that stays on at home, open https://mycamstead.com/hub
2. Follow the steps for your Mac, Windows PC or Linux.
3. Start the hub. It shows a QR code.
4. In the Camstead app, tap Pair hub and scan the code.

An old Android phone can be the hub too. The page shows how.

You asked for this email in the Camstead app.

Camstead
```

The app's mail draft (signed out) has the same subject and steps, without
the "You asked" line. Logs name the account id and the masked address
only.

## 9. The hub's view of its owner's plan (ADR 0118)

The hub asks which cloud features its owner pays for, so it can turn the
cloud AI features on or off. The hub's own features, the free local AI
included, never depend on the answer (rule 1).

### `GET /v1/homes/plan` (hub-signed, empty body) → `200 HubPlan`

```json
{ "plan": "plus", "state": "active", "ai": true, "aiEventsPerDay": 500,
  "cloud": { "tier": "ai", "retentionDays": 180, "mainRetentionDays": 30, "capBytes": 600000000000 } }
```

- `ai`: the owner has Cloud AI and it's paid (active, trial or grace);
  `aiEventsPerDay` is 0 without it. `cloud` is the paid bundle, `null`
  without one or on hold, expired or refunded; Cloud AI Max is `tier`
  `ai` with `max: true` (`plans.md`).
- Not linked: `409 not_linked` (the hub treats it as free). Bad signature:
  `401 bad_signature`.
- The hub asks when it starts, every 6 hours, and when the plan may have
  changed (below); without an answer it keeps the last one for 24 hours,
  then treats the owner as free.

### When the plan changes

Each time the cloud records a change to an account's entitlements (a
purchase in the app, on a computer or the website, a renewal, a lapse
notice, a refund, a restore that moves a purchase between accounts, a
grant), it sends `{"type":"plan"}` (`signaling.md`, hub connection) to each
hub linked to that account that is connected to the rendezvous at that
moment. A hub that isn't connected gets nothing; it asks this answer each
time its connection is ready (and the rest only when the answer differs).
A failed notice never fails the purchase. The self-hosted helper keeps no
accounts and sends none.

The hub asks for everything that follows from the plan again (this answer,
cloud recording's plans, Cloud AI, the relay's allowance, a backup refused
with `plan_required`) when:

- the cloud sends `{"type":"plan"}`;
- its rendezvous connection is ready and this answer differs from the last;
- the app calls `POST /v1/cloud-recording/refresh` (`hub-api.md`): it does for
  every hub the signed-in owner paired, once each time the account's
  entitlements give a hub something else, and later if a hub can't be
  reached. The call also works over the away connection;
- the hub is linked to an account;
- the answer to an alert (§6) says another number of `days` than the last.

A plan that only ends with time (a lapse past its date with no store notice)
shows at the hub's next turn: up to 6 hours for cloud recording and this
answer, a minute for Cloud AI, a day for a refused backup. Hubs up to 1.0.6
ignore the notice and ask only for cloud recording on a refresh; for them
Cloud AI takes up to 10 minutes and a refused backup up to a day.

Fixtures: `plans/hub_plan_ai.json`, `plans/hub_plan_ai_max.json`, `plans/hub_plan_free.json`.

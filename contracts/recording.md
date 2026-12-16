# Cloud recording (phase 4b)

A camera's clips uploaded to Camstead cloud's bucket, bought per camera from
a plan builder (ADR 0016, ADR 0029). Entitlements: `contracts/plans.md`.
The hub's side: `contracts/hub-api.md` → Cloud recording.

Fixtures: `contracts/fixtures/recording/` (wire shapes and price vectors),
read by `camstead-core` (`recording.rs`, hub shapes), `camstead-domain`
(`recording.rs`, account shapes and prices) and the app
(`features/cloud_recording`). Every price in the app comes from the same
vectors as the cloud's.

## The plan of one stream: `StreamPlan`

```json
{ "stream": "sub", "record": "schedule", "retentionDays": 7,
  "schedule": { "kind": "hours", "rules": [{ "days": ["mon", "tue"], "start": "22:00", "end": "06:00" }] } }
```

- `stream`: `main` (HD) or `sub` (Standard). A camera's plan has one or both,
  never the same twice. A camera that sends one stream at a time
  (`singleStream` in the hub's answer) has one.
- `record`:
  - `events`: each event's video (from the pre-roll the stream has, until
    5 s after the last detection, at most 2 minutes);
  - `continuous`: 24/7, in 60-second segments;
  - `schedule`: continuous while `schedule` is on.
- `schedule` (only with `schedule`, `null` otherwise):
  - `{ "kind": "hours", "rules": [ScheduleWindow] }`: 1 to 7 windows.
    `days` are `mon` … `sun`, `start` and `end` are `HH:MM` in the hub's
    time zone (`ModeAutomation.timeZone`). An `end` before the `start` runs
    past midnight and belongs to the day it starts; `start == end` is the
    whole day. DST works like Home/Away rules: a skipped time moves forward
    by the gap, a repeated one is the first.
  - `{ "kind": "mode", "mode": "away" }` (or `home`): while the hub is in
    that mode.
- `retentionDays`: 1, 3, 7, 14, 30, 60 or 90.

## What the hub measures: `CameraUsage`

```json
{ "mainBps": 3000000, "subBps": 1000000, "eventsPerDay": 50,
  "eventSecondsPerDay": 1250, "awayPermille": 500, "estimated": ["awayPermille"] }
```

- `mainBps`, `subBps`: the stream's video bit rate as received (bits per
  second; an average of what the recorder saw).
- `eventsPerDay`, `eventSecondsPerDay`: the camera's clips over the last 7
  days (count and length, per day).
- `awayPermille`: the share of time the hub spent in Away (0–1000).
- `estimated`: the fields not measured yet, which hold defaults: a stream
  that never ran uses its encoder's `bitrateKbps`, else 3 Mbps (main) and
  512 kbps (sub); no clips yet means 50 events and 1,250 s a day; Away
  defaults to 500 ‰ until a day was seen.

## The price (normative: Rust `camstead_domain::recording::price`, Dart `recordingPrice`)

Integer arithmetic, picodollars (10⁻¹² $), for a 30-day month. Storage is
Cloudflare R2 Standard (prices checked 2026-10-12): $0.015 per GB-month,
$4.50 per million writes (Class A), $0.36 per million reads (Class B), no
egress fee.

| Constant | Value |
|---|---|
| `STORAGE_PICO_PER_BYTE_MONTH` | 15 |
| `WRITE_PICO` | 4,500,000 |
| `READ_PICO` | 360,000 |
| `EGRESS_PICO_PER_BYTE` | 0 |
| `FIXED_PICO_PER_CAMERA` (requests, sweeps, listings) | 10,000,000,000 ($0.01) |
| `SEGMENT_SECONDS` | 60 |
| `DAYS_PER_MONTH` | 30 |
| `MIN_CENTS` | 129 |

For each stream of the plan:

1. `bps` = `mainBps` or `subBps`.
2. `seconds` (recorded a day):
   - `continuous`: 86,400;
   - `events`: `eventSecondsPerDay` (at most 86,400);
   - `schedule` by hours: the minutes of the week (10,080) any window
     covers, counted once, × 60 ÷ 7 (integer division);
   - `schedule` by mode: 86,400 × `awayPermille` ÷ 1000 for `away`,
     86,400 × (1000 − `awayPermille`) ÷ 1000 for `home`.
3. `objects` a day: `eventsPerDay` for `events`, else ⌈`seconds` ÷ 60⌉.
4. `bytesPerDay` = `bps` × `seconds` ÷ 8; `stored` = `bytesPerDay` ×
   `retentionDays`; `uploaded` = `bytesPerDay` × 30.
5. `writes` = `objects` × 30; `reads` = `writes` ÷ 10; `egress` =
   `uploaded` ÷ 10 (a tenth is watched).
6. `cost` += `stored` × 15 + `writes` × 4,500,000 + `reads` × 360,000 +
   `egress` × 0.

Then `cost` += 10,000,000,000, and the camera's price in cents is the larger
of 129 and ⌈`cost` × 200 ÷ (85 × 10¹⁰)⌉ (twice the cost after a 15 %
store fee, rounded up to the cent). `storedBytes` and `uploadedBytes` (sums
over streams) are shown next to the price.

The account's total is the sum of its cameras' prices (active and pending;
ended cameras cost nothing). It rounds up to the first **tier** at or above
it, a product `recording.tier.<cents>` of one subscription group, so a
change is an upgrade or a downgrade:

`129 149 199 249 299 349 399 449 499 599 699 799 899 999 1199 1499 1999 2499
2999 3499 3999 4499 4999 5999 6999 7999 8999 9999`

A total above 9999 can't be bought: the change that would cross it is
refused (`409 plan_too_large`).

**Buying a tier** goes through purchases (`contracts/purchases.md`) like
every plan: App Store products `recording.tier.<cents>` in the group
"Cloud recording" (level 1 = $99.99, level 28 = $1.29), and on Google
Play the subscription `recording` with base plans `tier-<cents>` (`POST
/v1/purchases/google` takes any tier id; the cloud reads the base plan).
A recording tier gives no Plus: it is only the plans' budget.

## Where clips go (storage layout)

One bucket. Every object's key starts with its retention, so one lifecycle
rule per retention value deletes it on time:

```
r<retentionDays>/<hubId>/<cameraId>/<stream>/<YYYY-MM-DD>/<startMs>_<durationMs>_<kind>_<id>.mp4[.sealed]
```

- `YYYY-MM-DD` is the day the clip starts in the hub's time zone (UTC for a
  hubless camera); `startMs` is its start (Unix milliseconds); `kind` is
  `e` (event) or `c` (continuous or scheduled); `id` is a UUIDv7.
- `.sealed`: encrypted by the hub (below). Without it the object is a plain
  fragmented MP4 (hubless cameras, which have no hub to hold a key).
- Lifecycle rules: prefix `r<d>/` expires after `d` days, for each `d`.
- A retired prefix (a stream dropped or its retention changed, a camera
  removed, a plan that ended) is deleted 30 days later by the cloud's daily
  sweep, unless it's in use again by then.
- Deleting the account deletes all of its clips right away (below,
  "Deleting the account").

## Sealed clips (`.sealed`, end-to-end)

The hub encrypts each clip before it leaves the house, with a 32-byte key
only the hub holds (`hub.db`). The cloud stores ciphertext; playback goes
through the hub, which decrypts.

```
"CSR1" | chunkSize: u32 BE | salt: 16 bytes | chunk 0 | chunk 1 | … | last chunk
```

- `key` = HKDF-SHA256(ikm = the hub's recording key, salt, info =
  `camstead-recording-v1`), 32 bytes.
- Each chunk is ChaCha20-Poly1305 over up to `chunkSize` (1 MiB) bytes of
  the MP4: ciphertext + 16-byte tag. Nonce: 7 zero bytes, the chunk index
  (u32 BE), then 1 for the last chunk and 0 otherwise. AAD: the object's
  key (UTF-8), so a clip can't be moved to another camera or day.
- An empty file is one empty last chunk.
- Fixture: `fixtures/recording/sealed.json` (key, object key, plaintext,
  sealed bytes, all hex).

## Hub ↔ cloud: `POST /v1/recording/hub`

Hub-signed like the push relay (`contracts/push.md`: `X-Camstead-Hub`,
`-Timestamp`, `-Signature` over `camstead-push:<ts>:<sha256(body)>`). A
helper without cloud recording (self-hosted) answers `404`; the hub then
records only on its own storage and asks again in 6 hours.

Request (`HubRecordingRequest`): the hub's cameras and what it measured.

```json
{ "cameras": [ { "cameraId": "0192…", "name": "Porch", "usage": CameraUsage } ] }
```

Answer (`HubRecording`), `Cache-Control: no-store`:

```json
{
  "cameras": [
    { "cameraId": "0192…", "state": "active",
      "streams": [ { "stream": "sub", "record": "continuous", "retentionDays": 7, "schedule": null,
                     "prefix": "r7/0192…hub/0192…cam/sub/" } ],
      "endedAt": null, "deleteAt": null }
  ],
  "storage": { "endpoint": "https://<account>.r2.cloudflarestorage.com", "region": "auto", "bucket": "camstead-recordings-prod" },
  "upload": { "accessKeyId": "…", "secretAccessKey": "…", "sessionToken": "…",
              "expiresAt": "2026-10-12T19:00:00.000Z" },
  "read": { "accessKeyId": "…", "secretAccessKey": "…", "sessionToken": "…",
            "expiresAt": "2026-10-12T19:00:00.000Z" },
  "checkAgainAt": "2026-10-12T18:15:00.000Z"
}
```

- The hub's owner account (hub linking, ADR 0014) decides: no linked
  account, or no plan for this hub, is `"cameras": []` with `upload` and
  `read` null. Recording follows its camera's home: the cameras listed are
  the ones the hub's owner pays for.
- `state`: `active` (upload these streams) or `ended` (the plan ended or the
  camera was removed: no uploads; its clips stay readable until
  `deleteAt`). A camera whose plan waits for payment isn't listed.
- `upload`: R2 temporary credentials (`object-read-write`, 1 hour) scoped to
  exactly the active streams' `prefix`es. Nothing else in the bucket can be
  written with them.
- `read`: `object-read-only` credentials for `r<d>/<hubId>/<cameraId>/`, each
  retention `d`, of every listed camera (active or ended), so the hub can
  list and play what it uploaded, also after the plan ended.
- `storage.root` (optional, `"dev/"`): the folder this cloud's keys live
  under when clouds share a bucket (dev and prod share `camstead`; prod is
  at its top, without `root`). Prefixes and keys here never include it:
  the hub's stores put it in front of every key, and the cloud scopes
  credentials and sweeps under `root + prefix`. SSM `cloudflare/r2` holds it
  as `"root"`; the bucket's lifecycle rules cover `r<d>/` and `dev/r<d>/`.
- `checkAgainAt`: when to ask again (15 minutes with cameras listed, 6 hours
  without; always before the credentials expire). The app makes the hub
  ask now when the account's plan changes (`POST
  /v1/cloud-recording/refresh`; `homes.md` §9 "When the plan changes"). A failed ask is retried
  after a minute, doubling to 15; a `401` comes before the rendezvous has
  taken the hub's key, so the hub also asks again as soon as the
  rendezvous says `ready`, and right after it is linked to an account.
- The cloud keeps the latest `usage` of each camera; a price is computed
  from the larger of what the app sent and what the hub measured.

## Account: the plans

Signed in (bearer token). The account must own the hub (`HubOwners`), or
`403 not_hub_owner`. Without cloud recording set up (local server without a
bucket, self-hosted helper): `503 recording_unavailable`.

### `GET /v1/recording` → `RecordingEntitlement`
### `PUT /v1/recording/cameras/{hubId}/{cameraId}` `RecordingCameraRequest` → `RecordingEntitlement`
### `DELETE /v1/recording/cameras/{hubId}/{cameraId}` → `RecordingEntitlement`

`RecordingCameraRequest`:
```json
{ "name": "Porch", "streams": [StreamPlan], "usage": CameraUsage }
```
`400 invalid_request` for a bad plan (no stream or the same twice, an
unknown retention, a schedule without windows or with a bad time); `409
plan_too_large` when the account's total would pass the top tier.

`RecordingEntitlement` is also `recording` in `GET /v1/me/entitlements`
(`contracts/plans.md`):

```json
{
  "cameras": [RecordingCamera],
  "totalCents": 728,
  "product": "recording.tier.799",
  "subscription": { "product": "recording.tier.799", "state": "active", "store": "apple",
                    "renews": true, "expiresAt": "2026-11-12T16:00:00.000Z" }
}
```

- `totalCents`: the asked plans' prices summed; `product`: the tier that
  total needs (null with no plan asked). When it differs from
  `subscription.product`, the app buys it (an upgrade or a downgrade).
- `subscription`: the account's recording subscription as the stores report
  it (`null` before the first purchase). `state` as in `Entitlements`.

`RecordingCamera`:
```json
{
  "hubId": "0192…", "cameraId": "0192…", "name": "Porch",
  "state": "active",
  "streams": [StreamPlan], "usage": CameraUsage, "priceCents": 129,
  "pending": null,
  "endedAt": null, "deleteAt": null
}
```

- `state`:
  - `active`: uploading `streams`, paid for at `priceCents`;
  - `pending`: asked for, waiting for a tier that covers it (`pending`
    holds what was asked; `streams` is empty);
  - `ended`: the subscription lapsed (`expired`, `refunded`, `hold`) or the
    camera was removed. Nothing uploads; clips stay downloadable until
    `deleteAt` (30 days after `endedAt`, ADR 0016 §6). `streams` is what was
    recorded last.
- `pending` on an `active` camera: a change waiting for the upgrade
  (`{ "streams": […], "usage": …, "priceCents": 599 }`).

### What the plans store (`ownStorage`)

Prices are estimates from what the app and the hub measured. The cloud's
daily sweep measures what the per-camera plans really store, and compares
it with what their prices pay for: for each active plan, `(priceCents × 85
× 10¹⁰ ÷ 200 − 10¹⁰) ÷ 15` bytes (the price's storage at cost; $1.29 pays
for 35.9 GB). After a smaller plan or a removed camera, the larger figure
stands for 30 days, while the clips it left are kept.

`recording.ownStorage` has the shape of `recording.storage` (below), left
out before the first measure: `capBytes` is what the prices pay for.

- under 130 %: `level: ok`;
- 130 % or more: `warn`; nothing else changes;
- 200 %: `full`: the per-camera plans stop uploading. The hub's answer lists
  their cameras as `ended` without streams or `deleteAt`, with no upload
  credentials for them, and `GET /v1/recording` shows them `ended` with
  `deleteAt: null`. **No clip is deleted for it**; they expire by their
  retention and stay readable. Uploads start again under 130 %, or at once
  when a plan asked again (at the hub's latest figures) pays for what's
  stored.

### What a change does (the cloud decides, at each read)

With a paid subscription (`active`, `trial`, `grace`), the tier's cents are
the budget:

1. A change that costs the same or less (a downgrade) applies at once, and
   only to what's recorded from then on: a dropped stream or an old
   retention's prefix is retired (deleted 30 days later, or by its
   lifecycle rule first).
2. New cameras and upgrades apply in the order they were asked while the
   budget covers them; the rest stay `pending`.
3. A removed camera ends at once (its prefixes retired).

Without one (none yet, or `hold`, `expired`, `refunded`): every active
camera ends, its prefixes retired; uploads stop at the hub's next answer.
Buying again before `deleteAt` brings the asked plans back, and their
clips with them.

## Cloud bundles (ADR 0118)

Cloud Unlimited 30, Cloud Unlimited 180 and Cloud AI record every camera
of the account's linked hubs, with no per-camera price. Per-camera plans
stay on sale; a camera with its own plan keeps it and the bundle leaves
it alone (`ownPlan`, below).

- **What uploads.** Event clips only. Unlimited 30: the main stream, kept
  30 days (`r30/`). Unlimited 180 and Cloud AI: the main stream 30 days
  and the sub stream 180 days (`r180/`, moved to R2 Infrequent Access
  after 30 days by the bucket's lifecycle,
  `cloud/infra/r2/lifecycle.sh`).
- **Which cameras.** Every camera the hub reports in
  `POST /v1/recording/hub` (at most 256 per account), unless the owner left
  it out or it has its own plan. The hub's answer carries them like any
  camera with a plan. A camera whose hub is linked to another account now
  leaves the bundle at the next sweep, which never measures or thins it
  (its clips are the new owner's).
- **The fair-use cap** (`cloud.capBytes`: 250 GB, 600 GB, 600 GB). The
  daily sweep measures the account's bytes, with those of cameras that left
  the bundle until they're deleted (`recording.storage`):
  - under 80 %: `level: ok`;
  - 80 % or more: `warn` (the app shows the bar in amber);
  - 100 %: `full`: new clips upload on the sub stream only, the main
    stream pauses, every day already kept stays; it clears under 90 %;
  - past 120 % (only the sub stream left to cut): the sweep deletes the
    oldest days until the account is under the cap, and sets
    `storage.thinnedAt`.
- **A lapse** (`hold`, `expired`, `refunded`): every covered camera ends,
  its clips readable until `deleteAt` (30 days), as for per-camera plans.

`recording.storage`: `{ usedBytes, capBytes, level, measuredAt, thinnedAt? }`
(left out without a bundle). `recording.covered`: one per camera the
bundle covers or covered: `{ hubId, cameraId, name, state, streams,
deleteAt? }`, `state` `active`, `off` (left out by the owner),
`own_plan` (its own plan records it) or `ended`. Fixture:
`recording/entitlement_bundle_full.json`.

### `PUT /v1/recording/covered/{hubId}/{cameraId}` `{ "off": bool }` → `RecordingEntitlement`

Leaves a camera out of the bundle (`off: true`) or puts it back; `404`
for a camera its hub never reported. A camera left out stops uploading at
the hub's next request; its clips stay until they age out.

### Locally

`POST /_local/recording/usage` `{ accountId, usedBytes, thinned? }` sets
what the sweep would have measured, and answers the account's
`RecordingEntitlement` (the cap journey; `cloud/e2e/tests/recording.rs`).

## Cameras without a hub: FTPS

In Phone only (ADR 0034) a camera with a plan uploads its own clips to
Camstead cloud's FTPS server (`camstead-ftps`; explicit TLS on both
channels, required; passive mode). Its clips land as plain `.mp4` (no hub
to seal them) under its plan's prefix, named by when they arrived (a
camera's clock has no zone) and their `mvhd` length, `c` for continuous or
scheduled plans and `e` for events. Pictures aren't kept.

### `POST /v1/recording/ftps` (hub-signed)

```json
{ "cameraId": "0192…" }
```

`200`, `Cache-Control: no-store`:

```json
{ "host": "ftps.mycamstead.com", "port": 21, "user": "c3f9a1b2c4d5e6f", "password": "<32 hex>" }
```

A new login for one of the hub's cameras that has a plan on its owner's
account (`404` otherwise, `409 not_linked` for a hub with no owner). It
replaces the camera's last one. The cloud keeps only the password's hash;
the hub hands both to the camera and keeps nothing. `404` everywhere when
the cloud has no FTPS ingest (SSM `ftps`).

### `POST /v1/recording/ftps/auth` (the ingest server)

`Authorization: Bearer <the server's token>` (the cloud keeps its hash),
`{ "user", "password" }`. `200`:

```json
{ "hubId": "…", "cameraId": "…",
  "stream": { "stream": "sub", "record": "continuous", "retentionDays": 7, "schedule": null,
              "prefix": "r7/<hub>/<camera>/sub/" },
  "storage": { "endpoint": "…", "region": "auto", "bucket": "…", "root": "dev/" },
  "upload": { "accessKeyId": "…", "secretAccessKey": "…", "sessionToken": "…", "expiresAt": "…" } }
```

`stream`, `storage` and `upload` are `null` while the camera has no active
plan (the server refuses its clips). The plan is decided first, so a lapse
refuses at the next login. `upload` may write under `stream.prefix` only.
Anything else is `401`. The server (`camstead-ftps` binary) checks every
login; cameras log in for every upload, which renews the credentials.

## Encrypted with your key (ADR 0035)

An option the account turns on: the ingest seals each camera upload with
the account's current public key before storing it, and only the owner's
phones hold the private keys.

### Keys

- An X25519 key pair made on the phone. `keyId` = base64url (no padding) of
  the first 16 bytes of SHA-256(the raw 32-byte public key). `publicKey` =
  base64url of the raw public key, `seed` = base64url of the raw private
  key.
- **Key file** (what "Save key file" shares; the app reads it back):
  ```
  camstead-clip-keys-v1
  <keyId> <seed>
  <keyId> <seed>
  ```
  one line per key, oldest first; the last is the current one. The file
  ends with a newline; readers skip blank lines and take CRLF. A line whose
  seed doesn't give its `keyId` makes the whole file invalid.
- **Merging** (an import, the cloud's copy, another phone): keys are
  joined by `keyId`, new ones before this phone's current key, which stays
  current, unless the key the cloud seals with (`GET clip-key`) is in the
  keyring: that one becomes current.
- **The cloud's copy** (`PUT /v1/recording/clip-keys`): the key file,
  sealed with `K = HKDF-SHA256(ikm = the recovery code's 32 characters,
  read as `contracts/homes.md` §4 says: upper case, no spaces or `-`, `O` as
  `0`, `I` and `L` as `1`; salt = empty, info = "camstead-clip-keys-v1" ||
  accountId)`, ChaCha20-Poly1305 with a random 12-byte nonce and no AAD:
  `sealed` = base64url(nonce || ciphertext || tag). `codeKeyId` =
  base64url of the first 16 bytes of SHA-256(K), so a phone can tell
  whether its code opens it. A phone without the code can import a key
  file for itself and its hub, but can't update the cloud's copy.

### `GET`/`PUT`/`DELETE /v1/recording/clip-key` (signed in)

`PUT` `{ "publicKey": "…" }` → `200 { "keyId", "publicKey", "setAt" }`:
from now on the ingest seals with it. `GET` answers the same, `404` while
off. `DELETE` → `204`: new clips are stored plain again.

### `GET`/`PUT /v1/recording/clip-keys` (signed in)

`PUT` `{ "sealed": "…", "codeKeyId": "…" }` (64 KiB at most) → `204`;
`GET` → `200 { "sealed", "codeKeyId", "updatedAt" }`, `404` without one.
The cloud can't read it.

### The ingest

`FtpsAuth` gains `sealTo`: `{ "keyId", "publicKey" }` while the account has
a clip key, else `null`. A sealed clip is stored as `….mp4.sealed` in
`CSA1`:

```
"CSA1" | chunkSize u32 BE | keyId (16 bytes) | ephemeral public key (32) | salt (16) | chunks…
```

`fileKey = HKDF-SHA256(ikm = X25519(ephemeral, recipient), salt,
info = "camstead-clips-v1" || ephemeral public || recipient public)`. The
chunks are as in `CSR1`: ChaCha20-Poly1305 over up to `chunkSize` bytes
(1 MiB), nonce = 7 zero bytes | chunk index u32 BE | last-chunk flag, AAD =
the object's key (without the cloud's `root`). The vector is
`fixtures/recording/sealed_to_key.json`.

### Playing (the hub inside the app)

`PUT /v1/cloud-recording/keys` (owner, the hub inside the app only)
`{ "keys": [{ "keyId", "seed" }] }` → `204`. The hub keeps them in memory,
and the app sends them again when it starts the hub. A `CSA1` clip whose
key the hub doesn't have answers `409 needs_key` with `{ "keyId" }` in
`error.details`.

## The daily sweep

`recording-sweep` (hosted, daily; locally `POST /_local/recording/sweep`):
first the purge pass (below), then
for every account with plans, apply the rules above (so a lapse is seen
even when no hub asks), then delete every retired prefix past its
`deleteAt`, and drop ended cameras whose prefixes are all gone.

## Deleting the account

Deleting the account (`DELETE /v1/me`) deletes its clips right away
(2026-12-05; ADR 0029, amendment 2026-12-05), not when their
retention runs out.

- **What:** `r<d>/<hubId>/<cameraId>/` for every retention in
  `RETENTION_DAYS`, for each camera the account has or had a plan or a
  bundle for, or still has a prefix written or retired for: every stream,
  sealed or plain, the hubless cameras' FTPS uploads included.
- **When:** the request only queues those folders (`REC#PURGE`,
  `<accountId>` on the hubs table, with the plans cleared as before) and
  answers `202`. The purge pass (`recording-sweep` with
  `{"only":"purges"}`, hourly; and first in the daily sweep) lists each
  folder and deletes up to 1000 keys per `DeleteObjects` (a key it
  refuses is tried alone), until the folder is empty. A folder that still
  fails after 3 tries stays queued for the next pass; a finished account's
  queue item is deleted. So: within the hour as a rule, within a day
  unless the bucket fails all day.
- **Never anyone else's:** only exactly one camera's folder is queued or
  deleted (a known retention, ids not empty and without `/`, ending in
  `/`, so `r30/h/c1/` never matches `r30/h/c10/…` or another hub). A hub
  linked to another account by the time the pass runs keeps its folders:
  a hub's clips follow the hub, as in the daily sweep.
- Removing a camera, a stream or a plan still keeps the clips 30 days
  ("Where clips go").

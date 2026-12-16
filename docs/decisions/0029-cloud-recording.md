# Cloud recording

## Context

ADR 0016 sells cloud recording per camera from a plan builder, priced live
from $1.29, with a lapsed plan's clips kept 30 days. The hub already copies
clips to any S3 bucket (ADR 0010). Phase 4b needs the bucket, a cost model,
credentials a hub can't misuse, and privacy for what leaves the house.

## Decision

1. **Cloudflare R2, one bucket.** Checked 2026-10-12: R2 Standard is
   $0.015/GB-month, $4.50 per million writes, $0.36 per million reads, no
   egress fee; S3 Standard (us-east-1) is $0.023, $5, $0.40 and $0.09/GB out.
   Clips are written once and watched through the hub, so storage and egress
   dominate: R2 costs about two thirds of S3 and nothing to watch. Cloudflare
   is already our TURN provider. R2 also has prefix- scoped temporary
   credentials and prefix lifecycle rules.
2. **Cost model** (`camstead_domain::recording::quote`, mirrored in Dart, 13
   shared vectors): per stream, bytes a day = measured bit rate × seconds
   recorded (24/7, the week's scheduled minutes ÷ 7, the measured Away share,
   or the camera's measured event seconds); stored = a day × retention; writes
   = one per 60 s segment or per event; a tenth read back; plus a little a
   camera for requests and sweeps. Examples (3 Mbps main, 1 Mbps sub, 50
   events of 25 s a day): sub events 7 days or main events 30 days $1.29; a
   busy street (200 events) $2.08; sub 24/7 7 days $3.16; sub 24/7 + main
   events 30 days $12.44; main 24/7 30 days $34.80. The account's total rounds
   up to one of 28 price points `recording.tier.<cents>` ($1.29–$99.99) in one
   subscription group; above the top one a change is refused (main 24/7 for 90
   days is $103.41).
3. **The budget is the tier.** The cloud keeps each camera's asked plan;
   downgrades apply at once, upgrades and new cameras when the store reports a
   tier that covers them (the purchases crate, `Kind::Recording`). A lapse
   (`hold`, `expired`, `refunded`) ends every camera.
4. **Credentials:** `POST /v1/recording/hub` (hub-signed, the owner's plans
   for that hub) answers 1-hour R2 credentials, `object-read-write` on exactly
   the active streams' prefixes and `object-read-only` on the camera's own.
   The hub's existing `object_store` path uploads.
5. **Layout and retention:** `r<days>/<hub>/<camera>/<stream>/<date>/…`. One
   lifecycle rule per retention value deletes on time for free; a prefix no
   longer written (a dropped stream, a changed retention, a lapse, a removed
   camera) is deleted by the daily sweep 30 days later unless written again.
   Deleting the account deletes its clips right away (amendment 2026-12-05
   below).
6. **Sealed on the hub.** Each clip is encrypted before upload
   (ChaCha20-Poly1305 per 1 MiB chunk, HKDF per clip, the object key as AAD)
   with a key only the hub holds. Playback and download go through the hub,
   which opens them. Trade-offs: a lost hub loses its clips unless it's
   restored from a Plus backup (the key is in `meta`, which backups carry); no
   direct share links from the bucket; hubless (FTPS) cameras have no hub, so
   their clips are plain.
7. **Hubless cameras over FTPS:** `camstead-ftps` (hub crates, ADR 0017) is an
   explicit-TLS FTP server on libunftp that takes uploads under per-camera
   logins and puts clips in the same layout. It needs an always-on host, so it
   isn't deployed (about $5–8 a month).

## Consequences

- The hub records 60 s segments or event clips to a spool (1 GiB, a day)
  and never waits on the network; its own History and storage target are
  untouched, so a lapse leaves the hub recording as before.
- A price trusts measured bit rates; the cloud keeps the larger of the
  app's and the hub's figures. Metering stored bytes is future work.
- Before deploy: the R2 bucket, its lifecycle rules, the API token (SSM
  `cloudflare/r2`) and the 28 store products (`asc_plans.sh`,
  `play_plans.sh`). Only hubs linked to their owner's account
  (ADR 0028) record.

## Amendment 2026-12-05: deleting the account deletes its clips right away

Decided 2026-12-05. Before it,
deleting the account cleared its plans and its clips stayed in the bucket
until their retention ran out (up to 180 days).

- **What goes:** every clip of every camera the account has or had a plan
  or bundle for: `r<d>/<hubId>/<cameraId>/` for each retention, so every
  stream, every retention and the hubless (FTPS) uploads, sealed or plain.
- **How:** `DELETE /v1/me` only queues those folders (`REC#PURGE/<accountId>`,
  `RecordingHooks::purge`) and returns. The recording sweep's purge pass
  (hourly, and first in the daily sweep) lists each folder and deletes it
  1000 keys at a time (S3 `DeleteObjects`), trying a folder 3 times a
  pass; what still fails stays queued for the next pass. In practice the
  clips are gone within the hour, and within a day unless the bucket
  fails all day.
- **Only that account's:** a queued folder is exactly one camera's
  (`r<d>/<hubId>/<cameraId>/`, a known retention, ids without `/`), so the
  trailing `/` keeps it from matching another hub or camera. A hub linked
  to another account by the time the pass runs keeps its folders (a hub's
  clips follow the hub, as in the daily sweep), so a camera re-added there
  isn't touched.
- **Unchanged:** removing one camera, dropping a stream, changing a
  retention or a plan that ends still keep the clips 30 days (rule 5).
- **Left as before:** clips of a hub the account had already handed to
  another account stay with that hub until their retention runs out.

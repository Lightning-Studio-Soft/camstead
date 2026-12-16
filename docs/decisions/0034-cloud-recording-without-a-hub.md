# Cloud recording without a hub

## Context

ADR 0033 records around the clock on the camera's own card with no hub.
Cloud recording without one was decided too (2026-10-14), at about $5–8 a month for an always-on ingest host
(ADR 0029 §7). Already built: `camstead-ftps` (explicit-TLS FTP server
writing plain clips in the bucket layout), the cloud's plans and scoped
R2 credentials (`POST /v1/recording/hub`), and the hub's cloud clip
listing and playback, which already opens unsealed clips. In Phone only the
hub inside the app is a real hub (its own keys, linkable to the account),
but it only runs while the app is open.

## Decision

1. **The camera uploads itself.** In Phone only, a camera with a cloud
   plan is set (through the hub inside the app, at home) to upload its
   video over FTPS to the cloud's ingest server, on the week its plan
   records: every hour for 24/7, the event weeks for events, the plan's
   hours for a schedule. Home/Away schedules aren't offered without a
   hub. One stream per camera (the camera uploads one).
2. **Logins from the cloud, per camera:** `POST /v1/recording/ftps`
   (hub-signed, `{cameraId}`) answers `{host, port, user, password}` for a
   camera of the hub's owner that has a plan. Each call replaces the
   camera's login. The user is short and random, and the password is
   128-bit (32 hex characters: cameras keep short fields), kept only as a
   hash. The hub passes it to the camera and keeps nothing.
3. **The ingest server holds no bucket key.** It checks each login with
   the cloud (`POST /v1/recording/ftps/auth`, the server's token), which
   answers the camera's prefix (`r<days>/<hub>/<camera>/<stream>/`, `null`
   without an active plan) and 1-hour R2 credentials for that prefix only.
   A lapsed plan refuses uploads at the next login.
4. **Clips are plain** (no hub holds a key; ADR 0029 §6) and placed by
   when they arrive, `c` for continuous and scheduled uploads, `e` for
   events. The hub inside the app lists and plays them like any cloud
   clip while the app is open, with the read credentials it already gets.
5. **Hosting:** one small arm64 EC2 instance per environment, in the
   `camstead-cloud-<env>` account, with an Elastic IP,
   `ftps[-dev].mycamstead.com`, a Let's Encrypt certificate, port 21 and a
   passive range open. Dev first, then prod.
   *Since then* prod runs on Lightsail with a static IP (2026-10-14), and
   dev's EC2 host runs on demand without an Elastic IP (2026-10-24): each
   boot sets the name to its own address, and it stops itself when idle
   (`cloud/agent-notes/infra.md` "Dev's FTPS host on demand"). Dev's host
   was removed on 2026-12-05 (only prod costs money);
   `make ftps-plan`/`ftps-apply ENV=dev` recreates it.

## Consequences

Phone only gets cloud recording that runs with the app closed. Without
TLS on the camera's side, nothing is uploaded (explicit TLS is required).
The camera's FTP settings belong to Camstead while a plan is on. Clips
leave the house unencrypted, which the plan builder says. Cameras that
can't do FTPS keep "Needs a hub at home".
Checked end to end with the test E1 Pro on 2026-10-14
(`docs/qa/2026-10-14-cloud-recording-without-hub`): set, a 104 s sub clip
uploaded and played through the hub, cleared at the plan's end. The
camera streams each file while it records (one STOR, a fragmented MP4 cut
at `maxSize`) and doesn't check the server's certificate.

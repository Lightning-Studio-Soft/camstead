# Cloud recording without a hub, end to end (2026-10-14)

**Before you run the scripts:** `export MAC=user@mac-host` (the Mac over SSH; the scripts stop if it is unset).

ADR 0034. The camera uploads its own video to Camstead cloud's FTPS ingest.
The hub inside the app (Phone only) gets it a login from the cloud, sets it,
and clears it when the plan ends.

**Captured:** no screens. The test Reolink E1 Pro (fw 3.1.0.4417, reset,
factory login), from a Linux machine and the build Mac on the same LAN.

```
nix develop .#rust -c docs/qa/2026-10-14-cloud-recording-without-hub/hubless_qa.sh \
  docs/qa/2026-10-14-cloud-recording-without-hub/private/out <camera> 90
```

## What runs where

| Where | What |
|---|---|
| The Linux machine | the local cloud (`camstead-cloud` on DynamoDB Local: accounts, plans, the fake store, FTPS logins), a local S3 server (rclone) for the bucket, and a hub run as the hub inside the app (`--this-phone`: home only, linked to the account) |
| The Mac (on the camera's LAN) | the FTPS ingest (`camstead-ftps` in cloud mode, a v3 self-signed certificate), as the camera must reach it; an SSH reverse tunnel takes its calls to the cloud and the bucket back |
| The camera | its FTP settings saved first, put back exactly at the end; its video is kept out of git and deleted after the checks |

## Results

| Step | Result |
|---|---|
| Before | camera FTP: continuous 0/168 h, motion 168/168 h (saved) |
| The hub | the camera online, `capabilities.selfUpload` true |
| The account | signed in (email code); the hub linked with a ticket (`PUT /v1/hub/account`), as the app does in Phone only |
| A plan | sub 24/7, kept 1 day: `recording.tier.129` bought (fake store) |
| The hub sets the camera | `selfUpload` true in its status; the camera's test file reached the ingest |
| The camera, as set | FTP on, the Mac's address and port, passive (`mode` 2), sub stream (`streamType` 1), continuous 168/168 h, events 0/168 h |
| 90 s later, the plan ends | the camera's FTP off, continuous 0/168 h; it closed its open file |
| The bucket | 1 clip under `r1/<hub>/<camera>/sub/2026-10-14/`, `1791985707821_103925_c_<id>.mp4`, 1,596,287 bytes; nothing anywhere else |
| The clip | H.264 896×512, 104.0 s (ffprobe). The stored length (103,925 ms) is the fragments' own, as the camera's MP4s are fragmented |
| Played back through the hub | the same 1,596,287 bytes, H.264 896×512, 104.0 s |
| After | camera FTP settings identical to before |

The ingest's log shows the cloud client without
its token, and no camera password: libunftp logs its server, accounts
included, at every connection.

## Encrypted with your key (ADR 0035), `ENCRYPT=1`

```
ENCRYPT=1 nix develop .#rust -c docs/qa/2026-10-14-cloud-recording-without-hub/hubless_qa.sh \
  docs/qa/2026-10-14-cloud-recording-without-hub/private/out-encrypted <camera> 90
```

The same run, with a test X25519 key made here (openssl) as the account's
clip key. The app makes its own on the phone; this checks the hub, the
cloud and the ingest with the real camera.

| Step | Result |
|---|---|
| The clip key | `PUT /v1/recording/clip-key` with the public half only; the cloud's `keyId` is the one computed here (SHA-256, first 16 bytes) |
| The camera | set as above (FTP on, sub, continuous 168/168 h), cleared when the plan ended |
| The bucket | 1 object, `…_103925_c_<id>.mp4.sealed`, 1,701,673 bytes, starts `CSA1`, sealed to the account's key id; no plain `.mp4` anywhere; ffprobe can't read it |
| The hub, without the key | `409 needs_key`, `details.keyId` = the account's key |
| The key to the hub | `PUT /v1/cloud-recording/keys` → `204` (kept in memory) |
| Played back through the hub | 1,701,569 bytes (the sealed size less the 72-byte header and two 16-byte tags), H.264 896×512, 104.0 s |
| Logs | the key's seed is in none of them (ingest, hub, cloud); the token isn't in the ingest's |
| After | camera FTP settings identical to before |

## Found by the first runs, fixed

- The hub inside the app asked the cloud for its plans about 300 times a
  second: its ask loop compared the cloud it last asked with the
  away-access one, which this phone never has. The cloud answered 429.
  Fixed. The Phone only hub test now checks one ask per refresh;
  it failed with 135 before the fix.
- The ingest binary links two TLS backends, so it installs aws-lc-rs as
  rustls's default.
- macOS's `openssl` (LibreSSL) makes X.509 v1 certificates, which rustls
  refuses ("error initialising Rustls"). The script adds a subjectAltName,
  which makes them v3 (`hub/agent-notes/`).

## Not covered here

- The hosted ingest (`ftps-dev.mycamstead.com`) and a store purchase: this
  run used the local cloud's fake store.
- The app's screens on a phone. The flow is in widget tests and goldens
  (`cloud recording plan phone only`, `cloud recording overview phone
  only`).

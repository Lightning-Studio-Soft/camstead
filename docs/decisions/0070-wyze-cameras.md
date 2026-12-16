# Wyze: video through the maker's cloud, only when the owner says

Date: 2026-10-23. Status: accepted, under the decision on maker clouds
(2026-10-22: as many brands as can be reached with live view, each with Ring's
opt-in, ADR 0061). The same exception to rules 1 and 2 as ADR 0061.

## Context

Wyze's cameras stream locally only over ThroughTek's TUTK with a DTLS
suite no Rust library offers (ADR 0060), except the Cam v3 and Pan v3 on
Wyze's own RTSP firmware (the `wyze` preset). Wyze's app and web viewer
reach them through Wyze's cloud: `get-streams` names an Amazon Kinesis
Video Streams signalling channel, signed for a viewer, and the camera
streams WebRTC there. Wyze asks third-party apps to sign in with a
developer API key the owner makes at developer-api-console.wyze.com (one
per account, valid a year; Wyze's support article "Creating an API Key").
Open-source clients that speak this path: go2rtc's `pkg/wyze`, wyze-api,
wyze-node, wyze-snapshot (MIT), ha-wyzeapi (Apache-2.0), wyze-sdk
(Unlicense); docker-wyze-bridge (AGPL) and wyzeapy (GPL) were read for
facts only. No decompiled app was used.

## Decision

1. **Ring's opt-in, as is** (ADR 0061 §1–3, 5): `capabilities.cloudVideo`
   `wyze`, `cloudVideo` starts `ask`, nothing is asked of Wyze's stream
   service while it's off, one session per camera for every viewer and
   recording, ended ~10 s after the last leaves (closing the signalling
   and the peer is all Wyze's clients do to stop one).
2. **The sign-in, with the owner's own developer key**: the account's
   email and password (hashed three times with MD5, as Wyze takes it) and
   the key with its id as Wyze's `apikey` and `keyid` headers. When Wyze
   asks for two-step verification, its code (an authenticator app's
   first, else a text, else an email) comes back as `makerCode`. The
   catalog's `wyze-cloud` line carries `signIn` and a new `makerKey` flag;
   the request a new `makerKey` field (`{keyId, apiKey}`), on the add and
   on the sign-in again. **Kept: Wyze's refresh token, the user id and the
   phone id the hub signs in as** (`wyze1.`, sealed in Phone only, ADR
   0044); the newest when Wyze turns it over. **Never kept: the password
   or the key**: a revoked sign-in ("Sign in to Wyze again") asks for both
   again, then the code. The access token stays in memory, refreshed after
   23 hours (Wyze says two days) or when Wyze refuses it (`2001`).
3. **The cameras and doorbells** of the account are its channels, by
   name; the models named (Cam v3, Video Doorbell v2, Battery Cam Pro…).
   A Cam v1 (TUTK only) or Cam Pan v4 (Agora only) is refused when added.
4. **Video:** `get-streams` signed as Wyze's web viewer signs it
   (`signature2`), then the Kinesis viewer that SimpliSafe's cameras use
   (ADR 0068), moved to `camstead_cloudkeys::webrtc` for both. Two quirks
   from ha-wyzeapi: a signed address Wyze sends encoded twice is undone
   once; a master answering the receive-only offer `sendrecv` is read as
   `sendonly` (now for every maker). Opus becomes G.711.
5. **Events** from Wyze's event list, one poll per account every 10 s for
   all its watched cameras: motion (1, 6, 7, 13), a doorbell's press (10)
   as a 5 s `visitor`, Wyze's AI tags as a person, a vehicle, a pet or a
   baby crying. Wyze pushes only to its own app.
6. **Pictures never wake a camera:** an event's, else Wyze's last
   thumbnail from the device list, both presigned links fetched without a
   token, from Wyze's domains and S3 only.
7. **Wyze's rate limit is held to**: with 10 requests or fewer left in
   Wyze's window (`X-RateLimit-Remaining`), every call waits until it
   resets (`X-RateLimit-Reset-By`), answered `429 rate_limited`; `3044`
   the same. The device list is shared for 20 s per account.
8. `api.wyzecam.com` still chains to DigiCert's legacy Global Root CA,
   which Mozilla's list (and so webpki-roots) no longer has: Wyze's client
   alone trusts that one public root, beside the web's.
9. **Not built:** talk, PTZ, sirens, lights, Wyze's recordings, the Pan
   v4's Agora path, local TUTK.

## Consequences

- **Wyze's terms** forbid apps it hasn't approved that interact with its
  products, and reverse engineering; its key portal is for "Home Bridge or
  other third-party apps". Wyze may change or block this at any time, and
  could revoke a key.
- **Plans:** Wyze's web viewer lets a free account stream one camera a
  month; whether `get-streams` holds the hub to that isn't known. The
  first-view question says "Wyze's plans may limit this".
- Wyze sees every session; a battery camera drains while watched; events
  come once Wyze has them, later than in Wyze's app.
- Verified only against a fake Wyze cloud shaped from the references
  (`docs/qa/2026-10-23-wyze-furbo`); never a real Wyze account, key or
  camera. Unverified: whether Wyze asks for a code at all with a
  developer key (wyze-node says the key stands for the second factor),
  where the second step goes with one (older clients sent it with Wyze's
  app's own key, which Camstead doesn't use), the Kinesis sound codec,
  whether battery cameras answer while asleep, `recipientClientId` on
  Wyze's own signalling server for its Gwell-made cameras, a revoked
  refresh token's code, the refresh token's 30 days.
- *2026-10-23:* cameras with DTLS firmware play and talk at home over
  TUTK first; this path is then only the fallback (ADR 0082).

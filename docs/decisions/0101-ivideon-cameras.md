# Ivideon: its web app's sign-in, video through Ivideon's cloud

Date: 2026-10-23. Status: accepted, under the decision on maker clouds
(2026-10-22: as many brands as can be reached with live view, each with Ring's
opt-in, ADR 0061; ports from permissively licensed code and documents only).
 Supersedes ADR 0095. The same exception
to rules 1 and 2 as ADR 0061.

## Context

Ivideon is a cloud video service (its own cameras, partner cameras with
its firmware, any camera through Ivideon Server); its video is through
its cloud only. ADR 0095 stopped at go2rtc's `ivideon` source, which
plays public cameras alone. Found since (no Ivideon account, call or app
used):

- **alexanderznamensky/Ivideon** (MIT, v1.3.1, 2026-05) signs in with the
  owner's email and password: `POST /auth/oauth/token?client_id=web-client`,
  the password grant, the refresh with `grant_type=refresh_token`; the
  answer names `owner_id` and `api_host`. `web-client` is Ivideon's own web
  app's client, with no secret: nothing from an app binary. Its camera list
  is `servers?op=FIND` with the bearer token.
- **go2rtc's `pkg/ivideon`** (MIT) reads `live_stream?op=GET&format=
  ws-fmp4` (fMP4 over a WebSocket) and **2mozg-oss** (Apache-2.0)
  `live_preview`, both with `access_token=public`. ivideon-php (GPL-3.0,
  facts only) passes the account's token as `access_token` on its camera
  calls; Ivideon's 2016 post on Habr names a `live` scope.
- Ivideon's API documents aren't public.

## Decision

1. **`camstead-ivideon`**: the sign-in as the web app's (the password
   goes to the token endpoint only, once; a refusal is held 30 minutes),
   every server's cameras as the account's channels, Ivideon's live
   preview as the picture, and live video (H.264, AAC sound when the camera
   sends it) from `live_stream` in `ws-fmp4` with the account's token, read
   with `camstead_cloudkeys::fmp4` and paced in real time. One stream per
   camera for main and sub, opened only while watched, closed 10 s after.
   No events (no source shows them; the server list is the presence), PTZ,
   talk or siren.
2. **Kept**: only the refresh token, the owner id, the API's host and the
   hub's device id (`iv1.`, the camera's password, sealed in Phone only),
   the newest when Ivideon turns it over. Never the password; the access
   token in memory. The token goes only to Ivideon's own hosts.
3. **Video only once the owner says, per camera** (`cloudVideo`, ADR 0061).
4. **Not verified against Ivideon**: the account's token on `live_stream`
   (rather than `public`) is seen in no open-source client, so the live
   view is one unverified step beyond the MIT client; every reply is
   checked against the fake only. A sign-in that asks for a code answers
   `unsupported` (no permissive client shows Ivideon's second step).

## Consequences

- **Terms**: Ivideon's terms forbid automated tools ("use any automated tool …
  to use the Service"); `web-client` is Ivideon's own web client; go2rtc's
  maintainer declined an Ivideon sign-in without Ivideon's OK (issue #1130).
  Ivideon may change or block this. With partner credentials from Ivideon,
  only the client id would change.
- Ivideon cameras with RTSP or ONVIF on still work without Ivideon.
- QA: `docs/qa/2026-10-23-ivideon/ivideon_qa.sh` (the fake Ivideon, a fresh
  `qa` hub, headless Chrome).
# Ivideon: not built, the owner's cameras need a partner's keys

Date: 2026-10-23. Status: superseded by ADR 0101 (2026-10-23: an MIT
client signs in as Ivideon's own web app, `web-client`, with the owner's
email and password; Ivideon is built from that). Below, as it was decided.

## Context

Ivideon is a cloud video service (its own Oco and Cute cameras, partner
cameras with its firmware, any camera through its Ivideon Server
software). Its video is through its cloud only. Findings, from public
pages and open-source code (no Ivideon account, API call or app was used):

- **go2rtc's `ivideon` source (MIT) plays only public cameras**
  (tv.ivideon.com): it asks `openapi-alpha.ivideon.com/cameras/<id>/
  live_stream` with `access_token=public` and reads fMP4 over a WebSocket.
  Those cameras aren't the owner's.
- **The owner's own cameras need an access token**, from Ivideon's OAuth
  endpoint (`POST /auth/oauth/token`, a password grant) with **client
  credentials Ivideon issues to partners case by case** (its 2016 Open API
  post: apply to integration support; partner programmes since). No
  public client exists, and the documentation is not public.
- **The only other way borrows Ivideon's own web client** (`web-client`,
  seen in an unlicensed client, facts only), against Ivideon's terms
  (no automated use of the service). Ivideon now asks web sign-ins for a
  code by SMS or email, and no permissively licensed client shows how the
  token endpoint takes it. Reading events isn't documented either.

## Decision

1. **No Ivideon driver, preset or app flow.** The owner's cameras are
   reachable only with a partner's client credentials (keys Camstead doesn't
   have) or by impersonating Ivideon's web client through a sign-in step
   nobody documents.
2. **Ivideon stays in "Not reachable"** in `docs/cameras.md`, with this ADR's
   reason. Cameras Ivideon sells with RTSP or ONVIF on (several of its partner
   models) work through those drivers without Ivideon.
3. **What would change it:** Ivideon issuing partner credentials for its Open
   API, with documentation of its token and code; then a new ADR with Ring's
   opt-in, porting go2rtc's live stream reader (fMP4 over a WebSocket,
   `camstead_cloudkeys::fmp4`).

## Consequences

- Ivideon owners can't add their cloud cameras; nothing about Ivideon
  was sent anywhere or kept.

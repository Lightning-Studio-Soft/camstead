# Rendezvous (remote connection setup) v1

When the phone is away from home it can't reach the hub's LAN address. The
**rendezvous** is a small relay that lets the app and the hub exchange a
WebRTC offer/answer. After that, everything (API calls and video) flows over a
direct WebRTC connection (P2P via STUN, TURN as fallback). The rendezvous
carries ~30 small messages per session and **never sees video or API
content**.

**The rendezvous is not trusted.** Every message between app and hub is signed
with the keys exchanged at pairing (`Hub.publicKey`, `PairRequest.publicKey`,
Ed25519). A compromised rendezvous can drop messages but can't impersonate
either side or swap in its own DTLS fingerprints.

## Transport

- WebSocket, JSON text frames.
- **Finding it: one helper URL is enough** (ADR 0014). Clients know a
  helper's base URL (`https://api.mycamstead.com`, or a self-hosted one) and
  ask `GET <helper>/v1/helper` (no auth) →
  `{ "rendezvousUrl": "wss://…" }` (fixture
  `fixtures/signaling/helper.json`), then connect to that URL plus
  `?role=hub` or `?role=device`.
  - Hosted: the API Gateway WebSocket stage URL
    (`wss://<id>.execute-api.<region>.amazonaws.com/v1`, or
    `wss://rendezvous.<domain>` with the custom domain). Verified on AWS
    2026-10-09: the stage URL plus `?role=` works, and WebSocket APIs have
    no other paths.
  - Local / self-hosted (`camstead-cloud`, `camstead-helper`):
    `ws(s)://<host>/v1/rendezvous`, from the request's Host and
    `X-Forwarded-*` headers.
  - A helper that doesn't answer `/v1/helper` (older ones): clients fall
    back to `<helper>/v1/hub` and `/v1/device`, which local servers still
    serve.
- **Always add `?role=hub` or `?role=device`** to the URL. API Gateway
  WebSocket APIs can't route by path, so the hosted adapter reads the role
  from the query; the local server accepts both.
- On API Gateway nothing can be sent until `$connect` returns, so the
  challenge may arrive a moment late. A hub that hasn't received a
  `challenge` within 2 s sends `{ "type": "ping" }`, which makes the server
  send it (again).
- Error frames: `{ "type": "error", "code": "...", "sessionId"?: "..." }` with
  codes `hub_offline`, `hub_key_mismatch`, `bad_signature`, `bad_frame`,
  `frame_too_large`, `rate_limited`, `not_ready`, `unknown_session`,
  `session_taken`, `wrong_endpoint`, `replaced` (a newer connection for the
  same hub took over; the old one is closed).
- Every frame: `{ "type": "...", ... }`. Unknown types are ignored.
- Server limits: 64 KiB per frame, 20 frames/s per connection, idle timeout
  10 min (hubs send `ping` every 5 min; API Gateway also drops every 2 h, so
  hubs reconnect with backoff 1, 2, 5, 10, 30 s).

## Hub connection (`/v1/hub`)

1. Server → hub: `{ "type": "challenge", "nonce": "<base64url 32 bytes>" }`
2. Hub → server: `{ "type": "hello", "hubId": "<uuid>", "publicKey": "<base64url>", "signature": "<base64url Ed25519 over 'camstead-rv-hub:' + nonce>", "version": "0.1.0" }`
   - First contact registers `hubId → publicKey`. Later connections must
     present the same key for that `hubId` (else `{"type":"error","code":"hub_key_mismatch"}` and close).
3. Server → hub: `{ "type": "ready" }`
4. Hub ↔ server: `{ "type": "ping" }` / `{ "type": "pong" }`
5. Server → hub, any time after `ready`: `{ "type": "plan" }`, nothing else
   in it: the hub's owner's plan may have changed; the hub asks
   `GET /v1/homes/plan` and what follows from it (`homes.md` §9). At most 10
   a minute per hub. Hubs ignore frame types they don't know (up to 1.0.6
   this one too).

## Device connection (`/v1/device`)

No account needed. A device connects, then for each remote session:

1. Device → server: `{ "type": "connect", "hubId": "<uuid>", "sessionId": "<uuid>", "envelope": Envelope }`
   - If the hub is offline: server → device `{ "type": "error", "sessionId": "...", "code": "hub_offline" }`.
2. Server → hub: `{ "type": "connect", "sessionId": "...", "envelope": Envelope }`
3. Hub → server: `{ "type": "signal", "sessionId": "...", "envelope": Envelope }` (answer, then any later messages)
4. Server → device: `{ "type": "signal", "sessionId": "...", "envelope": Envelope }`
5. Either side may send more `signal` frames for the same session (e.g. ICE
   restart). The server routes by `sessionId` and forgets it after 2 min of
   silence or when either connection closes.

### Envelope (end-to-end signed)

```json
{
  "from": "<deviceId | hubId>",
  "seq": 1,
  "sentAt": "2026-10-04T20:15:12.345Z",
  "body": "<base64url of the UTF-8 JSON Body>",
  "signature": "<base64url Ed25519 over 'camstead-rv:' + sessionId + ':' + seq + ':' + body>"
}
```

`Body` (only the endpoints can read/verify it):
```json
{ "kind": "offer",  "sdp": "v=0…", "iceServers": [ { "urls": ["stun:stun.cloudflare.com:3478"] } ] }
{ "kind": "answer", "sdp": "v=0…" }
{ "kind": "bye",    "reason": "user" }
{ "kind": "presence", "home": false }
{ "kind": "ack" }
{ "kind": "pair", … }   (see "Pairing away from home")
{ "kind": "pairStatus", "requestId": "…" }   (see "Waiting for approval away from home")
{ "kind": "ice" }       (see "ICE through the rendezvous")
```

- The hub accepts an offer only if `from` is a paired device and the
  signature verifies with that device's public key; `sentAt` must be within
  60 s and `seq` must increase.

### Presence without a session

A phone that left or reached home (a geofence firing in the background) sends
one `connect` frame whose Body is
`{ "kind": "presence", "home": false }` and waits for the hub's `signal` with
`{ "kind": "ack" }`. No WebRTC session is opened. The hub checks the envelope
as for an offer, applies `home` as `PUT /v1/devices/current/presence` would,
and refuses a `sessionId` it has already used for presence. Use a new
`sessionId` per report. Fixture: `fixtures/signaling/presence.json`.
- The app accepts an answer only if it verifies with the pinned
  `Hub.publicKey`.

### ICE through the rendezvous (ADR 0015)

A phone away from home whose relay credentials have run out (`hub-api.md`
→ `/v1/ice`) can't reach the hub to ask for new ones over HTTPS. It asks
through the rendezvous before its offer:

1. Device → hub: a `connect` with a new `sessionId` whose Body is
   `{ "kind": "ice" }`, signed by the paired device as for an offer.
2. Hub → device: a signed `signal` whose Body is the `IceConfig`
   `GET /v1/ice` would answer, plus `"kind": "ice"`:
   ```json
   { "kind": "ice", "iceServers": [ … ], "expiresAt": "…", "relay": { "state": "ok", … } }
   ```
3. The phone keeps them and opens its session with them. No WebRTC session
   is opened for the `ice` exchange itself.

Viewers and guests may ask too. A guest outside their hours gets a signed
`{ "kind": "error", "code": "outside_hours" }`. Use a new `sessionId` per
request: the hub refuses one it has already used.

The reply is signed, not encrypted, so the rendezvous can read the TURN
credentials in it. That gives nothing away: Camstead's relay comes only with
Camstead's rendezvous, and the same cloud issued the credentials. A
self-hosted helper has no Camstead relay, and a hub's own TURN credentials
are only good for that TURN server.

### Pairing away from home (invites, ADR 0009)

A phone that got an invite link (`hub-api.md`, "Pairing") but can't reach
any of its addresses pairs through the rendezvous. The link's `k` (the
hub's public key) and `r` (its helper) make this possible.

1. **The phone prepares.** It creates its Ed25519 key and a random token
   (32 bytes, base64url, like a paired device's token). It keeps the token
   and sends only `tokenHash` = lowercase hex SHA-256 of the token string.
2. **It sends a `connect`** for the link's hub id with a new `sessionId`.
   - The envelope's `from` is `"pair"`, `seq` is 1, and it's signed with
     the new key.
   - The Body:
     ```json
     { "kind": "pair", "publicKey": "<base64url 32 bytes>", "deviceName": "Pixel 9",
       "platform": "android", "tokenHash": "<64 hex>", "proof": "<base64url>" }
     ```
   - `proof` = HMAC-SHA256 with key = SHA-256(code) (the 32 raw bytes;
     the code is the link's `c` string), over
     `'camstead-pair:' + sessionId + ':' + publicKey + ':' + tokenHash`.
3. **The hub checks it:**
   - the envelope signature, with the Body's `publicKey`;
   - `sentAt` within 60 s;
   - the proof, against every unexpired code.
   - At most 10 pairing attempts a minute per hub.
4. **The hub uses up the code.** It adds the device with the code's role,
   scope and guest access, and with the given token hash. Then it answers
   with a hub-signed `signal`:
   ```json
   { "kind": "paired", "deviceId": "0192…", "role": "viewer", "hub": { …Hub… } }
   { "kind": "error", "code": "pairing_code_invalid" }
   { "kind": "error", "code": "rate_limited" }
   ```
   A request that isn't well formed, signed and fresh gets no answer.
5. **The phone checks the answer** with `k`. It keeps its token, the link's
   certificate fingerprint and the hub, then opens a normal remote session
   as the new device.

**Why the rendezvous learns nothing:**
- It never sees the code or the token.
- A proof is bound to one device key and one session, so the rendezvous
  can't replay it for its own key.
- It can't forge the hub's answer.

Fixture: `fixtures/signaling/pair.json` (a fixed key, code, token and
session; Rust and Dart both check the proof and the signature).

### Waiting for approval away from home (ADR 0107)

With a console code (the hub's own QR, not an invite) on a hub that has
an owner, an owner or admin must let the phone in (`hub-api.md` →
Access requests).

1. **The phone asks:** the `pair` Body above, plus `"requests": 1` (the
   proof doesn't cover it; the envelope's signature does).
   - An older app (no `requests`) gets a signed
     `{ "kind": "error", "code": "approval_needed" }`.
   - Otherwise the hub keeps a request with the Body's `publicKey` and
     `tokenHash`, and answers with a hub-signed:
     ```json
     { "kind": "requested", "requestId": "0192…", "expiresAt": "…", "hub": { …Hub… } }
     ```
     or `{ "kind": "error", "code": "rate_limited" }` (5 pending) or
     `pairing_code_invalid` (the code started its 5).
2. **It asks where the request stands:** a `connect` with a new
   `sessionId`, `from: "pair"`, `seq` 1, signed with the same key it asked
   with:
   ```json
   { "kind": "pairStatus", "requestId": "0192…" }
   ```
   - The hub checks the signature with the request's key, `sentAt` within
     60 s, and refuses a `sessionId` it has used.
   - It answers `GET /v1/pair/requests/{id}`'s body plus
     `"kind": "pairStatus"`, signed:
     ```json
     { "kind": "pairStatus", "state": "approved", "role": "viewer", "deviceId": "0192…" }
     ```
   - An unknown request gets no answer (it may have been forgotten a day
     after it closed): the phone times out and, once past `expiresAt`,
     treats it as expired.
   - The app asks every 10 s while its pair screen is open, then once a
     minute.
3. **Approved:** the token the phone made is its device token, its key
   the device's key: it opens normal remote sessions.

The rendezvous sees the state and role (signed, not sealed), as it sees a
`paired` answer's; it can't forge or replay them for another key. A
request asked away from home can't be cancelled at the hub (no `DELETE`
travels here): the phone forgets it and it expires.

Fixture: `fixtures/signaling/pair_status.json` (`pair.json`'s seeds: the
`pairStatus` envelope, the hub's signed answer, each state, `requested`;
checked from Rust and Dart).

## The WebRTC session

- Data channel `api` (ordered, reliable): carries hub API requests as JSON
  frames: `{ "id": 1, "method": "GET", "path": "/v1/cameras", "body": null }`
  → `{ "id": 1, "status": 200, "body": {...} }`. Auth is implicit (the
  session is bound to the device that signed the offer).
- Live video: the app sends `POST /v1/cameras/{id}/live` over the data
  channel with an offer for a **second** peer connection (same as on the LAN),
  or renegotiates the first. v1 uses a second peer connection for simplicity.
  While its link to the hub is down and the home network hasn't answered in
  the last 10 s (a ring tapped away from home, 2026-12-17), the app gathers
  the offer with STUN and TURN and sends it on the LAN and, the moment this
  session is up, over the channel too; it keeps the first answer. A session
  the LAN answers after the channel's is ended at once with
  `DELETE /v1/live/{session}` there, so the hub keeps one.
- ICE servers: STUN always; TURN credentials come from the cloud account
  (`GET /v1/turn` on the cloud API, signed-in users) or the user's own TURN.

## API over the data channel (`api`)

Text frames, JSON. Request:
```json
{ "id": 7, "method": "GET", "path": "/v1/cameras?x=1", "body": { … } | null }
```
An optional `"range": "bytes=0-33554431"` (2026-10-17) is the request's
`Range` header: a video larger than the 64 MiB bound below (a long manual
recording, an export) is fetched in parts, each answered `206` with that
part of the body. Older hubs ignore it and answer the whole body.
Response, split into parts so no frame exceeds ~48 KiB:
```json
{ "id": 7, "status": 200, "contentType": "application/json", "part": 0, "parts": 1, "data": "<standard base64 of this part's body bytes>" }
```
The client concatenates the decoded `data` of parts `0..parts-1`. Status and
body are exactly what the same request over HTTPS would return (errors use
the `{"error":{…}}` body). Requests are authenticated as the device that
signed the session's offer; there is no `Authorization` header.

`GET /v1/ws` on the channel returns 200 `{}` and subscribes to live updates:
`{ "ws": { "type": "clipDeleted", "clipId": "…" } }` (the same messages
as the HTTPS WebSocket). Updates can interleave with response parts. Parts
for an individual response arrive in ascending order over the reliable,
ordered channel; metadata must agree across them.

The v1 hub buffers responses up to 64 MiB. A body read failure or larger
response returns 502 `remote_body_unavailable`, never an empty 200. The app
bounds total buffered responses at 64 MiB and in-flight requests at 64;
further requests wait in order for a slot (requests other than GET ahead of
queued GETs), up to 256 waiting, the wait counting in their deadline: a
burst is never refused as rate limited (2026-12-17). Request deadlines are
15 s (90 s for clips), and session setup has 15 s.
It closes signaling after the authenticated data channel opens, so subsequent
API/video traffic continues even if the rendezvous goes away. Reconnection
uses a fresh session id and re-subscribes to updates.

`fixtures/signaling/session.json` is a synthetic Ed25519 and multipart
response vector asserted by both the hub and the app.

# Relay v1: TURN credentials and the free allowance (ADR 0015)

About 1 in 5 phones are on networks that block direct (P2P) video. They
need a TURN relay, and relayed bytes cost money. Camstead cloud hands out
Cloudflare TURN credentials to hubs on behalf of their paired phones, and
meters each home:

- **Free homes get 1 GB of relay a month** (1,000,000,000 bytes, counted
  per hub, reset on the 1st at 00:00 UTC). A hub linked to an account
  gets that account's paid relay: its plan and Extra relay a month, then
  its top-ups (`purchases.md` → Relay allowance of a linked hub).
- **At 80 %** the state is `warning`.
- **Past the allowance** (`limited`), live video and video downloads over
  the relay wait until the 1st. Controls, events, snapshots and alerts keep
  working within a **100 MB control budget**; past that, no more relay
  credentials.
- **A monthly budget guard** pauses free relay for every free home
  (`paused`) when the month's spend passes a budget set in SSM.

The relay is only part of Camstead cloud. A self-hosted helper answers
`404`, and hubs then use their own TURN server (`--turn`, `hub-api.md`
→ `/v1/ice`).

## `POST /v1/relay/ice` (cloud API, hub-signed)

Signed like the push relay (`push.md`): `X-Camstead-Hub`,
`X-Camstead-Timestamp` (±300 s) and `X-Camstead-Signature`, an Ed25519
signature over `'camstead-push:' + timestamp + ':' + sha256(body) hex`
with the key the hub registered through the rendezvous.

The hub asks only for a paired device it has authenticated (an HTTPS token
or a signed rendezvous envelope), so credentials only go to sessions the
hub accepts.

Request `RelayIceRequest`:
```json
{ "deviceId": "0192…" }
```

Response `200 IceConfig` (the same shape as the hub's `GET /v1/ice`):
```json
{
  "iceServers": [
    { "urls": ["stun:stun.cloudflare.com:3478"] },
    { "urls": ["turn:turn.cloudflare.com:3478?transport=udp", "turn:turn.cloudflare.com:3478?transport=tcp",
               "turns:turn.cloudflare.com:5349?transport=tcp"],
      "username": "…", "credential": "…" }
  ],
  "expiresAt": "2026-10-10T12:00:00.000Z",
  "relay": { "state": "ok", "usedBytes": 320000000, "limitBytes": 1000000000,
             "resetsAt": "2026-11-01T00:00:00.000Z" }
}
```

- **Credentials:**
  - TURN credentials last 6 h with free relay and 24 h with paid relay
    (`expiresAt` says so), and are tagged with the hub (Cloudflare
    `customIdentifier`: the hub id without its dashes, 32 characters), so
    usage is counted per home.
  - There are no TURN servers when the state is `paused`, `unavailable`,
    or `limited` with the control budget spent. STUN is always there.
    Without TURN servers, `expiresAt` is the earlier of that lifetime and
    `resetsAt`.
  - Free relay is only handed out while it's metered: when no pass has read
    usage for 2 hours, free homes are `paused` until one does. Paid relay
    isn't.
- **`relay` (`RelayStatus`):**
  - `state`: `ok`, `warning` (80 % used), `limited`, `paused`, or
    `unavailable` (no TURN provider is set up).
  - `usedBytes`, `limitBytes` and `resetsAt` are absent when
    `unavailable`.
  - `usedBytes` lags by a few minutes: the cloud reads Cloudflare's
    analytics every 2 minutes. `limitBytes` is read live: a purchase
    counts from the next request (with top-ups: the monthly amount, what
    the month charged to them, and what's left).
  - The hub keeps a status for 5 minutes, and one that blocks video
    (`limited`, `paused`) for 60 s, so a purchase brings video back
    within a minute.
- **Errors:**
  - `401 bad_signature` (an unknown hub, a stale timestamp or a bad
    signature);
  - `429 rate_limited`: more than 120 requests an hour per hub. With free
    relay also: more than 40 credentials an hour per hub; a hub new to the
    relay (none this month or last) once its source address brought 6 such
    hubs this hour or 20 today, or everyone together 300 this hour. Every
    hub treats it as any failure: it keeps what it has and asks again after
    a minute;
  - `502 provider_error` (the TURN provider failed; ask again later).

## Metering (cloud side)

- **Every 2 minutes:**
  - The cloud reads what the whole account relayed since the 1st in one
    request: Cloudflare's `egressBytes` in total, and per
    `customIdentifier`. However many hubs there are, each one's usage is
    read on every pass. Hubs past 500 MB are also read alone (at most 90 a
    pass), because the account read is sampled.
  - If that request fails, hubs are read one by one, longest unread first.
  - When a hub passes its allowance plus the control budget, the cloud
    revokes the hub's unexpired credentials.
  - When the month's estimated spend passes the budget, it revokes every
    free hub's credentials and sets `paused`. The estimate is
    `max(0, all relayed GB − 1,000 free) × $0.05`, from the account's own
    total, so it counts everything relayed, whoever it was for.
  - What can still be relayed past a limit is what fits between two passes:
    about 3 minutes with the analytics' delay (30 s) and the pass itself.
    For each 1 Gbps relayed, that's 22 GB.
- **SSM:**
  - `/camstead/<env>/cloudflare/turn`: `{"accountId", "keyId", "keyToken", "analyticsToken"}`;
  - `/camstead/<env>/relay/budget_usd`: a number, `50` when absent.
- **Without the Cloudflare parameter,** the state is `unavailable`. Local
  servers hand out coturn credentials when `RELAY_COTURN_URLS` and
  `RELAY_COTURN_SECRET` are set (else `unavailable`), and QA fakes usage
  with `RELAY_USAGE_FILE` (Camstead cloud's local server).

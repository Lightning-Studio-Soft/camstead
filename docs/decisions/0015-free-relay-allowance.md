# Free relay allowance

## Context

Direct (P2P) video fails on about 1 in 5 networks, mostly mobile carriers with
strict NAT. Those phones need a TURN relay, and relayed bytes cost us money.
Camstead cloud is the default for remote access (ADR 0014). Decided
2026-10-09: free users get an allowance, and more is sold (ADR 0016).

Reolink's app relays for free with no published cap, but a moderator says
relayed streams start in Fluent (low quality); Clear can be picked
([forum](https://community.reolink.com/post/24934)).

Prices, checked 2026-10-09 ([pricing](https://developers.cloudflare.com/realtime/pricing/),
[TURN FAQ](https://developers.cloudflare.com/realtime/turn/faq/)):
- Cloudflare Realtime TURN charges $0.05/GB for bytes sent to a TURN
  client; bytes sent in are free.
- The first 1,000 GB a month is free.
- Credentials can last up to 48 h and can be revoked.
- A `customIdentifier` per credential lets the analytics sum the bytes
  sent per tag.

## Decision

1. **Free homes get 1 GB of relay a month**, counted per hub and reset on the 1st (UTC).
   - That's 2–4 h at Standard or 20–45 min at HD.
   - That's about 130–270 one-minute looks after an alert.
2. **Free relay starts at Standard, like Reolink's Fluent.** HD is allowed
   and uses the same 1 GB faster; the quality menu says so. P2P video costs
   us nothing, so it has no limit at any quality.
3. **Paid plans add relay** (ADR 0016): Plus includes 20 GB, Extra relay
   adds 25–100 GB a month, and top-ups add 10 GB that never expire.
4. **Metering:**
   - The cloud asks Cloudflare for credentials tagged with the hub's id,
     only for a session the hub accepted.
   - The cloud reads each hub's usage from Cloudflare's analytics at least
     every 2 minutes. The app warns at 80%.
5. **At the limit:**
   - Live video over the relay pauses until the 1st, or until more is
     bought. The app says "Relay limit reached" with "Get more" (rule 1:
     no endless spinner).
   - Alerts (they don't use the relay), events, snapshots and controls keep
     working. The hub refuses relayed live video once the cloud says the
     home is over its limit.
   - The cloud keeps a 100 MB control budget per home a month and revokes
     credentials past it, so a modified hub can't stream for free.
   - At home, nothing changes.
6. **A monthly budget guard:** if free relay passes a budget set in SSM, free
   relay pauses for everyone until the 1st. Paid
   relay isn't affected.
7. **Your own TURN stays free and unlimited** (ADR 0008).

## Consequences

- The allowance is small enough that subscriptions (ADR 0016) pay for the
  relay free homes use, even if every relayed home reaches its limit.
- **Built in phase 2f.** It needs a Cloudflare account and TURN key. The quota
  logic takes allowances per home and per account, so phase 4a only adds the
  paid ones.

## As built (phase 2f, 2026-10-09)

- **Contract:** `contracts/relay.md`. The hub asks `POST /v1/relay/ice`
  (signed like push) for each paired device it accepted. Phones away from
  home ask the hub through the rendezvous (`signaling.md` → ICE through the
  rendezvous), so they never talk to the metering side.
- **A hub with its own TURN** (`--turn`) never asks Camstead's relay.
- **The hub knows a session is relayed** when its DTLS goes to one of the
  phone's `typ relay` candidates. Through a relayed tunnel, live video and
  video downloads answer `409 relay_limit` while the cloud says the home
  blocks video. The hub trusts that answer for 5 minutes (60 s since
  phase 4a, so a purchase lifts it within a minute; ADR 0027).
- **Live sessions already open aren't cut** at the limit; the next one
  is refused. Revoking credentials past the control budget ends them.
- **`paused` wins over `limited`** when both apply, so a paused month
  doesn't show a usage number the home can't fix.
- **The cloud answers `502 provider_error`** when Cloudflare fails; the hub
  then offers STUN only and asks again later.
- **"Get more" waits for phase 4a.** Until then the app says when live
  video resumes. (Phase 4a, ADR 0027: "Get more" sells top-ups, Extra
  relay and Plus.)

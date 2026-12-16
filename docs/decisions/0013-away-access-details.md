# Away access without our cloud: how it works

## Context

ADR 0008 chose two routes for remote use without Camstead's paid cloud: the
owner's VPN and self-hosted helpers. Building phase 2b raised questions it
didn't answer:
- how the app tells a VPN from home;
- where TURN credentials come from without accounts;
- how alerts reach the official app when Google and our relay are out;
- how the self-host build relates to our hosted cloud.

## Decision

1. **The hub says how to reach it.** `GET /v1/hub` carries `lanAddresses`,
   `vpnAddresses` and `helperUrl`; pairing links add VPN addresses as `x=`.
   VPN addresses are found automatically:
   - interfaces named `tailscale*`, `wg*` and `zt*`;
   - Tailscale's 100.64.0.0/10 range on any interface;
   - `--advertise` (MagicDNS names, the Tailscale add-on).

   The hub re-reads its interfaces every 30 s, and the app keeps whatever
   the hub last reported.
2. **Home network, then VPN, then helper.**
   - The app probes LAN and VPN addresses together, but a VPN answer waits
     1 s for the LAN, so a phone at home with Tailscale on is "home".
   - Only when no address answers does it use the helper's rendezvous.
   - The helper is the one the hub names, else the build's default.
   - For presence, a VPN counts as away.
3. **TURN credentials come from the hub.** `GET /v1/ice` returns STUN, plus
   coturn REST credentials when the owner runs one (`--turn`,
   `--turn-secret`): username `<expiry>:<deviceId>`, HMAC-SHA1 key. The
   phone caches them in secure storage while it reaches the hub, because the
   relay may be the only way to reach it later. They last 7 days.
4. **Alerts without Google: UnifiedPush, straight from the hub.**
   - When a distributor app (ntfy…) is installed, the app registers with it
     and gives the hub the endpoint and its RFC 8291 keys.
   - The hub POSTs Web Push there itself: no relay, no helper needed.
   - Endpoints must be https, or http on a private network.
   - FCM stays the fallback through a helper's relay. A self-hoster's own
     Firebase project only works with their own build of the app; the same
     goes for iOS, where there is no self-hosted path for the store app.
5. **One protocol, two deployments.** `cloud/selfhost` (`camstead-helper`)
   runs the same rendezvous and relay crates in one process:
   - hub keys in a JSON file, rate limits and replay answers in memory;
   - no accounts and no AWS;
   - Docker Compose adds Caddy (HTTPS) and coturn.

   Our hosted cloud stays on Lambda + API Gateway WebSocket + DynamoDB,
   which is cheapest at scale; the in-memory backends exist only in the
   self-host binary.

## Consequences

- A removed phone keeps working TURN credentials for up to 7 days. It can
  relay traffic but never reach the hub, whose envelopes it can no longer
  sign.
- The hub POSTs to a URL a paired phone gave it, which is why public plain
  http is refused.
- UnifiedPush needs a distributor the user installs and opens once. The app
  never asks for one, so this is a self-hoster's choice.
- Nothing here asks anyone to forward a router port. The helper is
  reachable because it runs on a server, or through the owner's tunnel.

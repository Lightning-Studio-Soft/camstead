# Run your own Camstead helper

Your hub works at home with no internet. To use the app away from home
without Camstead's cloud, pick one of these
([ADR 0008](../../docs/decisions/0008-self-hosted-remote-access.md),
[ADR 0013](../../docs/decisions/0013-away-access-details.md)):

| Route | You run | Works for |
|---|---|---|
| **Your VPN** | Tailscale or WireGuard on the hub and the phone | Live video, controls, Home/Away. Alerts too with UnifiedPush (below) |
| **Your helper** | This folder on a small server | Live video, controls, Home/Away and alerts, without a VPN app on the phone |

Never forward a port on your home router: the hub only connects *out*.

```
 hub (at home) ──wss:// Ed25519-signed SDP──▶ camstead-helper ◀──wss://── app (away)
       │                                      (blind to video & passwords)      │
       └────────── WebRTC DTLS-SRTP (direct P2P, or via your coturn) ──────────┘
```

## Route 1: your VPN

1. Put Tailscale (or WireGuard) on the hub machine and on your phone.
2. Restart the hub. It finds `tailscale0`, `wg0` and `zt*` interfaces and
   Tailscale's `100.x` addresses by itself. Otherwise (the Home Assistant
   Tailscale add-on, a MagicDNS name) pass them with
   `--advertise hub.tail1234.ts.net` (`CAMSTEAD_ADVERTISE`, add-on option
   `advertise`).
3. Pair, or open the app once at home. Away, with the VPN on, Settings → Hub
   says "Connected via · Your VPN".

## Route 2: your helper

`camstead-helper` is the rendezvous (it introduces phone and hub and never
sees video) plus the push relay. `docker-compose.yml` runs it behind Caddy
(automatic Let's Encrypt HTTPS) next to `coturn` (relays encrypted DTLS-SRTP
media when symmetric NAT blocks a direct peer-to-peer connection). Nothing
here needs an account or a cloud provider.

### On a VPS (recommended)

Any small Linux server with a public IP will do (1 vCPU, 512 MB RAM).

1. Clone the repository onto the server (the helper image builds from the
   repository root so it can compile the shared hub alert crates):

   ```bash
   git clone https://github.com/Lightning-Studio-Soft/camstead.git
   cd camstead/cloud/selfhost
   ```

2. Point a DNS name (`helper.example.net`) at the server's IP.
3. Open ports `80/tcp`, `443/tcp`, `3478/tcp`, `3478/udp` and
   `49160–49200/udp` on the server's firewall.
4. Copy `helper.env.example` to `.env` in this folder and fill in
   `HELPER_DOMAIN`, `PUBLIC_IP`, and a random `TURN_SECRET` (`openssl rand -hex 32`).
5. Run `docker compose up -d`, then check that
   `https://helper.example.net/health` answers `"ok": true`.
6. In the app, as the hub's owner: Settings → Hub → Away from home →
   **Your own helper**, then enter `https://helper.example.net`. The step
   right after pairing a new hub offers the same choice. Other phones learn
   the helper from the hub, so nothing is typed on them.
7. For TURN fallback, give the hub your `coturn` address and secret:

   ```bash
   camstead-hub --turn helper.example.net:3478 --turn-secret "$TURN_SECRET" \
     --stun helper.example.net:3478 run
   ```

   (`CAMSTEAD_TURN`, `CAMSTEAD_TURN_SECRET` and `CAMSTEAD_STUN` for a hub
   that runs as a [service](../../hub/README.md#raspberry-pi-and-linux), or the Home
   Assistant add-on options `turn_url` and `turn_secret`.) Your own TURN has
   no bandwidth cap: Camstead cloud's metered relay (`POST /v1/relay/ice`)
   isn't in the helper, which answers `404` for it. To force the helper from
   the hub instead of the app, pass `--cloud-url https://helper.example.net`
   (`CAMSTEAD_CLOUD_URL`, add-on option `cloud_url`).

### On a machine at home

Run the helper on the hub's machine or a Raspberry Pi, then reach it through
a tunnel you control, such as Cloudflare Tunnel or Tailscale Funnel,
pointed at port 8787. Don't use a router port forward. A tunnel carries
HTTP and WebSockets only, so leave TURN out: most networks connect directly
with STUN. Without Docker, run
`cargo build --release -p camstead-selfhost` (from `cloud/`) and then
`DATA_DIR=/var/lib/camstead-helper target/release/camstead-helper`.

### On a Raspberry Pi

Pi 3B or newer, 64-bit OS. `docker compose up -d` builds the image for
`arm64` (allow 20–30 min on a Pi 4 the first time). The helper uses a few
MB of memory; `coturn`'s use depends on how much video it relays.

## Alerts

- **Android, no Google:** install a UnifiedPush distributor, such as
  [ntfy](https://ntfy.sh/), on the phone and open it once. Camstead then
  receives alerts through it. The hub sends them straight to the
  distributor's server, `ntfy.sh` or your own `ntfy serve`, with or without
  this helper. Alerts are end-to-end encrypted; the distributor sees
  nothing.
- **FCM through this helper:** only with your own build of the app and your
  own Firebase project: set `FCM_SERVICE_ACCOUNT_FILE`. Store builds use
  Camstead's Firebase project, which a self-hosted helper can't send to.
- **iOS:** there's no self-hosted push path for the App Store app: Apple only
  lets the app's publisher send APNs notifications. Use your own Xcode build,
  or Camstead's cloud for alerts.

## What it keeps

| What | Where |
|---|---|
| Hub public keys, first come first served (a hub id can't be taken over after) | `/data/hub-keys.json` (the `helper-data` volume) |
| Rate limits, answers to repeated pushes | Memory |

Back up `hub-keys.json`. If it's lost, hubs register again on their next
connection.

## Checks

`cd cloud && make check` runs the helper's test suite (`selfhost/tests/helper.rs`)
and verifies that `camstead-helper` has zero AWS SDK dependencies.

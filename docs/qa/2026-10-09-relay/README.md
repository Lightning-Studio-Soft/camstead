# Free relay allowance (phase 2f, ADR 0015)

Android emulator, API 36 x86_64 (`camstead_api36`, `emulator-5556`), debug
build from `tool/capture_shots.sh`, default theme (Lagoon, light). Frames
are device screenshots taken when the test prints `CAMSTEAD_SHOT`. The
camera is an ffmpeg test pattern (no real home).

## How it ran (`relay_qa.sh`, `app/integration_test/relay_test.dart`)

- **The cloud** was the local server (`camstead-cloud` with DynamoDB
  Local), with **coturn as its TURN provider** (`RELAY_COTURN_URLS`,
  `RELAY_COTURN_SECRET`). A usage file stood in for Cloudflare's analytics
  (`RELAY_USAGE_FILE`).
- **A fresh hub** used that server as its helper (`--cloud-url`) and
  re-read the relay status every 5 s (`CAMSTEAD_RELAY_STATUS_SECS=5`; the
  default is 300).
- **The script was the owner.** It added the camera and invited the phone as
  a member.
- **"A network that blocks P2P":** the hub's API port (TCP) and media port
  (UDP) were rejected inside the emulator, so only the rendezvous and coturn
  remained.
- **"Past 1 GB":** the script wrote 1.05 GB for the hub into the usage file
  and ran a metering pass (`POST /_local/relay/poll`).

```
cd app && MEDIAMTX=<mediamtx> TURNSERVER=<turnserver> nix develop .. -c \
  ../docs/qa/2026-10-09-relay/relay_qa.sh emulator-5556 <out>
```

## Results (2026-10-09)

| Check | Result |
|---|---|
| Away, P2P blocked: online through the helper | 21.6 s (the blocked LAN socket times out first, as in earlier QA); relay `ok` |
| Live video through the relay | first frame in **6.8 s**; the hub logged `remote session path relayed=true` |
| Past the free allowance | "Relay limit reached" / "Live video resumes Nov 1" in 5.3 s, no spinner; the hub logged `relayed video refused: relay limit` |
| Controls at the limit | Home/Away switched from away |
| Back home, still limited | live video plays (the hub logged `relayed=false`: direct again) |

| # | Screen | File |
|---|---|---|
| 1 | Live video through the relay, P2P blocked | `01_live_through_relay.png` |
| 2 | Past the allowance: the limit message | `02_relay_limit.png` |
| 3 | Back home: live video while the relay is limited | `03_home_while_limited.png` |

Settings → Hub's "Relay this month" row and the 2× text layouts are in the
golden tests (`app/test/goldens/relay_golden_test.dart`).

## Not checked here

- **Real Cloudflare.** It needs the owner's TURN key (`OWNER_TASKS.md`,
  Cloud 5). Two details to confirm then:
  - that `customIdentifier` on `generate-ice-servers` shows up in the
    analytics;
  - that the GraphQL month query works (`cloud/agent-notes/services.md`
    "Relay ICE and metering").
- **A phone on a real carrier network** that blocks P2P.
- **The 80 % warning and the HD note on a device.** Unit tests cover them.

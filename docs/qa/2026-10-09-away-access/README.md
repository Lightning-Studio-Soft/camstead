# Away access without Camstead's cloud — 2026-10-09

Phase 2b (ADR 0008, ADR 0013). Device: `emulator-5556`, `camstead_api36`
(Android 16, `google_apis` x86_64, rooted for iptables). Build: Camstead
0.1.0+1 debug, Flutter 3.47.5. Theme: Lagoon (default light). Hub: this tree,
debug, on the dev machine (192.0.2.10) with the test E1 Pro. No
Camstead or AWS server took part.

| # | Screen | File |
|---|---|---|
| 01 | Settings → Hub, reached over the "VPN" | `01_hub_vpn.png` |
| 02 | Settings → Hub, reached through the self-hosted helper | `02_hub_helper.png` |
| 03 | An alert through UnifiedPush (ntfy), synthetic event | `03_unifiedpush_alert.png` |

Live frames of the test camera were never captured. The phones in the
list are the dev hub's earlier test devices.

## 1. VPN, then your own helper (`away_qa.sh`)

```bash
cd app && TURNSERVER=<coturn>/bin/turnserver REQUIRE_VIDEO=1 \
  nix develop .. -c ../docs/qa/2026-10-09-away-access/away_qa.sh emulator-5556 ../hub/.data <out>
# a hub that has an owner (../hub/.data): add TOKEN=<an owner's or admin's device token>
# (the app pairs with a member link; a console code pairs only the first device)
```

The script runs three things on this machine: `camstead-helper` (:8790),
coturn 4.17.2 (nixpkgs, :3478, a random secret per run) and the hub. The hub
gets `--cloud-url http://<host>:8790 --advertise 10.0.2.2:8443 --turn …`.
`10.0.2.2` is how an emulator reaches its host, so it stands in for a
Tailscale address. Inside the emulator, iptables:

1. Rejects the hub's LAN API port. The app pairs and connects only through
   the "VPN" address. It learns the helper and fetches TURN credentials.
2. At `CAMSTEAD_STEP block_vpn`, also rejects the VPN address and drops UDP
   to the hub's video port. The app must reconnect through the helper the hub
   named (the build has none built in), and video can only flow through TURN.

The app has no test switches; `integration_test/away_access_test.dart`
drives the real app. Captured (`results.txt`):

```text
paired over the VPN in 2023 ms
vpn: 10.0.2.2:8443, helper 192.0.2.10, TURN 1 server(s)
cameras: Living Room online
vpn live: first frame in 1186 ms
helper: online in 5235 ms through 192.0.2.10:8790
helper live (TURN): first frame in 4744 ms
00:43 +1: All tests passed!
coturn: 8 allocations, 8 permissions, 6 channel binds
usage: realm=<camstead.test>, username=<1792154391:device>, rp=314, rb=122836, sp=69, sb=4047
```

coturn accepted the credentials the hub issued: username `<expiry>:<deviceId>`,
7 days. One allocation carried the live video, 122,836 bytes in 314 packets,
with direct UDP blocked. In this emulation, live video over the "VPN" went to
the hub's LAN candidate: an emulator can't host a real VPN interface.

## 2. Alerts with no Google and no Camstead server (`unifiedpush_qa.sh`)

Setup, once:
- Install ntfy-android 1.25.2 (F-Droid build, from its GitHub release) on the
  emulator.
- Set its default server to `http://<host>:2586` (its `DefaultBaseURL`
  preference, or Settings → Default server).
- Run ntfy 2.28.0 (nixpkgs `ntfy-sh`) on this machine.

```bash
cd app && NTFY=<ntfy-sh>/bin/ntfy nix develop .. -c ../docs/qa/2026-10-09-away-access/unifiedpush_qa.sh emulator-5556
```

An isolated QA hub (no camera, no helper) sends synthetic events with
`push_probe`. Captured:

```text
CAMSTEAD_RESULT registered through UnifiedPush in 1161 ms
CAMSTEAD_RESULT foreground alert shown 173 ms after UP_READY
00:04 +1: All tests passed!
09:07:42 app process gone; 0 Camstead notification(s) showing; sending another alert
09:07:44 OK: alert shown with the app closed after 2 s (process restarted: yes)
NotificationRecord(pkg=app.camstead … channel=camera_events … vis=PRIVATE)
```

ntfy relayed a 731-byte message it could not read (RFC 8291). The app
decrypted it twice, Web Push and then our X25519 layer, and showed "Person ·
Test camera".

## Found on the way

- **ntfy must have been opened once.** A force-stopped or never-opened
  distributor can't receive the registration broadcast, so the app never
  gets an endpoint (`pm` shows `stopped=true`). The script opens it.
- **`flutter test` writes the test build to `app-debug.apk`.** The closed-app
  check needs the real app, whose entry point handles `--unifiedpush-bg`, so
  the script copies it aside before the test.
- **The UnifiedPush connector pulls in Tink for the JVM**, which clashed with
  `tink-android` from flutter_secure_storage (duplicate classes). The app
  excludes the JVM copy (`android/app/build.gradle.kts`).
- **The RFC 8291 example says `Content-Length: 145`; the body is 144
  bytes** (86 header + 41 text + 1 delimiter + 16 tag). The hub test checks
  the bytes.

## Automated checks

- `cd hub && make check`: 149 passed, 2 ignored (opt-in S3); fmt and clippy
  clean.
- `cd cloud && make check`: 59 passed; fmt and clippy clean.
- `cd app && make check`: 372 passed.
- Docker isn't available in this sandbox (no cgroups). The helper image and
  compose file are built and started by `.github/workflows/images.yml`.

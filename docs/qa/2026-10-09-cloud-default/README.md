# Camstead cloud by default — 2026-10-09

Phase 2e (ADR 0014). Device: `emulator-5556`, `camstead_api36` (Android 16,
`google_apis` x86_64, rooted for iptables). Build: Camstead 0.1.0+1 debug,
Flutter 3.47.5. Theme: Lagoon (default light). Cloud: the deployed
`camstead-cloud-dev` stack on AWS, standing in for mycamstead.com until that
domain was registered. Camera: an ffmpeg test pattern served by mediamtx (no
real home).

| # | Screen | File |
|---|---|---|
| 01 | First setup after pairing a fresh hub: "Away from home", Camstead cloud preselected | `01_setup.png` |
| 02 | Settings → Hub: "Away from home · Camstead cloud" | `02_hub.png` |
| 03 | Live video with the hub's API blocked: through the cloud | `03_live_away.png` |

## Run

```bash
cd app && CLOUD_URL=https://<HttpApi>.execute-api.us-east-1.amazonaws.com \
  MEDIAMTX=<mediamtx> nix develop .. -c ../docs/qa/2026-10-09-cloud-default/cloud_qa.sh emulator-5556 <out>
```

The script starts a fresh hub with
`--hosted-cloud-url <dev ApiUrl>`, which is what "Camstead cloud" points to
until mycamstead.com exists. The hub has no `--cloud-url`, so it stays home
only until its owner chooses. The script also starts an RTSP test camera.
`integration_test/cloud_default_test.dart` drives the real app:
1. Pair as owner and take the "Away from home" step (Continue with the
   preselected Camstead cloud).
2. Add the test camera.
3. At `CAMSTEAD_STEP block_lan`, iptables in the emulator rejects the hub's
   API port, and the app has to reconnect and play video through the cloud.

## Captured

```text
hub online through Camstead cloud 1207 ms after Continue (<HttpApi>.execute-api.us-east-1.amazonaws.com)
phone online through Camstead cloud in 19411 ms (<HttpApi>.execute-api.us-east-1.amazonaws.com)
live from away: first frame in 4699 ms
00:52 +1: All tests passed!
away access: camstead (https://<HttpApi>.execute-api.us-east-1.amazonaws.com)
```

- **Discovery worked on AWS.** The hub asked the deployed `GET /v1/helper` for
  its rendezvous (`wss://…execute-api…/v1`, the WebSocket API's own
  endpoint) and connected with `?role=hub` 1.2 s after the owner's choice.
  The phone did the same with `?role=device`.
- **The 19 s are the emulation.** iptables only drops new packets, so the
  phone's idle LAN socket stays "open" until its next keep-alive notices.
  A phone that leaves Wi-Fi loses the socket at once; phase 2b measured a
  5 s reconnect to a helper. The live video itself started 4.7 s after the
  tap.
- In this emulation the video took the direct path (the emulator could still
  reach the hub's UDP port). The hosted cloud has no TURN yet: an owner
  decision (ADR 0014).

## Cloud checks against the deployed stack

`cd cloud && make e2e ENV=dev AWS_PROFILE=<profile>`: 11 passed, run against
the deployed stack.

| Suite | Passed | Notes |
|---|---|---|
| Auth | 5 | Guest, email code, link/merge, refresh rotation, account deletion |
| Relay | 3 | Through real FCM; a made-up token answers `invalid_token`, which proves the Firebase credentials work |
| Rendezvous | 3 | API Gateway WebSocket; hub key mismatch refused |

## Found on the way

- **The arm64 Lambdas didn't link with zig** (cargo-lambda's default). With
  Rust 1.98, zig 0.14–0.16 failed on aws-lc-sys objects
  (`ld.lld: undefined symbol:` with empty names). They're now static musl
  binaries built with nixpkgs' aarch64 cross gcc (`flake.nix`,
  `cloud/Makefile build`).
- **That cross gcc must not be in the shell's packages:** its setup hook
  makes it the default `CC` and breaks host builds. The flake points to it
  by path, for the musl target only.
- **The notification prompt covered QA screens** when a UnifiedPush
  distributor was installed. `tool/capture_shots.sh` now grants
  POST_NOTIFICATIONS with the camera permission.

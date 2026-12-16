# Shared cameras and app lock (phase 2c, ADR 0009)

Android emulator, API 36 x86_64 (`camstead_api36`, `emulator-5556`), debug
build from `tool/capture_shots.sh`, default theme (Lagoon, light). Frames
are device screenshots taken when the integration tests print
`CAMSTEAD_SHOT`. The cameras are ffmpeg test patterns served by mediamtx;
the lock journey runs in demo mode. No real home appears.

## How it ran

- **Sharing** (`sharing_qa.sh`, `app/integration_test/sharing_test.dart`):
  - a fresh hub (home only, `--no-cloud`) with two RTSP cameras, Front and
    Garage;
  - the script is the owner over the hub API: it pairs with the console
    code, groups Front as "Outside", and makes a one-time invite for a
    **viewer** of that group;
  - the app pairs with the invite. When the test prints `CAMSTEAD_STEP`, the
    script takes Front out of the group, then removes the phone.
- **Sharing away from home** (`AWAY=1 sharing_qa.sh`,
  `app/integration_test/sharing_away_test.dart`):
  - the hub uses a self-hosted helper (`camstead-helper`);
  - its API port is blocked inside the emulator before the app starts, so
    the invite can only pair through the rendezvous.
- **App lock** (`app/integration_test/app_lock_test.dart`): the test turns
  on a PIN, starts the app again in the same process (as a cold start
  would), enters a wrong PIN, then the right one.

```
cd app && MEDIAMTX=<mediamtx> nix develop .. -c \
  ../docs/qa/2026-10-09-sharing/sharing_qa.sh emulator-5556 <out>
cd app && AWAY=1 MEDIAMTX=<mediamtx> nix develop .. -c \
  ../docs/qa/2026-10-09-sharing/sharing_qa.sh emulator-5556 <out>
cd app && nix develop .. -c tool/capture_shots.sh emulator-5556 <out> \
  integration_test/app_lock_test.dart
```

## Results (2026-10-09)

| Check | Result |
|---|---|
| The invite gives its role | paired as `viewer` |
| The viewer sees only its group | Front only (Garage hidden; the hub lists only Front) |
| Viewer controls | no Home/Away, no add camera, no invite; live view with no record, PTZ or siren |
| Owner takes Front out of "Outside" | live video stopped **0.48 s** later; grid empty 0.48 s after that |
| Owner removes the phone | back on Welcome **0.5 s** later |
| Invite opened away from home (API blocked) | paired through the rendezvous as `viewer` in **2.9 s**; Front only; live first frame **4.8 s** through the helper |
| App lock, fresh start | opens on the PIN pad |
| Wrong PIN | stays locked, "Wrong PIN" |
| Right PIN | opens the cameras |

The hub's activity log after the sharing run (newest first): `deviceRemoved`,
`groupChanged Outside`, `watched Front sub` (by the phone), `paired viewer`,
`inviteCreated viewer`, `groupCreated Outside`, `cameraAdded` ×2,
`paired owner`.

| # | Screen | File |
|---|---|---|
| 1 | The viewer's grid: only "Outside", no Home/Away | `01_viewer_grid.png` |
| 2 | Settings → Hub as a viewer: "You are Viewer", only this phone | `02_viewer_hub.png` |
| 3 | Live view as a viewer: video only | `03_viewer_live.png` |
| 4 | After the owner takes Front out of the group | `04_revoked.png` |
| 5 | After the owner removes the phone | `05_removed.png` |
| 6 | Choosing a PIN | `06_lock_choose_pin.png` |
| 7 | Starting again: the lock screen | `07_lock_cold_start.png` |
| 8 | A wrong PIN | `08_lock_wrong_pin.png` |
| 9 | The right PIN: the cameras | `09_lock_open.png` |
| 10 | Away from home: paired through the helper | `10_away_paired.png` |
| 11 | Away: only "Outside" (an RTSP camera has no picture) | `11_away_grid.png` |
| 12 | Away: live through the helper | `12_away_live.png` |

The app lock's own screens (settings, the pattern, the wait after five
wrong PINs, `FLAG_SECURE`) are in `../2026-10-09-app-lock/`. The owner's
screens (invite, person, groups) are covered by golden tests
(`app/test/goldens/sharing_golden_test.dart`).

## Not checked here

- Two real phones on cellular. "Away" here is the hub's API port blocked
  inside the emulator, with the owner's own helper as the rendezvous.
- Alerts on a phone, since the test cameras send no events. Hub tests check
  that pushes go only to devices that see the camera.
- Face ID or fingerprint (none enrolled on the emulator), and iOS.

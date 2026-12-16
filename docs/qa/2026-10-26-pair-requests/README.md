# Access requests (ADR 0107), 2026-10-26

A hub that already has an owner, and a second phone that scans its console
code: it asks, waits, is declined, asks again, is closed and started again
while waiting, and is let in as a viewer. The owner answers with curl.

- **Device:** Android emulator `emulator-5640` (AVD `camstead_api36_b`,
  started `-read-only`), Pixel 8 size, API 36, x86_64.
- **Build:** `feat/pair-requests` in a debug build run by `flutter test`
  (`integration_test/pair_request_test.dart`); the app's hub library was
  the main checkout's x86_64 one (Phone only isn't used here).
- **Hub:** `hub/target/debug/camstead-hub`, a data folder of its own,
  `--no-cloud`, API on 18643 and video on 18655 (no other QA hub uses
  them). Its owner is "Owner (curl)", paired first with a console code.
- **Theme:** Lagoon (default light), text at 1×.
- **How:** from `app/`, inside the root's `nix develop`:
  `../docs/qa/2026-10-26-pair-requests/pair_request_qa.sh emulator-5640 <out dir>`.
  It starts the hub, pairs the owner, and runs the journey through
  `tool/capture_shots.sh` (screenshots at each `CAMSTEAD_SHOT`); when the
  journey says it waits (`CAMSTEAD_STEP waiting 1` and `2`) it denies the
  first request and approves the second with curl as the owner.
- **Result:** passed (`All tests passed!`, journey exit 0). The curl side
  (`curl.txt`):
  - an older app's request with the same console code: `403`
    (`approval_needed`);
  - the first request denied: `204`; denied again: `409`
    (`request_closed`);
  - the second approved as a viewer, live view only: `201`.
  - The app read its role with its own token (`/v1/devices/current`:
    viewer), and the hub's activity log has `pairRequested`, `pairDenied`,
    `pairRequested`, `pairApproved` (viewer) and `paired` (viewer).
- The approver's side (People with requests, the list, the approve sheet)
  is in the goldens: `app/test/goldens/goldens/linux/hub_settings_requests.png`,
  `pair_requests.png`, `pair_approve.png`, `pair_waiting.png`,
  `pair_declined.png` (Lagoon, Lagoon Night, Sunrise; 1× and 2×).

| # | Screen | File |
|---|---|---|
| 1 | Waiting for approval, after scanning the hub's own code | `01_waiting.png` |
| 2 | The owner denied it: Request declined, Scan again only | `02_declined.png` |
| 3 | Asked again, the app closed and started again: still waiting | `03_waiting_again.png` |
| 4 | Approved: paired with Home | `04_approved.png` |
| 5 | Settings → Hub as the viewer it was let in as (live only) | `05_viewer.png` |

The viewfinder behind the waiting card shows the emulator's own synthetic
camera scene.

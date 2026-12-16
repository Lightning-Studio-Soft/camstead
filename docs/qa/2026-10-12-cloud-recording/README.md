# Cloud recording — 2026-10-12

ADR 0029, `contracts/recording.md`, `contracts/hub-api.md` → Cloud
recording. Phase 4b's done-when (plan §8): "Changing a camera's plan
changes the price before purchase and the stored bytes after; a lapsed
plan stops uploads and the hub returns to its own storage, with old clips
still downloadable."

## A real hub, a test-pattern camera, a local bucket and cloud

`cloud_recording_qa.sh` (from the repo root, `nix develop .#rust`):

```sh
docs/qa/2026-10-12-cloud-recording/cloud_recording_qa.sh docs/qa/2026-10-12-cloud-recording/run 150
```

- **Camera:** mediamtx 1.20 with two ffmpeg test patterns (`testsrc2` with
  noise, so the encoder works): main 1280×720 15 fps 2 Mbps, sub 640×360
  10 fps 500 kbps, added as an `rtsp` camera. No real camera or home.
- **Bucket:** `rclone serve s3` (rclone 1.75.1) standing in for R2. Its key
  isn't scoped (the local cloud's `StaticMinter`); scoping is R2's, checked
  in the tests below.
- **Cloud:** `camstead-cloud` on DynamoDB Local with `RECORDING_S3_*`, the
  fake store (purchases as `fake:` transactions, `/_local/store/notify`),
  `/_local/hubs/owner` and `/_local/recording/sweep`.
- **Hub:** `camstead-hub` from this tree, `--cloud-url` that cloud. The
  script pairs as the owner, signs in to an account (email code), links
  the hub, asks for plans, buys tiers, expires the subscription and moves
  the cloud's clock 31 days. Results in `run/` (`qa.txt` and the JSON
  answers).

| Step | Result (`run/qa.txt`) |
|---|---|
| Measured by the hub before any plan | sub 500,702 bps (2 minutes of samples); main and activity still estimated (3 Mbps, 50 events) |
| Plan 1: sub 24/7, kept 1 day | 129¢ (the minimum), waiting for payment, then `recording.tier.129` bought |
| 150 s later | 2 sealed 60 s segments, 7,533,258 bytes under `r1/<hub>/<camera>/sub/`, nothing anywhere else; every object starts `CSR1` |
| Played back through the hub | H.264 640×360, 60.0 s (`ffprobe`) |
| Plan 2: sub + main 24/7 | 229¢, an upgrade waiting for payment, then `recording.tier.249` bought |
| 150 s later | main: 2 segments, 30,043,920 bytes under `…/main/`; a recorded minute went from 3,766,221 bytes to 18,788,181 |
| The store expires it | `ended`, `deleteAt` 30 days on; no new object in 75 s (6 before, 6 after); a person on the camera still made a History clip on the hub (0 → 1) |
| After the lapse | the first cloud clip still downloads through the hub, byte for byte |
| 31 days later, the sweep | 2 prefixes, 6 objects deleted; the bucket is empty |

## The plan builder (goldens)

Golden test `app/test/goldens/cloud_recording_golden_test.dart` (demo hub
and account, golden renderer, `TZ=America/New_York`), cropped from the
golden grids with ffmpeg. Every screen is in Lagoon, Lagoon Night and
Sunrise at 1× and 2× text in `app/test/goldens/goldens/linux/`.

| # | Screen | File |
|---|---|---|
| 01 | Plan builder: a new camera, Standard event clips, a week (Lagoon, 1×) | [01_plan_builder_events.png](01_plan_builder_events.png) |
| 02 | Plan builder: HD 24/7 14 days and Standard every night 30 days, upload warning, "Up from $2.99" (Lagoon, 1×) | [02_plan_builder_all_day.png](02_plan_builder_all_day.png) |
| 03 | Schedule sheet: every day 22:00 to 06:00 (Lagoon, 1×) | [03_schedule_sheet.png](03_schedule_sheet.png) |
| 04 | Cloud recording overview: active, ended with clips until a date, waiting for payment, off, and what happens when a plan ends (Lagoon, 1×) | [04_overview.png](04_overview.png) |
| 05 | Cloud clips: a day of the Living Room's event clips, one downloading (Lagoon, 1×) | [05_cloud_clips.png](05_cloud_clips.png) |
| 06 | Plan builder, 24/7 plan (Lagoon Night, 1×) | [06_plan_builder_all_day_dark.png](06_plan_builder_all_day_dark.png) |
| 07 | Overview (Sunrise, 1×) | [07_overview_sunrise.png](07_overview_sunrise.png) |
| 08 | Plan builder, events plan at 2× text (Lagoon) | [08_plan_builder_events_large_text.png](08_plan_builder_events_large_text.png) |

## Tests

- **Prices** (`contracts/fixtures/recording/prices.json`, 13 vectors and
  10 tier vectors): Rust `camstead_domain::recording` and Dart
  `recordingQuote` give the same picodollars; the minimum, rounding up to a
  tier, the top tier, schedules by hours and by mode.
- **Plans** (`cloud/crates/recording/src/plans.rs`): pending until paid,
  upgrades waiting for the tier, downgrades at once with retired prefixes,
  a lapse (`expired`, `refunded`, `hold`; `grace` keeps uploading), paying
  again in time, removal and the sweep forgetting it, a smaller tier at
  renewal, another hub's cameras never shown.
- **Routes** (`cloud/crates/recording/tests/recording.rs`, memory and
  DynamoDB Local): owner check, bad plans, credentials minted for exactly
  the camera's prefixes (and reads on its seven retentions), upgrade,
  `plan_too_large`, a lapse, the sweep 30 days on.
- **R2** (`minter.rs`): the temporary-credentials request carries exactly
  the prefixes, the permission and an hour; secrets never in `Debug`.
- **Purchases** (`camstead-commerce`): the 28 tiers in the catalogue
  (App Store ids, Play base plans `tier-<cents>`), a tier gives no Plus,
  Play upgrades replace the old row, a refunded tier isn't paid.
- **Hub** (`hub/crates/camstead-hub/tests/api.rs`): against a stand-in
  cloud and an S3 server that scopes keys by prefix like R2: uploads only
  under the plan's prefixes, sealed; a write elsewhere with the same key is
  refused; listing by day, playback with `Range`; a plan change drops the
  old prefix's segments; a lapse stops uploads and keeps clips playable; a
  helper without cloud recording; a home-only hub. Unit tests: minute
  segments cut at keyframes without gaps, schedules across DST and
  midnight (`camstead-core`), sealing (moved, cut, swapped or altered clips
  don't open), the fixture `sealed.json`.
- **FTPS** (`hub/crates/camstead-ftps/tests/ingest.rs`): curl uploads over
  explicit TLS land under the camera's prefix; a wrong password, plain FTP
  and a camera without a plan are refused.
- **e2e** (`cloud/e2e/tests/recording.rs`, local): link, ask, buy through
  the fake store, credentials, upgrade, expiry, sweep.
- **App**: 46 tests in `app/test/features/cloud_recording/` (cubits with
  bloc_test, screens, the price port against the vectors, the repository,
  the purchase adapter over `PlansCubit`), 5 in
  `test/contracts/recording_fixtures_test.dart`, and the goldens above.

## Not covered

- **Real R2.** No bucket exists yet (`OWNER_TASKS.md` → Cloud recording):
  the temporary credentials, their prefix scoping and the lifecycle rules
  were checked against Cloudflare's documentation and a mocked API only.
- **Real store purchases** of the tiers (sandbox or TestFlight).
- **The test camera** and a phone: no emulator or device was used.
- **Linking from the app:** the script links the hub with
  `/_local/hubs/owner`; the app's Settings → Hub → Account (ADR 0028) does
  it for real.
- **FTPS from a real camera**, and the always-on ingest service.

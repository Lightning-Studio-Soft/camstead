# App Review screenshots for the in-app products (2026-10-13)

App Store Connect wants one screenshot and a note per subscription and
in-app purchase before review. These three images cover all 36 products
and were uploaded with `cloud/infra/stores/asc_review_screenshots.sh
--apply` (the team API key). A second run reported every product as
`COMPLETE`.

**Captured:** no device. They are cut from this tree's golden images, all
demo data, with ffmpeg, at 1170 × 2532 (the iPhone 6.1" size):
- **1:** the Lagoon 1× column of
  `docs/qa/2026-10-12-purchases/01_plus_free.png`
  (`crop=390:1800:0:32,scale=1170:-1,crop=1170:2532:0:0`);
- **2:** the same column of `07_get_more.png` there
  (`crop=390:844:0:186,scale=1170:2532`);
- **3:** `docs/qa/2026-10-12-cloud-recording/01_plan_builder_events.png`,
  scaled ×3.

| # | Screen | File | Products |
|---|---|---|---|
| 1 | Settings → Camstead Plus, a free account | `01_review_plus.png` | `plus.*`, including Lifetime Plus |
| 2 | The "Get more" sheet at the relay limit | `02_review_relay.png` | `relay.*` |
| 3 | A camera's cloud recording plan builder | `03_review_recording.png` | `recording.*` |
| 4 | Settings → Camstead Plus, a free account, Unlimited 30 tab | `04_review_cloud_unlimited_30.png` | `cloud.unlimited.30.*` |
| 5 | The same, Unlimited 180 tab | `05_review_cloud_unlimited_180.png` | `cloud.unlimited.180.*` |
| 6 | The same, Cloud AI tab | `06_review_cloud_ai.png` | `cloud.ai.monthly`, `cloud.ai.yearly` |
| 7 | The same, Cloud AI Max tab | `07_review_cloud_ai_max.png` | `cloud.ai.max.*` |

Each product's review note says where its screen is. The texts are in
the script (`NOTE_PLANS`, `NOTE_RELAY`, `NOTE_RECORDING`, `NOTE_BUNDLES`).

**4 to 6 (2026-12-05, ADR 0118):** the Lagoon 1× column of
`app/test/goldens/goldens/linux/plans_review_<tab>.png` (demo data;
`app/test/goldens/plans_review_golden_test.dart`, a free account while
the cloud offers Cloud AI), `crop=389:843:0:31,scale=1170:2532`. Uploaded
with `asc_review_screenshots.sh --apply cloud.ai.monthly …` (only the six
bundle subscriptions).

**7 (2026-12-16, ADR 0123):** cut the same way from
`plans_review_aiMax.png` (the store answers with the Max products), and
uploaded with `asc_review_screenshots.sh --apply cloud.ai.max.monthly
cloud.ai.max.yearly`.

# Cloud bundles: Unlimited 30, Unlimited 180 and Cloud AI

Date: 2026-12-04. Status: **accepted**: the three plans and their prices
(2026-12-04), and no free trial on them (2026-12-04). Amends ADR 0016 §2 (a
new kind of plan beside Plus and the per-camera recording plans) and extends
ADR 0110 (Stripe sells them). Nothing is on sale until the store scripts have
run.

## Context

- Per-camera recording (ADR 0016 §2, `contracts/recording.md`) prices each
  camera from what it records. At 10 cameras it rounds up to $14.99, above
  Tapo's $11.99, and it keeps 90 days at most.
- Tapo and others sell flat plans per home: a buyer reads a short list of
  ticks and crosses and picks one. The plans screen should be that clear.
- Event clips are cheap to keep per camera, around-the-clock video isn't, and
  a few busy homes can use many times what most do. So a flat plan keeps
  events only and needs a fair-use cap.

## Decision

1. **Three plans per account**, each including everything in Plus, the
   same in the App Store, Google Play and Stripe:

   | Plan | Monthly | Yearly | Keeps | Fair-use cap |
   |---|---|---|---|---|
   | **Cloud Unlimited 30** | $4.99 | $49.99 | event clips of every camera, main stream, 30 days | 250 GB |
   | **Cloud Unlimited 180** | $9.99 | $99.99 | the same, and the sub stream's events 180 days | 600 GB |
   | **Cloud AI** | $14.99 | $149.99 | Unlimited 180, and the cloud AI features (up to 500 described events a day: ADR 0116 §8) | 600 GB |

2. **No free trial on the bundles** (2026-12-04). No
   introductory offer in either store, no `trial_period_days` on Stripe.
   Plus keeps its one free month (ADR 0016), and an account that had a
   bundle no longer gets it (`trialEligible`). In code:
   `camstead_commerce::catalog::BUNDLE_FREE_MONTH = false`.
3. **Every camera, no per-camera price.** A bundle records every camera
   of the account's linked hubs (at most 256), events only, with no setup.
   The owner can leave a camera out. A camera with its own per-camera plan
   keeps it; the two never record the same camera.
4. **180 days on Infrequent Access.** Unlimited 180 and Cloud AI keep the
   main stream 30 days and the sub stream 180 days. Objects under `r180/`
   move to R2 Infrequent Access after 30 days and expire at 180
   (`cloud/infra/r2/lifecycle.sh`). Per-camera plans stay at 90 days at
   most.
5. **The fair-use cap, shown, never a surprise.** The daily sweep measures
   the account's bytes. At 80% the app shows the bar in amber. At 100%
   new clips upload on the sub stream only and nothing kept is deleted;
   the main stream comes back under 90%. Past 120% (the sub stream alone
   still growing) the sweep deletes the oldest days down to the cap and
   the app says so. The cap is in the plan's terms and on the plans screen.
6. **One plan family.** In the App Store the bundles share the **Plus**
   group, ranked Cloud AI 1, Unlimited 180 2, Unlimited 30 3, Plus 4:
   moving up is an upgrade (at once, prorated by Apple), moving down
   happens at the renewal. On Play each bundle is its own subscription
   (`cloud.unlimited.30`, `cloud.unlimited.180`, `cloud.ai`, base plans
   `monthly` and `yearly`); the app replaces the current one, up with
   `WITH_TIME_PRORATION`, down with `DEFERRED`. On Stripe one plan at a
   time: switching is the Customer Portal's (upgrades invoiced at once,
   downgrades at the period's end). The cloud shows the highest paid
   level when rows overlap.
7. **Gating by feature, not plan name.** `Entitlements::allows(Feature)`
   (`ai` for Cloud AI); a plan on hold, expired or refunded allows
   nothing paid. The hub learns its owner's Cloud AI through
   `GET /v1/homes/plan` (`contracts/homes.md` §9). The free local AI on
   the hub (detection, search) needs no plan (ADR 0016 §1).
8. **What the plans screen shows** (Tapo-style): tabs Free | Unlimited 30
   | Unlimited 180 | Cloud AI, a ✓/✗ list per tab, a monthly and a yearly
   price card, "Recommended" on Unlimited 30, one big button
   ("Subscribe", "$X/month. Cancel anytime."), and Plus, Lifetime Plus,
   per-camera recording and Extra relay under "More plans". The Free tab
   lists what's free: live view, alerts with pictures, 24/7 recording on
   your hub, unlimited cameras, and the local AI. A bundle's list starts
   with "Everything in Free" instead of repeating those lines, so the
   free local AI never reads as paid (2026-12-05).

## Consequences

- New product ids: `cloud.unlimited.30.monthly|yearly`,
  `cloud.unlimited.180.monthly|yearly`, `cloud.ai.monthly|yearly`
  (`contracts/plans.md`, `contracts/purchases.md`). Entitlements gain `cloud`,
  `features.ai`, `features.aiEventsPerDay`, `recording.storage` and
  `recording.covered`; older apps ignore them.
- Retention 180 joins `RETENTION_DAYS` (hub core); the bucket needs the r180
  lifecycle rule before the first bundle sells.
- Plus was created at level 1 of its App Store group. The API can change a
  subscription's groupLevel (`PATCH /v1/subscriptions/{id}`, OpenAPI spec
  4.6.1): `asc_plans.sh --apply levels` moved plus.monthly and plus.yearly to
  level 4 on 2026-12-05, read back.
- Heavy homes are the risk. The cap and the sweep bound the cost; per-camera
  plans stay for 24/7 in the cloud.
- The caps rest on estimates until real homes' bitrates and event counts are
  measured.
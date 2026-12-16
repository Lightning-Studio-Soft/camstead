# Plans: entitlements and hub ownership (phase 4)

What an account's plan gives it, and which account owns a hub. Prices and
rules: ADR 0016. Accounts and ownership: ADR 0014. Every number here comes
from the cloud; the app and the hub never decide an entitlement.

Fixtures: `contracts/fixtures/plans/`, read by `camstead-domain`
(`plans.rs`) and the app (`features/plans`).

## `Entitlements`

`GET /v1/me/entitlements` (signed in) → the account's entitlements. An
account with nothing bought gets the free ones.

```json
{
  "plan": "plus",
  "state": "active",
  "store": "apple",
  "renews": true,
  "expiresAt": "2026-11-12T16:00:00.000Z",
  "productId": "plus.monthly",
  "graceUntil": null,
  "stripeCustomer": false,
  "trialEligible": false,
  "relay": { "monthlyBytes": 20000000000, "extraBytes": 0, "topupBytes": 10000000000 },
  "features": { "hubBackup": true, "settingsSync": true, "alertHistoryDays": 30, "higherAlertLimits": true },
  "recording": { "cameras": [] }
}
```

- `plan`: `free`, `plus` or `lifetime` (Lifetime Plus).
- `state`: `active`, `trial` (Plus's free month), `grace` (a renewal
  failed; the store retries and the plan still works), `hold` (the store
  stopped retrying; the plan works like `free` until it's paid),
  `expired`, `refunded`. A `free` plan is always `active`.
- `store`: `apple`, `google`, `stripe` (Stripe Checkout from the desktop
  app or the website, ADR 0110), or `null` (free, or granted by us).
  Apps read a store they don't know as `null` and still show the plan
  (`entitlements_stripe.json`).
- `renews`: the subscription renews at `expiresAt`. `false` for free and
  lifetime, and for a subscription that was cancelled but not yet over.
- `expiresAt`: the end of the paid period, `null` for free and lifetime.
- `productId`: the plan's product (`plus.monthly`, `plus.yearly`,
  `plus.lifetime`, `plus.lifetime.founder`, or a cloud bundle's
  `cloud.*` id), `null` for free. A bundle's `plan` is `plus`: every
  bundle includes Plus.
- `graceUntil`: while `grace`, when the store stops retrying; else
  `null`. (Both added in phase 4a; older payloads may leave them out.)
- `stripeCustomer`: whether the account has a Stripe customer or purchase
  (on a computer, Manage opens the Customer Portal when `true`). Older
  payloads may leave it out (inferred from `store == "stripe"`).
- `trialEligible`: whether Plus monthly's free month is still available to
  this account (`true` only while the account has never had Plus, a cloud
  bundle or Lifetime Plus in any store; expired and refunded rows still
  count). The bundles have no free month (ADR 0118).
  Older payloads may leave it out.
- `relay` (bytes, 1 GB = 10⁹ as the relay counts; ADR 0015, ADR 0016):
  - `monthlyBytes`: the plan's monthly relay (free 1 GB, Plus 20 GB,
    Lifetime Plus 5 GB), reset each calendar month (UTC);
  - `extraBytes`: Extra relay added each month (25, 50 or 100 GB);
  - `topupBytes`: top-ups left; they never expire and are used after the
    month's allowance.
- `features`: Plus, Lifetime Plus and every cloud bundle turn on
  `hubBackup`, `settingsSync`, `alertHistoryDays: 30` and
  `higherAlertLimits`. Free: `false`, `false`, `1` (the last day of
  alerts), `false`. Cloud AI
  also turns on `ai: true`, `aiEventsPerDay: 500` (events a day the
  cloud describes) and `aiQuestionsPerDay: 50` (Ask); Cloud AI Max (ADR 0123,
  not on sale yet) 2,000 and 200. The cloud also stops at a day's AI
  spend (`ai.md` "Today's limits"). All three are left out when off, and
  older payloads read as off; one with `ai` and no `aiQuestionsPerDay` is
  from before 2026-12-15: 50. The free local AI on the hub (detection, search) needs none of
  this (rule 1).
- `cloud` (ADR 0118): the cloud bundle's terms, left out without one:
  `tier` (`unlimited30`, `unlimited180`, `ai`), `retentionDays` (30, 180,
  180), `mainRetentionDays` (30), `capBytes` (fair use: 250 GB, 600 GB,
  600 GB), and `max: true` on Cloud AI Max (ADR 0123), left out otherwise.
  Max's `tier` is `ai`: its storage terms are the same, and apps up to
  1.0.6 read a tier they don't know as no bundle at all (they would offer
  a paying account the bundles again). They show Max as Cloud AI; an app
  that knows `max` names it. Its storage use is `recording.storage`, the cameras it covers
  `recording.covered` (`contracts/recording.md` → Cloud bundles). Only a
  paid state (`active`, `trial`, `grace`) uses it.
- `recording`: cloud recording (phase 4b), a `RecordingEntitlement`
  (`contracts/recording.md`): `cameras` (one `RecordingCamera` per camera:
  hub id and camera id, streams, what to record and when, retention per
  stream, price, `state` `active`/`pending`/`ended`, `deleteAt`),
  `totalCents`, the tier `product` that total needs, and the recording
  `subscription` (its own product, state and period, apart from Plus). A
  free account has `{ "cameras": [], "totalCents": 0, "product": null,
  "subscription": null }`; older answers with only `cameras` read the same.

Fixtures: `entitlements_cloud_ai.json`, `entitlements_cloud_ai_max.json`,
`entitlements_cloud_unlimited30.json`.

### Gating (`Entitlements::allows`, Rust; `Entitlements.allows`, Dart)

A route or a screen asks for a feature, never for a plan name:
`hubBackup`, `settingsSync`, `alertHistory`, `higherAlertLimits`, `ai`.
A plan on `hold`, `expired` or `refunded` allows none of them. A route
that refuses answers `403 plan_required`. The hub asks for its owner's
plan through `GET /v1/homes/plan` (`homes.md` §9).

When a plan ends (ADR 0016 §6), the entitlements go back to free; what
the plan stored outlives it (backups 90 days, recordings 30 days).

## The catalogue

Product ids, the same in both stores where the store allows (Google Play
maps `plus.monthly` and `plus.yearly` to base plans of one `plus`
subscription, and Extra relay to base plans of `relay.extra`; every
store id is in `purchases.md`, which also says how the app buys and
how the cloud checks it):

| id | What | Price (US) |
|---|---|---|
| `plus.monthly` | Plus, a month, one free month first (the only free trial) | $2.49 |
| `plus.yearly` | Plus, a year | $19.99 |
| `plus.lifetime` | Lifetime Plus | $79.99 |
| `plus.lifetime.founder` | Lifetime Plus, first 1,000 buyers or 90 days | $59.99 |
| `relay.extra.25` / `.50` / `.100` | Extra relay a month, GB | $2.49 / $4.99 / $9.99 |
| `relay.topup.10` | 10 GB of relay, never expires | $0.99 |
| `cloud.unlimited.30.monthly` / `.yearly` | Cloud Unlimited 30: Plus, and event clips of every camera kept 30 days (fair use 250 GB) | $4.99 / $49.99 |
| `cloud.unlimited.180.monthly` / `.yearly` | Cloud Unlimited 180: the same, and the sub stream's events kept 180 days (fair use 600 GB) | $9.99 / $99.99 |
| `cloud.ai.monthly` / `.yearly` | Cloud AI: Unlimited 180, and the cloud AI features (500 described events a day and $0.30 of AI a day, ADR 0116) | $14.99 / $149.99 |
| `cloud.ai.max.monthly` / `.yearly` | Cloud AI Max: Cloud AI with 2,000 described events and 200 questions a day, and $0.50 of AI a day (ADR 0123). Not on sale yet: no store has it | $24.99 / $249.99 |
| `recording.tier.<cents>` | Cloud recording, a month: one subscription group of price points, `<cents>` in 129 149 199 249 299 349 399 449 499 599 699 799 899 999 1199 1499 1999 2499 2999 3499 3999 4499 4999 5999 6999 7999 8999 9999 (`contracts/recording.md`) | $1.29 to $99.99 |

Every purchase carries the account id: Apple's `appAccountToken` (the
account's UUID), Google's `obfuscatedAccountId`, and on Stripe the
session's `client_reference_id` and `accountId` metadata. Stripe sells
the same ids, except the recording tiers (`purchases.md` → Stripe).

A linked hub's relay allowance is its owner's `monthlyBytes +
extraBytes` a month, then the account's top-ups, shared by its hubs
(`purchases.md` → Relay allowance of a linked hub).

## Sandbox purchases

A purchase made in a store's sandbox (TestFlight, Play's testers, App
Review) works in production like any other, with small caps on what costs
us money. They apply to plans held through a sandbox transaction (the
store's latest data for it says so), and only in production:

| What | Capped at |
|---|---|
| Relay a month (plan and Extra relay together) | 2 GB, or what the account's real purchases give |
| A relay top-up | 1 GB, and nothing while the top-up balance is 1 GB or more |
| A cloud bundle's storage (`cloud.capBytes`) | 5 GB |
| Cloud AI's events a day (`features.aiEventsPerDay`) | 20 (the plan's own for the accounts in the stack's `AiTesters`) |
| Cloud AI's questions (`features.aiQuestionsPerDay`) and AI spend a day | Cloud AI's, on Max too (50, $0.30) |
| Per-camera cloud recording (`recording.ownStorage.capBytes`) | 5 GB |

`recording.subscription.sandbox` is `true` for a sandbox recording tier in
production (left out otherwise).

## Hub ownership

An owner may link their hub to their account (ADR 0014 §4). Linked, the
hub's relay allowance is its owner account's (`relay` above), and the
owner can rejoin it from the home network after a reinstall. Members of
the hub never pay. A hub links to one account at a time.

Linking, rejoining, camera claims and the Plus features that need a hub's
owner (backups, alert history, higher alert limits) and an account's
settings sync are in `homes.md` (ADR 0028). `HubOwners` is backed by
those links: in DynamoDB on Camstead cloud, in memory for tests, and
nothing on a self-hosted helper.

## Inside the cloud

`camstead-plans` holds the two interfaces every phase 4 piece shares, and
in-memory versions for tests and the self-hosted helper (where everything
is free):

- `EntitlementSource::entitlements(account) -> Entitlements`;
- `HubOwners::owner_of(hub) -> Option<account>`.

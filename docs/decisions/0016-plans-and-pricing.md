# Plans and pricing

## Context

The plans should cover every kind of paid tier, including buying more relay
data (2026-10-09).

- Reolink, Ring, Nest, Arlo, Eufy and Wyze all give remote live view for free.
  Their plans sell history, AI and retention.
- What costs us money is relayed video, cloud storage and store fees; the rest
  is close to free.

## Decision

1. **Never charge for what runs on the user's hardware.**
   - Everything local stays free, Home/Away and geofencing included.
   - Remote P2P video, alerts and 1 GB of relay a month (ADR 0015) stay
     free, so remote viewing feels free.
   - Self-hosters get every server feature free on their own servers.
2. **Plans** (prices of 2026-10-09; Plus monthly went from $1.99 to $2.49 on 2026-10-27):
   - **Plus**, $2.49 a month or $19.99 a year per account, one free month
     to start, the same price in both stores and on Stripe:
     - 20 GB of relay a month, HD by default;
     - encrypted hub backup and restore, and settings sync;
     - cloud alert history for 30 days, and higher alert limits.
       Free keeps the last day (amendment 2026-12-04 below).
   - **Lifetime Plus**, one-time, $79.99; $59.99 for Founders (the first
     1,000 buyers or the first 90 days):
     - everything in Plus, with 5 GB of relay a month;
     - no cloud recording;
     - if the cloud ever shuts down, 12 months' notice, exportable backups
       and the self-hosted helper.
   - **Extra relay**, a monthly add-on: 25, 50 or 100 GB for $2.49, $4.99
     or $9.99.
   - **Relay top-up**, one-time: 10 GB for $0.99, never expires.
   - **Cloud recording**, monthly per camera, from a plan builder (streams,
     24/7, events or a schedule, retention). The price is shown live and
     depends on how much is stored, from **$1.29**.
   - **Later:** Pro for landlords and small businesses, cloud AI.
3. **Price rules:**
   - Each price covers what it costs us at its limit, after store fees, in every
     region. Lifetime Plus has a smaller relay allowance because relay is its
     only cost that grows.
   - Recording has a $1.29 minimum, which covers the cost of taking a payment,
     refunds and support.
4. **Plans belong to an account** and cover the homes it owns. Members of
   those homes never pay. Recording follows its camera's home.
5. **Store mechanics:**
   - In-app purchase on both platforms, with the account id on every
     purchase. Receipts are checked on our servers with store
     notifications (no RevenueCat).
   - A recording plan's total rounds up to a price-point product in one
     subscription group, so a change is an upgrade or a downgrade.
   - Grace period and account hold are on; Family Sharing is off.
   - Outside the stores, Stripe Checkout sells the same products at the
     same US prices, with Stripe as the seller through Managed Payments
     (ADR 0110; the desktop app first, the website later).
6. **When a plan ends, nothing local is lost.**
   - Relay goes back to 1 GB.
   - Backups stay restorable for 90 days.
   - Recorded clips stay downloadable for 30 days, and the hub goes back
     to its own storage.

## Consequences

- Geofencing stays free.
- Phases: 2f (free relay), 4a (accounts, Plus, Lifetime Plus, relay add-ons
  and top-ups), 4b (cloud recording).
- A small share of homes subscribing to Plus pays for the free tier.
- **2026-10-27, Plus monthly $1.99 → $2.49**, everywhere: App Store Connect
  and Google Play were changed by `cloud/infra/stores/asc_plans.sh price
  plus.monthly` and `play_plans.sh price plus.monthly` (existing subscribers
  keep their price), and Stripe's catalogue by `stripe_plans.sh`. The yearly
  price stays $19.99, now about 33% below twelve months.
- Fixed store price points are what make a "fully customizable" recording plan
  possible with in-app purchase.
- **2026-12-04, amended by ADR 0118:** three account-wide cloud bundles, Cloud
  Unlimited 30 ($4.99 / $49.99), Cloud Unlimited 180 ($9.99 / $99.99) and
  Cloud AI ($14.99 / $149.99), each including Plus, with no free trial. Plus's
  free month and the per-camera recording plans stay.

## Amendment 2026-12-04: the last day of alert history is free

Decided after a v1 review found the alert history screen left a free user with
nothing ("Needs Plus / New alerts aren't kept") while History showed events.

- **Free keeps the last day** of cloud alert history; Plus and Lifetime
  Plus keep 30 days. A paid plan that has lapsed works like free.
- **The cloud enforces it:** `Features::FREE.alert_history_days` is 1, and
  `POST /v1/homes/history` keeps each entry the owner plan's days from its
  time, so a free home's entries are gone a day after they happened. The
  upload answers `{ "days" }` (`contracts/homes.md` §6), which the hub
  reports to its phones.
- **The app shows the day** with "Plus keeps 30 days" and "Get Plus".
- Entries kept while a home had Plus stay until their 30 days end after
  it lapses.

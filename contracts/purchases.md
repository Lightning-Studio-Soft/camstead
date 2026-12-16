# Purchases (phase 4a)

How the app buys Plus, Lifetime Plus, Extra relay and relay top-ups, and
how Camstead cloud checks them with the stores. What a plan gives is
`plans.md`; prices and rules are ADR 0016; the design is ADR 0027.

- **The stores sell, the cloud decides.** The app buys through the App
  Store or Google Play and sends what the store gave it to the cloud. The
  cloud checks it with the store (Apple's signature chain, Google's Play
  Developer API) and with the stores' notifications (renewals, billing
  problems, refunds). The app shows what `GET /v1/me/entitlements` says
  and never grants anything itself.
- **Every purchase belongs to an account.** The app passes the account id
  (a UUID) to the store: Apple's `appAccountToken`, Google's
  `obfuscatedAccountId`. Buying needs a signed-in account.
- **Camstead cloud only.** A self-hosted helper answers `404` for every
  route here, and every account on it is free (`plans.md`).
- **Stripe sells off the stores** (ADR 0110, proposed): the desktop app
  (and later the website) buys through Stripe Checkout in the browser,
  and the cloud checks it the same way (below, "Stripe").

Fixtures: `contracts/fixtures/plans/` (`purchase_*`, `offer_*`,
`entitlements_*`, `stripe_*`, `error_other_account.json`,
`error_plan_elsewhere.json`; every file is in its `manifest.json`), read
by `camstead-domain` (`plans.rs`) and the app (`features/plans`).

## Products in the stores

| Our id | App Store | Google Play |
|---|---|---|
| `plus.monthly` | auto-renewable, group **Plus**, 1 month; introductory offer: 1 month free (new subscribers) | subscription `plus`, base plan `monthly`; offer `free-month` (1 month free trial, new customers) |
| `plus.yearly` | group **Plus**, 1 year | subscription `plus`, base plan `yearly` |
| `plus.lifetime` | non-consumable | one-time product `plus.lifetime` |
| `plus.lifetime.founder` | non-consumable | one-time product `plus.lifetime.founder` |
| `relay.extra.25` / `.50` / `.100` | auto-renewable, group **Extra relay**, 1 month | subscription `relay.extra`, base plans `25gb`, `50gb`, `100gb` |
| `relay.topup.10` | consumable | one-time product `relay.topup.10` (consumed by the cloud) |
| `cloud.unlimited.30.monthly` / `.yearly` | group **Plus**, level 4, 1 month / 1 year; no introductory offer | subscription `cloud.unlimited.30`, base plans `monthly`, `yearly` |
| `cloud.unlimited.180.monthly` / `.yearly` | group **Plus**, level 3 | subscription `cloud.unlimited.180`, base plans `monthly`, `yearly` |
| `cloud.ai.monthly` / `.yearly` | group **Plus**, level 2 | subscription `cloud.ai`, base plans `monthly`, `yearly` |
| `cloud.ai.max.monthly` / `.yearly` (ADR 0123: not in the stores yet) | group **Plus**, level 1 (the top) | subscription `cloud.ai.max`, base plans `monthly`, `yearly` |

The levels are with Max in the group; until then each bundle and Plus is
one higher (Cloud AI 1).

- In **Plus**, monthly and yearly are the same level: a switch starts at
  the next renewal. The cloud bundles share the group, ranked above Plus
  (Max 1, Cloud AI 2, Unlimited 180 3, Unlimited 30 4, Plus 5), so Plus or a
  bundle to a higher one is an Apple upgrade: it starts at once and Apple
  refunds the rest of the old period pro rata; the old transaction comes
  back with `isUpgraded` and the cloud ignores it. A lower one starts at
  the next renewal. On Play each bundle is its own subscription: the app
  replaces the current one (`oldPurchaseToken`), up with
  `WITH_TIME_PRORATION`, down with `DEFERRED`. The cloud shows the highest
  paid row (ADR 0118).
- The bundles have no free trial (2026-12-04): no introductory
  offer in either store. In **Extra relay**, 100 GB ranks above 50 above 25: a
  bigger one starts now, a smaller one at the next renewal. On Play the
  app replaces the old purchase (`oldPurchaseToken`), and the new token
  names it (`linkedPurchaseToken`).
- Family Sharing is off: a family-shared transaction is refused.
- Grace period (16 days on Apple, 7 on Play) and account hold / billing
  retry are on.

## `GET /v1/plans/offer` (public)

Which Lifetime Plus the app sells now. Founder price: the first 1,000
buyers or the first 90 days after launch, whichever ends first.

```json
{ "lifetimeProductId": "plus.lifetime.founder", "founder": { "left": 988, "endsAt": "2027-01-10T00:00:00.000Z" } }
```

- `founder: null` and `lifetimeProductId: "plus.lifetime"` once it closed.
- `endsAt` is `null` while the launch date isn't known yet (no SSM
  `plans/launch_at` and no Founder sale): the window then starts at the
  first Founder sale.
- A Founder purchase that arrives after the window closed (an old
  screen) still gets Lifetime Plus.

## `GET /v1/me/entitlements` (signed in)

The account's `Entitlements` (`plans.md`). The app asks when it opens the
plan screen, after a purchase or restore, and when it comes back to the
foreground.

## `POST /v1/purchases/apple` (signed in)

Request `ApplePurchase`, one of:

```json
{ "signedTransaction": "eyJhbGciOiJFUzI1NiIsIng1YyI6WyJNSUlF…", "restore": false }
```
```json
{ "transactionId": "2000000740000001", "restore": true }
```

- `signedTransaction` is StoreKit 2's JWS (`jwsRepresentation`).
- `transactionId` makes the cloud fetch the transaction from the App Store
  Server API (StoreKit 1 or a missing JWS). Without the API key set up it
  answers `400 bad_request`.
- `restore` (default `false`): "Restore purchases" moves the purchase to
  this account (below).

## `POST /v1/purchases/google` (signed in)

Request `GooglePurchase`:

```json
{ "productId": "plus.yearly", "purchaseToken": "opaque-token-from-play", "restore": false }
```

`productId` is our id (`plus.yearly`, not the base plan). For a
subscription any id of its family will do (a restored Play subscription
names only `plus` or `relay.extra`): the cloud takes the plan from Play's
base plan, and answers it as `productId`. The cloud reads the purchase
with the Play Developer API, then acknowledges it, and consumes a top-up,
so the app never has to (it may still call `completePurchase`).

## The answer: `PurchaseResult`

```json
{ "productId": "plus.monthly", "entitlements": { "plan": "plus", "state": "trial", "…": "…" } }
```

- Sending the same purchase again changes nothing; a top-up is credited
  once.
- Errors (`{"error":{"code","message"}}`):
  - `400 bad_request`: a bad signature, another app (bundle id or
    package), an unknown product, a family-shared or canceled purchase;
  - `401 unauthorized`: not signed in;
  - `403 other_account`: the purchase carries another account's id, or
    is linked to another account. Sending it again with `restore: true`
    moves it here;
  - `409 purchase_pending`: a Play payment that hasn't gone through yet;
    the store sends it again when it does;
  - `502 provider_error`: the store's API failed; send it again later.

## Restore purchases

The app asks the store for the purchases of the phone's store account
and sends each with `restore: true`:

- **Subscriptions and Lifetime Plus move to the signed-in account**: the
  previous account loses them, and later renewals land here. One account
  holds a purchase at a time.
- **Top-ups stay where they were credited** (consumed, never restored);
  sending one again answers this account's entitlements unchanged.
  When the account that held one is deleted, the cloud keeps what was used
  of it (the oldest top-up first), and restoring it into another account
  credits what was left. A refunded one credits nothing.
- The cloud logs every move (account ids only).

## Store notifications

- `POST /v1/store/apple/notifications`: App Store Server Notifications
  V2 (`{"signedPayload": "…"}`), the App Store Connect "Production" and
  "Sandbox" URLs. A bad signature or another app's payload answers `400`;
  everything else `200 {}`.
- `POST /v1/store/google/notifications`: Real-time developer
  notifications, a Pub/Sub push subscription with authentication: its
  OIDC token (audience = this URL, the push service account's email)
  is checked; `401` without it. `200 {}` acknowledges the message.

How they change an account (each re-reads the purchase from the store's
signed data or the Play API, so a late or repeated notification can't
roll anything back):

| Store event | State |
|---|---|
| Bought, renewed, recovered, restarted, upgraded or downgraded | `active` (`trial` in the free month) |
| Auto-renew turned off | unchanged, `renews: false` |
| Renewal failed, grace period (Apple `DID_FAIL_TO_RENEW`/`GRACE_PERIOD`, Play `IN_GRACE_PERIOD`) | `grace` until the grace period ends |
| Billing retry after grace (Apple `GRACE_PERIOD_EXPIRED`, `DID_FAIL_TO_RENEW` without grace; Play `ON_HOLD`, `PAUSED`) | `hold`: works like free |
| Expired | `expired` |
| Refunded or revoked (Apple `REFUND`, `REVOKE`; Play voided purchase, `REVOKED`) | `refunded` (a top-up: its 10 GB leave the top-ups left) |
| Refund reversed | back as it was |

A plan that is `hold`, `expired` or `refunded` gives the free
entitlements (`plans.md` → "When a plan ends"): nothing local changes,
and the relay goes back to 1 GB on the next request.

## Stripe (ADR 0110)

Stripe Checkout and the Customer Portal, hosted by Stripe. Stripe is the
seller through Managed Payments ("Sold through Link"): it collects and
files the tax. Phones keep store billing and only show a Stripe plan.

### Products in Stripe

Each product is a Stripe Price whose `lookup_key` is our id
(`cloud/infra/stores/stripe_plans.sh`), on a product with the tax code
`txcd_10103000` (SaaS, personal use; Managed Payments sells only
eligible codes) and the statement descriptor `CAMSTEAD`:

| Our id | Stripe | Price (US) |
|---|---|---|
| `plus.monthly` | product `camstead_plus`, monthly; the free month is the session's `trial_period_days: 30` | $2.49 |
| `plus.yearly` | product `camstead_plus`, yearly | $19.99 |
| `plus.lifetime` | product `camstead_lifetime`, one-time | $79.99 |
| `plus.lifetime.founder` | product `camstead_lifetime`, one-time | $59.99 |
| `relay.extra.25` / `.50` / `.100` | product `camstead_extra_relay`, monthly | $2.49 / $4.99 / $9.99 |
| `relay.topup.10` | product `camstead_relay_topup`, one-time | $0.99 |
| `cloud.unlimited.30.monthly` / `.yearly` | product `camstead_cloud_unlimited_30`, monthly / yearly; no trial | $4.99 / $49.99 |
| `cloud.unlimited.180.monthly` / `.yearly` | product `camstead_cloud_unlimited_180`; no trial | $9.99 / $99.99 |
| `cloud.ai.monthly` / `.yearly` | product `camstead_cloud_ai`; no trial | $14.99 / $149.99 |
| `cloud.ai.max.monthly` / `.yearly` (ADR 0123: not in Stripe yet) | product `camstead_cloud_ai_max`; no trial | $24.99 / $249.99 |

Cloud recording tiers aren't sold through Stripe yet (`400`). Plus and the
bundles are one plan: an account renewing one of them gets `409` on
Checkout for another and changes it in the Customer Portal (upgrades
invoiced at once with proration, downgrades at the period's end).

### `GET /v1/plans/stripe/prices` (public)

Active Stripe catalogue prices by `lookup_key` (`StripePrices`, cached in
the Lambda), in minor units of `currency`:

```json
{
  "currency": "USD",
  "prices": {
    "plus.lifetime": 7999,
    "plus.lifetime.founder": 5999,
    "plus.monthly": 249,
    "plus.yearly": 1999,
    "relay.extra.100": 999,
    "relay.extra.25": 249,
    "relay.extra.50": 499,
    "relay.topup.10": 99
  }
}
```

`502 provider_error` when Stripe isn't set up or fails, `404` on a
self-hosted helper; the desktop app falls back to the US table above.

### `POST /v1/purchases/stripe/checkout` (signed in)

Request `StripeCheckoutRequest`, answer `StripeUrl`:

```json
{ "productId": "plus.monthly" }
```
```json
{ "url": "https://checkout.stripe.com/c/pay/cs_test_a1b2c3d4e5f6g7h8i9j0" }
```

The app opens `url` in the browser. Stripe sends the buyer back to
`https://mycamstead.com/plus/done` (or `/plus/canceled`), and the app
refreshes its entitlements when it comes back to the foreground.

- **Back to the app:** `/plus/done` links to `camstead://plans`,
  `/plus/canceled` to `camstead://plans?checkout=canceled`, and `/plus`
  (the portal's return) to `camstead://plans`. Each opens Settings →
  Plus; the app asks for the entitlements again (after the done page, a
  few times over about 10 s while the webhook arrives), and the
  canceled one ends its "Finish in your browser" wait.
- **Prices:** the desktop app reads `GET /v1/plans/stripe/prices` and
  falls back to the US prices of the table above; Checkout shows the real
  one in the buyer's currency, with its tax.

- **The session:**
  - Managed Payments on (`managed_payments[enabled]=true`): Stripe
    collects the buyer's name and address and the tax. A cloud set up
    with `STRIPE_MANAGED_PAYMENTS=false` sells as Lightning Studio LLC
    instead, with Stripe Tax unless `STRIPE_AUTOMATIC_TAX=false`, and a
    one-time payment's statement suffix `CAMSTEAD` (ADR 0110 §2).
  - The account's Stripe customer is made at its first checkout, so
    every purchase shares one portal.
  - The account id is the session's `client_reference_id`, and
    `accountId` is in the metadata of the session, the subscription and
    the payment intent.
- **A Lifetime Plus id** buys whichever Lifetime Plus `GET
  /v1/plans/offer` sells now (the Founder price while it lasts).
- **The free month**, on `plus.monthly` only, goes to an account that
  never had Plus or Lifetime Plus in any store. An expired or refunded
  plan still counts.
- **Errors:**
  - `400 bad_request`: an unknown product, or a recording tier;
  - `401`: not signed in; `403 forbidden`: a guest;
  - `409 plan_elsewhere`: Plus (or Extra relay) already renews in the
    App Store or Google Play. The app says where, from the
    entitlements' `store`. Cancel there first:
    ```json
    { "error": { "code": "plan_elsewhere", "message": "This plan already renews in another store" } }
    ```
  - `409 conflict`: it already renews through Stripe (the portal changes
    it), or the account already has Lifetime Plus;
  - `429 rate_limited`: as the other purchase routes (60 an hour);
  - `502 provider_error`: Stripe failed, or isn't set up on this cloud
    (no SSM `stripe/api_key`).

### `POST /v1/purchases/stripe/portal` (signed in)

No body. The answer is a `StripeUrl` for the Customer Portal, where the
buyer cancels, switches monthly and yearly, changes the card and gets
invoices:

```json
{ "url": "https://billing.stripe.com/p/session/test_YWNjdF8xTjE2c2Vzc2lvbg" }
```

`404 not_found` before the account's first checkout, `502` as above.

### `POST /v1/store/stripe/notifications` (Stripe's webhook)

- **The signature:** the `Stripe-Signature` header is checked against
  the endpoint's secret (SSM `stripe/webhook_secret`).
  - It is HMAC-SHA256 over `"{t}.{body}"`, compared in constant time;
    any of several `v1` may match.
  - `t` must be within 5 minutes.
  - A bad or missing signature answers `401 bad_signature`; no secret
    set up answers `401 unauthorized`.
- **Each event re-reads its object from Stripe** (a session, subscription,
  invoice, payment intent, charge or dispute). The event's own copy is
  never trusted, so events late, repeated or out of order can't roll
  anything back.
- **Each event counts once,** by its id (kept 30 days).
- **The answer:**
  - `200 {}` once applied, or for objects the key can't read and events
    about nothing we sell;
  - `502` when Stripe failed, and Stripe retries.
- **Events the endpoint sends:**
  - `checkout.session.completed`, `.async_payment_succeeded`,
    `.async_payment_failed`;
  - `customer.subscription.created`, `.updated`, `.deleted`, `.paused`,
    `.resumed`;
  - `invoice.paid`, `invoice.payment_failed`;
  - `charge.refunded`, `charge.dispute.created`, `charge.dispute.closed`.

### Rows and states

- **Rows:** a Stripe purchase is a row with `store: "stripe"`.
  - A subscription's row is keyed by its id (`sub_…`).
  - A one-time product's row (Lifetime Plus, or a top-up's credit) is
    keyed by its payment intent (`pi_…`).
- **One account holds each, as with the stores.**
  - There's no restore: a Stripe purchase stays with the account that
    bought it.
  - An account with Plus from both a store and Stripe shows the one
    that runs longest.

| Stripe | State |
|---|---|
| subscription `trialing` | `trial` |
| `active` | `active` (`renews: false` once cancelled for the period's end) |
| `past_due` (a renewal failed; Stripe retries) | `grace`, at most 15 days after the failed period began |
| `unpaid`, `paused` | `hold`: works like free |
| `canceled`, `incomplete_expired` | `expired` |
| `incomplete` (first payment not through) | nothing yet |
| the latest payment refunded in full | `refunded` (a top-up: its 10 GB leave) |
| a formal dispute (`needs_response`, `under_review`, `lost`) | `refunded` until it's won; an inquiry (`warning_*`) changes nothing |

- A top-up is credited once, whatever the number of events.
- A top-up taken back by a refund or a dispute isn't credited again if the
  dispute is won.

## Relay allowance of a linked hub

A hub linked to an account (`plans.md` → Hub ownership) gets:

- each calendar month (UTC): `monthlyBytes + extraBytes` of its owner's
  entitlements;
- then the account's **top-ups**, shared by all its hubs. The
  metering pass charges what a hub used past its monthly amount to the
  top-ups, never twice: a hub that read 21 GB on a 20 GB plan has had
  1 GB charged, whatever the number of passes. If the monthly amount
  grows within the month (Plus bought after top-ups were charged), the
  charge is given back;
- `limitBytes` (`relay.md`) is the monthly amount plus what the month
  charged plus the top-ups left.

Unlinked hubs, and accounts with nothing bought, stay free (1 GB). A hub
with paid relay (a paid plan, Extra relay or top-ups) is never `paused`
by the budget guard.

**Buying lifts the limit at once:** each `POST /v1/relay/ice` reads the
owner's entitlements, so the next request after a purchase gets TURN
credentials. A hub whose last answer blocked video asks again after
60 s (other statuses after 5 minutes), so live video comes back within a
minute.

## Local development (`make local`, never deployed)

With `CAMSTEAD_DEV=1` the cloud runs a fake store:

- `signedTransaction` or `purchaseToken` `fake:<base64 JSON>` is a
  purchase: `{"productId", "transactionId"?, "originalTransactionId"?,
  "appAccountToken"?, "expiresDate"?, "trial"?}` (Apple) or
  `{"orderId"?, "obfuscatedAccountId"?, "expiryTime"?, "trial"?}`
  (Google, `productId` from the request).
- `POST /_local/store/notify` `{"store": "apple"|"google",
  "originalTransactionId"?: "…", "purchaseToken"?: "…", "event": "renew"|
  "cancel"|"grace"|"hold"|"expire"|"refund"|"restore", "expiresDate"?}`
  plays a store notification for a purchase already sent.
- **A fake Stripe.** Checkout answers
  `http://127.0.0.1:<port>/_local/stripe/checkout/<session>`. Opening it
  in a browser pays and goes to the success page; so does
  `POST /_local/stripe/pay {"sessionId"}`, which answers `{events,
  subscriptionId?, paymentIntentId?}`.
  - `POST /_local/stripe/event {"id": "sub_…"|"pi_…", "event"}` makes a
    change and sends its events. `event` is one of `renew`, `past_due`,
    `unpaid`, `cancel`, `resume`, `expire`, `refund`, `dispute`,
    `dispute_won`, `dispute_lost`.
  - `POST /_local/stripe/resend {"eventId"}` sends an event again.
  - Events go through the real webhook handler, signed with the fake's
    secret.

# Purchases (commerce)
Read before changing `crates/commerce` (ADR 0027, `contracts/purchases.md`), store notifications or entitlements, or before testing purchases.

## Purchases on the local server

Purchases on the local server: `fake:<base64 JSON>` signed transactions
and Play tokens (contracts/purchases.md → Local development), and Xcode's
StoreKit testing (unsigned) with `CAMSTEAD_DEV=1`; the real stores with
`APPLE_IAP_KEY_FILE`, `PLAY_SERVICE_ACCOUNT_FILE`, `GOOGLE_RTDN_FILE` (the
SSM JSONs in files), `APPLE_APP_ID`; `PLANS_LAUNCH_AT`. The fake store's
notifications: `POST /_local/store/notify`; an account's plan by hand:
`POST /_local/entitlements` (`cloud/agent-notes/local-and-tests.md`
"Local-only routes").

Stripe on the local server:
- **The fake** (`CAMSTEAD_DEV=1`): `/_local/stripe/pay`, `/event`,
  `/resend`, and the Checkout URL itself in a browser
  (`contracts/purchases.md` → Local development).
- **Stripe test mode:** `STRIPE_API_KEY_FILE` (a test key) and
  `STRIPE_WEBHOOK_SECRET_FILE`, whose secret comes from
  `stripe listen --forward-to localhost:8787/v1/store/stripe/notifications`.
  Each file is read once, so `<(aws ssm get-parameter --name
  /camstead/dev/stripe/api_key --with-decryption --query Parameter.Value
  --output text)` keeps the sandbox's key off disk. The seller settings
  (`STRIPE_MANAGED_PAYMENTS`, `STRIPE_AUTOMATIC_TAX`) apply here too.
- **Where the browser goes back:** `STRIPE_SUCCESS_URL`,
  `STRIPE_CANCEL_URL`, `STRIPE_PORTAL_RETURN_URL`.

## Stripe (ADR 0110)

`crates/commerce/src/stripe.rs`, the routes in `lib.rs` (`stripe_*`),
and the fake in `fakes.rs`.

- **No SDK.** `HttpStripe` is reqwest with `Stripe-Version`
  [`API_VERSION`] (`2026-09-30.endive`).
  - async-stripe was 0.41 stable and 1.0.0-rc.10 on crates.io,
    2026-10-26.
  - A new API version means checking `stripe.rs`'s shapes against the
    changelog, then bumping it in `stripe.rs`, `stripe_plans.sh` and
    the dev e2e together.
- **The webhook re-reads; it never trusts an event's copy.**
  - `event_purchase` maps the event's object (a session, subscription,
    invoice, payment intent, charge or dispute) to the subscription or
    the one-time payment intent, and reads it now.
  - A subscription's refund or dispute comes from its latest invoice's
    paid payment.
  - Handled event ids are `EVT#stripe#<id>` (30 days), written after the
    event is applied, so a failure retries.
- **The account:** the subscription's or payment intent's
  `metadata.accountId`, set at checkout, binds through
  `Commerce::notified`.
  - A subscription that never gave anything (expired, not renewing) and
    that nobody holds is ignored.
  - The account's Stripe customer is `ACCT#<uid>`/`STRIPE`.
- **Who sells** (`Seller`, ADR 0110 §2): Managed Payments by default,
  Stripe as the merchant of record (`managed_payments[enabled]=true`, no
  `automatic_tax`, no `customer_update`, no suffix). Env
  `STRIPE_MANAGED_PAYMENTS=false` (template `StripeManagedPayments`, `make deploy STRIPE_MANAGED_PAYMENTS=false`) sells as Lightning Studio LLC, with Stripe
  Tax unless `STRIPE_AUTOMATIC_TAX=false`, and the one-time suffix
  `CAMSTEAD`. The commerce Lambda logs the seller at start and each
  checkout's `managed_payments` as Stripe answered it.
- **The sandbox** may hold other products too (key: SSM `/camstead/dev/stripe/api_key`, the sandbox's secret key). Camstead's webhook then gets their events, re-reads and finds nothing of ours (`Stripe event about nothing we sell`). Agents may run
  `stripe_plans.sh` in test mode with `STRIPE_KEY_SSM=…` and
  `WEBHOOK_SECRET_SSM=…` (root `agent-notes/cloud-and-release.md`);
  never live, never objects that aren't Camstead's or the account's settings.
- **Tests:**
  - `stripe.rs`'s unit tests: signatures, every status, forms for each
    seller, clashes, and the HTTP client against wiremock with the
    sandbox's and the API reference's shapes;
  - `tests/stripe.rs`: the routes against `FakeStripe`, which refuses
    what Managed Payments refuses;
  - `e2e/tests/purchases.rs`: the fake locally; in dev with
    `E2E_STRIPE_SECRET_KEY`, the session read back and subscriptions on
    test clocks (trial, renewal, grace, cancel, refund, retries given up,
    a dispute won). Run it from a script that reads the key from SSM into
    the environment.

## Cloud AI Max (ADR 0123)

The catalog knows `cloud.ai.max.monthly` and `.yearly`; its price is only in
`catalog.rs` (`cloud_cents`) and `contracts/purchases.md`. Since 2026-12-16
both stores have it: on sale on Google Play, in App Review with 1.0.7. The
App Store's two are at level 1 with the bundles and Plus one level down
(`levels` applied); Play's `cloud.ai.max` is active in 174 regions. Stripe
live has it too (2026-12-16), and the app's `StripeCatalogue.usCents` from
the build after 1.0.7; a price Stripe doesn't have is left out of
`GET /v1/plans/stripe/prices`. What each run changes:

- **App Store:** `asc_plans.sh create cloud.ai.max.monthly
  cloud.ai.max.yearly` makes the two at level 1 and touches no other product.
  Cloud AI is at level 1 too until `asc_plans.sh levels` moves the six bundles
  and Plus's two products one down (8 PATCHes of `groupLevel`), which is a
  maintainer's decision. While Max and Cloud AI share a level Apple treats a
  move between them as a switch, not an upgrade or a downgrade. Not the full
  run: it also sets the app's notification URLs and re-syncs every price.
- **Play:** `play_plans.sh products` makes the subscription `cloud.ai.max` and
  leaves the others as they are, unless a US price differs from the table
  (that one is re-priced).
- **Stripe:** `stripe_plans.sh products` makes the product and its two prices.
  In the Customer Portal, allow switching to it by hand.
- **Then the app:** add the two prices to `StripeCatalogue.usCents`.

## Traps: purchases

- **app-store-server-library 6.x names Apple's `REFUND` notification
  `NotificationTypeV2::AdvancedCommerceRefund`**. Match
  that variant for refunds; a refund also always carries `revocationDate`.
- **Production App Store data needs the numeric app id.** Without
  `APPLE_APP_ID` (template `AppleAppId`) the production verifier isn't
  built and only sandbox data passes. With `enable_online_checks` the
  library checks certificate dates against the real time, not our clock.
- **Play sends every notification to every subscription of its one
  topic**, so dev and prod both get prod's. A notification binds a
  purchase the app never sent only to an account in that environment's
  identity table (`DdbAccounts`); unknown ones are logged and acked.
- **An Apple JWS the app sends may be an old transaction with a recent
  signature** (`Transaction.all`). It only ever extends a row's expiry;
  the store's current state (Play reads, Apple notifications and API
  status: `VerifiedPurchase::current`) sets it, so a grace period's end or
  an expiry can move it back.
- **Xcode's StoreKit testing signs nothing** (environment `Xcode`): the
  cloud accepts it only with the fake store (`CAMSTEAD_DEV=1`).
- **Test signed data is built, not stored:** `testing::TestCa` makes an
  Apple-shaped chain (WWDR OID on the intermediate, receipt-signing OID on
  the leaf) with rcgen at run time. Apple's own vectors are in
  `crates/commerce/tests/vectors/apple/` (test CA certificate and signed
  payloads only; their signing key is a `.p8` the privacy check refuses).
- **The App Store Server API's production host answers `401` until the app
  is live** (2026-10-12): the In-App Purchase key worked against
  `api.storekit-sandbox.itunes.apple.com` (a test notification reached
  prod's `/v1/store/apple/notifications`, `SUCCESS`) while
  `api.storekit.itunes.apple.com` refused the same token. Check keys in
  the sandbox before launch.
- **A new Google service account isn't usable for a few seconds**: a Pub/Sub
  push subscription created right after `play-rtdn-push` failed with
  "invalid argument … service_account_email"; rerunning
  `play_plans.sh pubsub` a minute later worked.
- **`recording` in the entitlements comes through a hook** the wiring
  sets; without it they answer `{ "cameras": [] }`:
  `cloud/agent-notes/services.md` "Cloud recording".
- **Since API version 2025-03-31 a subscription's period is on its
  item** (`items.data[0].current_period_end`), and an invoice's
  subscription is under `parent.subscription_details.subscription`.
  - Neither a charge nor a payment intent names its invoice: find it
    with `GET /v1/invoice_payments?payment[type]=payment_intent&
    payment[payment_intent]=…`.
  - Older blog posts and SDK examples use the removed fields.
- **The webhook needs the raw body:** the signature covers the exact
  bytes. `stripe_webhook` takes `ctx.req.body()` before parsing; never
  re-serialize it.
- **A Stripe price can't change.** `stripe_plans.sh` reports a different
  amount and leaves it.
  - Make a new price with the same `lookup_key` and
    `transfer_lookup_key=true`.
  - The cloud caches prices for 10 minutes (`HttpStripe::price`).
- **`past_due` is grace for 15 days from the failed period's start**
  (`RETRY_SECS`), matching Smart Retries set to 2 weeks.
  - A longer retry schedule shows `hold` early, which works like free,
    until Stripe's next event.
- **A top-up taken back** (refund or dispute) isn't credited again when
  the dispute is won: `PURCH#` keeps it `refunded`.
- **`/_local/stripe/checkout/{id}` pays on a GET** (for a browser): it is
  local only and 404s without the fake.
- **Stripe may turn Managed Payments on for every session** that doesn't
  say otherwise: a sandbox did (2026-10-27). With Lightning Studio LLC as the seller, checkout sends `managed_payments[enabled]=false` outright.
- **Managed Payments refuses a statement descriptor suffix** (400 "You
  cannot use payment_intent_data.statement_descriptor_suffix with Managed
  Payments.") and, per its guide, `automatic_tax` and `customer_update`.
- **Statements hold 22 characters.** The account's descriptor becomes a
  prefix Stripe shortens: `LIGHTNING ST* CAMSTEAD`. A product's
  `statement_descriptor` replaces the whole line on subscription charges
  (`CAMSTEAD`), it isn't a suffix.
- **Stripe Tax without a head office address** answers 400 to
  `automatic_tax[enabled]=true` in test mode. The sandbox has none, and
  it's a setting of the whole Stripe account: use `STRIPE_AUTOMATIC_TAX=false`
  there.
- **Test clocks run ahead of our clock.** A subscription's periods are in
  the clock's time, our future, so `past_due` and `unpaid` take
  `start.min(now)` as the paid-until; else unpaid read as active in e2e.
- **Stripe charges a renewal about an hour after it falls due**:
  advancing a test clock to the renewal itself leaves the invoice a draft.
  Advance past it (the e2e uses the period end plus 2 days).
- **Events arrive out of order for real**: `invoice.paid` came before
  `customer.subscription.created` in dev (2026-10-27). The re-read
  handles it.
- **A failed e2e leaves its test clock**: delete the clocks named
  "camstead e2e" (`DELETE /v1/test_helpers/test_clocks/{id}`), which
  deletes their customers and subscriptions.

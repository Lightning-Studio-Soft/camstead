# Stripe Checkout for the desktop app and the website

Date: 2026-10-26; Managed Payments decided 2026-10-27. Status: **accepted**
for Stripe Checkout with Stripe as the seller through Managed Payments, at the
catalogue's prices (decisions 1 to 3). Decisions 4 to 7 are built as proposed
(phases 6a and 6b) and run in a Stripe sandbox on dev since 2026-10-27;
selling for real waits on the steps under "Consequences". Settles the
research's open decision on web checkout
(`docs/research/2026-10-camlink-research.md` §3 "Later, where store rules
allow") and fills in ADR 0016 §5. Extends ADR 0027: Stripe is one more store.

## Context

- The desktop apps (ADR 0109) are direct downloads, so they have no store
  billing. Phones keep the App Store and Play.
- ADR 0027: the stores sell, the cloud decides. Entitlements are rows per
  purchase, computed when read ("rows, not flags").
- Lightning Studio LLC has one Stripe account, whose statement descriptor is
  the company's.
- What we found on 2026-10-26 and 2026-10-27 (sources at the end):
  - **Stripe Managed Payments** makes Stripe the merchant of record
    [1][20].
    - Buyers see "Sold through Link". Receipts, invoices and refund
      emails come from Link, and their statement reads
      `LINK.COM* [your statement descriptor]` [20].
    - **Tax:** in more than 80 countries, the US and every EU country and
      the UK among them, Stripe calculates and collects sales tax, VAT
      and GST, registers, files the returns and remits the tax: "No
      action is required from you" [21]. In a country it doesn't cover,
      the seller is responsible, and Stripe Tax is free for those
      transactions [21].
    - **Who:** businesses in the US, Canada, much of Europe, Australia,
      Hong Kong, Japan and Singapore, after an eligibility review; direct
      integrations only (no Connect) [2].
    - **What:** fully automated digital products with an eligible tax
      code; `txcd_10103000` (SaaS, personal use) is one. Subscriptions
      and one-time payments [2].
    - **Cost:** 3.5% of each sale, tax included, on top of processing
      and Billing; no currency conversion fee with Adaptive Pricing,
      which it always uses [3].
    - **Refunds:** we refund in the Dashboard or the API. Stripe may
      refund within 60 days, and after 48 hours without our answer to its
      question; a refund returns the tax too, and in some places our
      balance pays the tax Stripe already remitted [20].
    - **Disputes:** Stripe answers them itself, and may accept one it
      expects to lose [20].
    - **Buyers** manage subscriptions at link.com; the Customer Portal
      works too [20][22]. A buyer may ask Link to delete their data: Stripe
      cancels their subscriptions and wipes the objects [20].
    - **Checkout:** `managed_payments[enabled]=true`, in the API since
      `2026-04-22.dahlia` [4]. It refuses `automatic_tax`,
      `customer_update[name|address]`, `tax_id_collection`, a statement
      descriptor suffix and a few more [23]. Its subscriptions are only
      made through Checkout or Payment Links, never by the API [24].
  - **What a sandbox showed** (2026-10-27,
    `cloud/agent-notes/purchases.md` "Stripe (ADR 0110)"):
    - Stripe had turned Managed Payments on for every Checkout Session
      that doesn't send `managed_payments[enabled]=false`.
    - Sessions with it work in both modes, with an existing customer, a
      30-day trial and our metadata; a suffix is refused ("You cannot use
      payment_intent_data.statement_descriptor_suffix with Managed
      Payments.").
    - Without it, Stripe Tax fails: the sandbox has no head office
      address.
    - Without it, a one-time card payment with the suffix `CAMSTEAD`
      reads `LIGHTNING ST* CAMSTEAD`: Stripe cut the prefix so the line
      fits 22 characters. A subscription on a product whose
      `statement_descriptor` is `CAMSTEAD` reads `CAMSTEAD`.
  - **Stripe Tax** without Managed Payments [5][6]:
    - Cost: 0.5% per transaction where we're registered (Checkout and
      Billing).
    - What it does: calculates the tax and watches the thresholds.
    - What stays the seller's: registering, filing and paying. Automated
      filing covers the US, Ireland's non-Union OSS and Canada.
  - **Fees** [3][7][8]: 2.9% + 30¢ for a US card, +1.5% for an
    international card, +1% to convert currency; Billing takes 0.7% of
    subscription volume; Managed Payments 3.5% more.
    - The 30¢ weighs most on small prices: a monthly plan or a top-up costs
      more to sell this way than in the stores, a yearly plan less.
  - **Selling ourselves instead** would have meant, from the first sale:
    - **EU VAT:** a seller outside the EU owes it from its first sale to
      a consumer, through the non-Union OSS, with quarterly returns [9][10];
    - **UK VAT:** registration within 30 days of the first sale, whatever
      the turnover (VAT Notice 700/1, updated 2026-08-05) [11];
    - **US sales tax:** registration past each state's economic-nexus
      threshold ($100k to $500k a year) [12], with each state's own rules on
      remotely accessed software;
    - or US-only sales, which needs a paid Radar rule: Checkout can't
      limit the billing country [14].
  - **Phones linking to web purchases (uncertain, so phones don't).**
    - **Apple, US:** link-outs have carried no commission since the
      2025-04-30 injunction [15].
      - The Ninth Circuit (2025-12-11) allowed a commission limited to
        Apple's real costs and sent the case back [15].
      - Apple proposed 15% (10% and 5% for some programs) on 2026-08-13,
        and Epic opposes it [16].
      - The Supreme Court took a related question on 2026-06-30 (the
        contempt standard, No. 25-1311) [15].
    - **Google, US:** linking out has been allowed since the injunction's
      compliance date, 2025-10-29 [17].
      - External-link and alternative-billing programs started 2025-12-09
        [17].
      - Fees are reported from 2026-10-01: 10% on subscriptions through
        external links [18].
      - Whether those fees are lawful is open: Epic and Google withdrew
        their settlement on 2026-07-15 [19].

## Decision

1. **Stripe Checkout and the Customer Portal**, both hosted by Stripe.
   - Our site needs no scripts, and no card data reaches us.
   - The desktop app opens Checkout in the browser (phase 6b); the
     website comes later.
   - Phones keep store billing. They show a plan bought with Stripe, but
     don't link out to buy.
2. **Stripe is the seller, through Managed Payments** (2026-10-27).
   - Every Checkout Session asks for it (`managed_payments[enabled]=true`).
   - **Stripe files the tax:** it calculates, collects, registers for,
     files and pays sales tax and VAT (and GST) on these sales in every
     country it covers, the US, the EU and the UK included. The studio
     registers and files nothing for them, and Stripe Tax isn't used.
     Lightning Studio LLC receives the payouts, after the tax and
     Stripe's fees.
   - Stripe also handles fraud, disputes and payment support (Link).
     Refunds stay ours to give too, through support@mycamstead.com.
   - **The setting:** `STRIPE_MANAGED_PAYMENTS=false` (template
     `StripeManagedPayments`) makes Lightning Studio LLC the seller,
     with Stripe Tax unless `STRIPE_AUTOMATIC_TAX=false`. It is for a
     sandbox or an account without Managed Payments, not for live sales.
     It sends `managed_payments[enabled]=false` outright, since Stripe
     may have it on by default.
   - **Statements:** Stripe sets them, `LINK.COM* …`. `LIGHTNING STUDIO*
     CAMSTEAD` can't be had.
     - A statement holds 22 characters, so "LIGHTNING STUDIO" can't be
       the prefix.
     - Managed Payments refuses a suffix.
     - Without Managed Payments, one-time payments read
       `LIGHTNING ST* CAMSTEAD` (the suffix), and subscriptions read the
       products' `statement_descriptor`, `CAMSTEAD`.
3. **EU and UK:** settled by 2. Stripe sells to buyers everywhere it
   covers, with no Radar rule and no OSS or UK registration of ours. Where
   it doesn't cover the tax, the seller is responsible [21]; nothing is sold there until that's decided.
4. **The catalogue is Stripe Prices whose `lookup_key` is our product
   id** (`contracts/plans.md`), made by
   `cloud/infra/stores/stripe_plans.sh`, each product with the eligible
   tax code `txcd_10103000`:
   - `plus.monthly` ($2.49) and `plus.yearly`, subscriptions. The free
     month is `trial_period_days: 30` on the session, only for an account
     that never had Plus or Lifetime Plus in any store;
   - `relay.extra.25`, `.50` and `.100`, monthly subscriptions;
   - `plus.lifetime` and `plus.lifetime.founder`, one-time. The cloud
     sells whichever `GET /v1/plans/offer` names;
   - `relay.topup.10`, one-time.

   Cloud recording tiers come later.
5. **The cloud decides, as for the stores** (`contracts/purchases.md` →
   Stripe):
   - **Rows:** `StoreName::Stripe`, keyed by the subscription id
     (`sub_…`) or the payment intent (`pi_…`).
   - **The account:** the session's `client_reference_id`, and
     `accountId` in the metadata of the session, the subscription and
     the payment intent.
   - **Events:** every webhook event is signed, re-reads its object from
     Stripe and counts once (by event id). Events late, repeated or out
     of order can't roll anything back. Managed Payments doesn't change
     them; Stripe's own refunds and dispute decisions arrive the same way.
   - **States:**
     - `trialing` → trial, `active` → active;
     - `past_due` → grace, `unpaid` → hold;
     - `canceled` and `incomplete_expired` → expired;
     - a full refund or a formal dispute → refunded, back if the dispute
       is won.
   - **One plan at a time:**
     - Plus or Extra relay renewing in another store: `409
       plan_elsewhere`.
     - Renewing through Stripe already: `409 conflict` (the portal
       changes it).
     - An account with Plus from Apple and from Stripe shows the one
       that runs longest.
   - **The wire:** `store: "stripe"`. Apps from before this read it as
     `null` and still show the plan.
6. **Self-hosting sells nothing:** the helper answers `404` to every
   purchase route.
7. **The desktop app (phase 6b)** buys through Checkout in the browser
   and waits ("Finish in your browser") until the cloud shows the
   purchase. It asks again when `camstead://plans` opens it (the links
   on mycamstead.com/plus/done, /plus/canceled with `?checkout=canceled`,
   and /plus, the portal's return) or its window comes forward.
   - Restore is Refresh there, and Manage opens the portal.
   - Prices are the catalogue's US prices, in the app, until the cloud
     sends them (`contracts/purchases.md` → Stripe → Later). Checkout
     shows the buyer's own currency and tax.
   - Cloud recording tiers stay unsold on a computer.
   - A phone shows a Stripe plan's status with "Change or cancel on your
     computer", and no link or Switch.

## Consequences

- **Dev runs on a Stripe sandbox** (2026-10-27): the catalogue, the dev
  webhook and SSM `/camstead/dev/stripe/*`, Managed Payments on.
- **Live since 2026-12-16:** Managed Payments ready, a restricted key and the
  webhook secret in SSM `/camstead/prod/stripe/*`, the live catalogue (all
  sixteen prices) and webhook, and the default Customer Portal letting
  buyers switch among Plus and the four bundles (upgrades prorated and
  invoiced at once; downgrades, shorter periods and cancellations at the
  period's end). The portal and its legal links are the Stripe account's,
  which other products of the company share.
- **Small prices cost more on Stripe than in the stores**, more so with
  Managed Payments.
- **Stripe (Link) holds the buyer's name, email, address and card**, as the
  seller. We keep only the Stripe customer id per account and the subscription
  and payment ids. The terms and privacy policy name Stripe as the seller of
  these purchases.
- **The company's account:** Camstead's webhook may receive events that aren't
  Camstead's; it acknowledges and ignores them (Camstead re-reads the object
  and finds no product of ours). The cloud's dev key is the sandbox's secret
  key; live gets a restricted key.
- **Deleting a Camstead account doesn't cancel a Stripe subscription**, just
  as with Apple and Google.
  - Buyers manage it at link.com, or through the portal's login link.
  - The deletion screen (6b) says so.
  - Cancelling from the purge hook is a later decision.
- **Not in v1:** buying on the website itself (it needs a cloud-rendered
  sign-in page), and cloud recording tiers.

## Sources (accessed 2026-10-26 unless dated)

1. docs.stripe.com/payments/managed-payments (2026-10-27)
2. docs.stripe.com/payments/managed-payments/eligibility (2026-10-27)
3. support.stripe.com/questions/managed-payments-pricing; stripe.com/pricing (2026-10-27)
4. docs.stripe.com/changelog/dahlia/2026-04-22/managed-payments
5. stripe.com/tax/pricing
6. docs.stripe.com/tax/filing; docs.stripe.com/tax/registering
7. stripe.com/pricing
8. stripe.com/billing/pricing
9. vat-one-stop-shop.ec.europa.eu/one-stop-shop_en
10. vat-one-stop-shop.ec.europa.eu/one-stop-shop/declare-and-pay-oss_en
11. gov.uk/register-for-vat; gov.uk VAT Notice 700/1 (updated 2026-08-05)
12. avalara.com, "States eliminating economic nexus transaction thresholds" (2026-08-03)
13. floridarevenue.com/TaxLaw/Documents/16A-014.pdf (2016-08-08)
14. docs.stripe.com/payments/collect-addresses; docs.stripe.com/radar/rules
15. fenwick.com, "Ninth Circuit largely upholds ruling in Epic v. Apple" (2025-12-22); Apple's 10-Q for the quarter to 2026-06-27 (sec.gov)
16. techcrunch.com, "Apple proposes to take a 15% cut of purchases made outside the App Store" (2026-08-14); 9to5mac.com (2026-08-11)
17. support.google.com/googleplay/android-developer/answer/15582165 (update 2026-10-21)
18. support.google.com/googleplay/android-developer/answer/16470497
19. appcharge.com, "Epic v. Google: the settlement is off the table" (2026-07-16)
20. docs.stripe.com/payments/managed-payments/how-it-works (2026-10-27)
21. docs.stripe.com/payments/managed-payments/tax-compliance (2026-10-27)
22. docs.stripe.com/customer-management (2026-10-27)
23. docs.stripe.com/payments/managed-payments/update-checkout (2026-10-27)
24. docs.stripe.com/payments/managed-payments/set-up; docs.stripe.com/api/checkout/sessions/create?api-version=2026-09-30.endive (2026-10-27)

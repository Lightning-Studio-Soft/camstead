# Purchases checked by our cloud

## Context

ADR 0016 sells Plus, Lifetime Plus, Extra relay and relay top-ups
through in-app purchase, with the account id on every purchase and
receipts checked on our servers, without RevenueCat. ADR 0014 keeps
entitlements on the account, so a reinstall or a new phone restores them.


## Decision

1. **A `camstead-commerce` crate**, behind a new
   `commerce-api` Lambda and table (`camstead-commerce-{env}`). Hosted
   only; the self-hosted helper stays free for everyone. Contract:
   `contracts/purchases.md`.
2. **The cloud checks everything itself.**
   - Apple: StoreKit 2 signed transactions and Server Notifications V2,
     verified in-process (x5c chain to Apple Root CA G3, bundle id,
     environment; production also takes sandbox). The App Store Server
     API, with an In-App Purchase key, fills in a subscription's status
     and finds missed refunds on restore.
   - Google: the Play Developer API (subscriptionsv2, products), then the
     cloud acknowledges and consumes. Real-time developer notifications
     arrive by Pub/Sub push, with its OIDC token checked.
3. **One account holds a purchase.** The first account to send it holds
   it; the app passes the account id as `appAccountToken` /
   `obfuscatedAccountId`. "Restore purchases" moves subscriptions and
   Lifetime Plus to the signed-in account; top-ups stay where credited.
   A notification binds a purchase the app never sent only to an account
   that exists in that environment (Play notifies dev and prod alike).
4. **Rows, not flags.** Each store purchase is a row; the entitlements are
   computed when read (trial, grace, hold, expired, refunded), so expiry
   needs no job. Data older than a row's never rolls it back; the store's
   current state (Play reads, Apple notifications) sets the expiry, a
   transaction the app kept only extends it.
5. **Relay.** A linked hub gets its owner's monthly relay (plan + Extra
   relay), then the account's top-ups, shared by its hubs. The hourly
   pass charges top-ups for what a hub used past its monthly amount, as
   a target per hub and month (never twice; given back when the monthly
   amount grows). Allowances are read live, so a purchase lifts `limited`
   on the next request; the hub re-asks a blocking status after 60 s.
6. **Lifetime Founder:** a counter in the table; open while under 1,000
   sales and 90 days from SSM `plans/launch_at` (else the first sale).
7. **Local fake store** (`fake:` purchases, `/_local/store/notify`, Xcode
   StoreKit testing) only with `CAMSTEAD_DEV=1`.

## Consequences

- No third party sees purchases, and no revenue share beyond the stores'. We
  own the edge cases RevenueCat would hide; the tests cover the lifecycles
  with signed data shaped like Apple's and a mocked Play API.
- Real store purchases need setting up in the stores first: agreements,
  products, the In-App Purchase key, the Play service account and Pub/Sub.
  Until then the routes answer `400`/`502` for real purchases.
- Hub linking (`HubOwners`) and cloud recording (`recording.tier.*`) plug into
  the same crate: `wiring::hub_owners`, and a new product kind.

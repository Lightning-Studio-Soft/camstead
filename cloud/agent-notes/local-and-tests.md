# The local server and tests
Read before running or changing the local server (`make local`) and its `/_local` routes, the e2e tests, the DynamoDB Local integration tests, or relay QA.

## Local-only routes

Local-only routes (only with `CAMSTEAD_DEV=1`; never expose them, they mint
identity tokens and show sign-in codes): `/_local/outbox?email=`,
`/_local/jwks`, `/_local/id-token`, `/_local/fcm/sent` (GET/DELETE),
`/_local/clock` (GET/POST `{addSeconds}`/DELETE), `/_local/relay/poll`
(POST: a relay metering pass now), `/_local/hubs/owner` (POST `{hubId,
accountId|null}`: link a hub by hand for the relay allowance, over hub
linking's records), `/_local/store/notify` (the fake store's
notifications, contracts/purchases.md), `/_local/stripe/pay`, `/event`,
`/resend` (POST) and `/_local/stripe/checkout/{id}`, `/_local/stripe/portal`
(GET: the fake Stripe, ADR 0110, contracts/purchases.md → Local
development), `/_local/entitlements` (POST
`{email | accountId, plan: plus|free|expired}`: an account's plan set by
hand, over its purchases, which homes and the relay's alert limits read;
kept in memory until the server restarts), `/_local/home-mail?email=` (the
homes emails: camera taken over, join request), `/_local/recording/sweep`
(POST: the cloud recording sweep now; with `RECORDING_S3_ENDPOINT`, a local
S3 server or `memory`, plus `RECORDING_S3_BUCKET`, `_KEY`, `_SECRET`). Always on: `/health`,
WebSockets `/v1/hub` and `/v1/device`.

Purchases on the local server (fake store, Xcode's StoreKit testing, the
real stores' keys in files): `cloud/agent-notes/purchases.md`.

**The browser sign-in on the local server** (ADR 0111): on by default, its
clients `local-google-browser` and `local.camstead.signin`
(`BROWSER_GOOGLE_CLIENT_ID`, `BROWSER_APPLE_SERVICES_ID`; empty turns one
off), its origin `LOCAL_BASE_URL` (`http://127.0.0.1:$PORT`). Nothing
real signs in: mint the ID token with `/_local/id-token` and `aud` set to
the client and `nonce` to the page's (`data-nonce` on Google's page, the
`nonce` of Apple's address), then post it as the page or Apple would
(`e2e/tests/auth.rs` `local_only_browser_sign_in_google_and_apple`; the
app's journey, `app/agent-notes/testing.md` "Journeys").

## Relay QA on the local server

Relay QA on the local server (`make local`, contracts/relay.md):
`RELAY_COTURN_URLS=turn:<host>:3478?transport=udp RELAY_COTURN_SECRET=<coturn
static-auth-secret>` hands out coturn credentials (username
`<expiry>:<hubId>`); `RELAY_USAGE_FILE=usage.json` (`{"<hubId>": bytes}`,
re-read every pass) fakes usage; `RELAY_POLL_SECS` (120) and
`RELAY_BUDGET_USD` (50) tune the pass; `CLOUDFLARE_TURN_FILE` (the SSM JSON)
uses real Cloudflare instead. Write the file, `POST /_local/relay/poll`, ask
again: from 800,000,000 bytes `warning`, from 1,000,000,000 `limited`, from
1,100,000,000 no TURN; a month over 2,000 GB in all (over $50) is `paused`.
`make e2e` runs the server this way.

## Traps: tests and DynamoDB Local

- DynamoDB Local on :8000 may already be another project's instance; that's
  fine (tables are `camstead-*-<suffix>`), but `make ddb-stop` stops it for
  that project too.
- **DynamoDB Local writes `dynamodb-local-metadata.json` into its working
  directory**; `make ddb-local` starts it from its install directory so the
  file never lands in the repo.
- `camstead-aws` enables its own `test-util` feature (isolated DynamoDB Local
  tables) for its integration tests through a dev-dependency on itself (`path
  = "."`).
- e2e tests in one binary share the local server's clock. A test that moves it
  (`api.wait`) or relies on a short window must hold `api.exclusive_clock()`,
  or a parallel test's jump breaks it (seen: the refresh grace check got
  `401`).
- **Never move the e2e server's clock by days** (2026-10-12): every access
  token a parallel test holds expires with the jump, and later binaries run on
  the moved clock (the relay's month changes). The homes e2e tests a 30-day
  expiry by uploading an alert 30 days minus 5 s old and moving 6 s; the
  boundary itself is unit-tested with `FakeClock`.
- **Against deployed envs, a made-up FCM token answers `invalid_token`** (real
  FCM), not `sent` (the local fake). The e2e relay test expects that.

# Cloud services: wire details and traps
Read before changing accounts and tokens, the rendezvous, the push relay, relay ICE and metering, homes or cloud recording. Each section adds to its contract in `contracts/`: what only the code states.

## Accounts and tokens

Accounts and sessions are Camstead's own (`crates/auth`, ADR 0002).

- jsonwebtoken 11 picks its crypto backend from features. Only `aws_lc_rs`
  is enabled; if a dependency also turns on `rust_crypto` it **panics at the
  first sign/verify**. Check `cargo tree -e features -i jsonwebtoken`.
- aws-lc-rs `RsaKeyPair::from_der` wants PKCS#1; its key generation exports
  PKCS#8. Wrap PKCS#8 in a `PRIVATE KEY` PEM and use
  `EncodingKey::from_rsa_pem` (see `local/src/fake_idp.rs`).
- A refresh presented inside the 30 s grace window returns the *same* new
  secret, so two racing requests end up with one valid token. Any older
  secret ends the session.
- Ending a session deletes its item (sign-out, another phone's, reuse):
  no marker is needed, since a refresh for a missing session is
  `session_revoked` and the rotation's update is conditional on the
  stored secret.
- Account deletion purges homes items through `AccountHooks`, so the auth
  Lambda's policy on the hubs table must cover them: "Homes" below.
- **A computer's browser sign-in** (ADR 0111, `crates/auth/src/browser.rs`,
  contracts/accounts.md → "Signing in on a computer"): the cloud serves
  Google's page (Google Identity Services, the web client) or redirects to
  Apple's (the Services ID, `form_post` back), verifies the ID token with a
  verifier whose only audience is that client and the nonce of a sealed
  ticket, and hands the app's loopback port a one-time code it swaps with
  its PKCE verifier. Each provider is on when its client is named
  (`BROWSER_GOOGLE_CLIENT_ID`, `BROWSER_APPLE_SERVICES_ID`; template
  `BrowserGoogleClientId`, `BrowserAppleServicesId`), Apple also needs
  `BROWSER_ORIGIN` (the API's custom domain). The ticket's HMAC key is
  derived from `auth/otp_pepper`: changing the pepper ends open tickets,
  nothing else. Codes: identity table `BROWSER#<sha256(code)>`, 2 minutes,
  taken by a conditional delete. Apple's web code is exchanged as the
  Services ID; the profile keeps `appleRefreshClient` so deletion revokes
  as the same client. The page strings: `crates/auth/browser/en.json`.

## Traps: the browser sign-in

- **Google's button needs inline styles:** with `style-src` by hash only
  (as Google's CSP list suggests), Chromium refused Google's script's
  inline styles and the button fell apart. Google's page allows
  `'unsafe-inline'` styles (no hash beside it: browsers then ignore
  `'unsafe-inline'`); scripts stay its own by hash and Google's. Look at
  the page in Chromium after any CSP change
  (`docs/qa/2026-10-27-browser-sign-in/browser/shots.sh`, its
  `console.txt`).
- **Never only redirect where the app says:** the hand-off's host is
  always `127.0.0.1` and its port and state come from the sealed ticket;
  there is no address parameter. Keep it that way (no open redirect).
- **The ticket isn't single use** (it's stateless); each use needs a new
  ID token with its nonce, and each code its verifier, so a replay gets
  nothing.

## Rendezvous

`contracts/signaling.md` covers the rendezvous `?role=` query, the 2 s
ping-for-challenge rule and every error code. Details only the code states:

- `rate_limited` is sent once per one-second window, later frames in it are
  dropped; `replaced` means a newer connection for the same hub won and
  this one is closed. The AWS Lambda also async-invokes itself after
  `$connect` to push the challenge.
- **Hosted, the rendezvous lives on its own endpoint** (API Gateway WebSocket
  stage URL, no paths). Clients get it from `GET /v1/helper`, never by
  appending `/v1/hub` to the API URL. The relay Lambda's `RENDEZVOUS_URL`
  (template) is the stage or custom-domain URL.
- **A custom domain's rendezvous URL has no path** (2026-10-11):
  `wss://rendezvous.mycamstead.com` maps the stage at the root, and API
  Gateway's front end refuses `GET ?role=hub` (no `/`) with a bare 400
  (`Server: awselb/2.0`). Rust's WebSocket client sends the path as it is.
  Clients put `/` before `?role=` (hub `hub_role`, app `discoverRendezvous`).
  Test with a real client, not curl, which adds the `/` itself. Dev's
  execute-api URL ends in `/v1`, so dev never shows it. A brand-new custom
  domain also answers 400 for its first few minutes.
- **Plan notices** (`contracts/homes.md` §9): every entitlement change in
  `Commerce` goes through `Commerce::plan_changed` → `PlanNotices`. On AWS
  that async-invokes the rendezvous Lambda (`{"camsteadRv":"plan",
  "accountId","endpoint"}`; commerce's `RV_MANAGEMENT_ENDPOINT` is the
  WebSocket stage's execute-api URL), which reads the account's
  `ACCT#<id>/HOME#…` links (Query, `ACCT#*` only) and posts `{"type":"plan"}`
  to each connected hub (`Rendezvous::notify_plan`; 10 a minute per hub,
  `RL#rvn#<hubId>#<minute>` on the connections table). Only the rendezvous
  function holds ManageConnections. Locally the server calls the engine
  directly. Failures are logged and never fail the purchase.

## Push relay

`contracts/push.md` covers every error code and the push signature
(`camstead-push:<timestamp>:<hex sha256(body)>`; hubs and tests build it
with `camstead_domain::push::push_signing_input`). Details only the code
states:

- `401 bad_signature` for any key, signature or timestamp problem; an
  identical body from the same hub within 7 days gets the stored answer
  whatever its timestamp, and nothing is re-sent; `429` + `Retry-After`
  when no message fits the limits. FCM message: Android data-only
  (`data.v`, `data.ciphertext`), iOS alert "Camstead" +
  `mutable-content: 1`; collapse key → `collapse_key` / `apns-collapse-id`.
- Camera alert channels expire 400 days after their last use
  (`alerts::KEEP_SECS`): a `PUT` (the hub in the app, daily while open) or
  the camera's post moves the item's `ttl` on, at most once a day. Never
  shorten it towards a normal absence: the camera can't tell anyone its
  address stopped working.
- Camera alerts (`contracts/alerts.md`) parse and encrypt with the hub's
  `camstead-alerts` crate: a change there changes the relay Lambda (run
  `make check` here too, and deploy).
- **Against deployed envs, a made-up FCM token answers `invalid_token`**
  (real FCM), not `sent` (the local fake). The e2e relay test expects
  that.

## Relay ICE and metering

`contracts/relay.md` (ADR 0015), `crates/metering`.

- Relay ICE (`metering::ice`): signed exactly like push
  (`relay::hub_auth::verify`, shared); the per-hub limit counts every
  signed request; `Cache-Control: no-store`; times carry milliseconds
  (`domain::relay::millis`) so answers match the fixtures byte for byte.
- **The pass** (`metering::poller`, every 2 minutes) reads the whole account
  in one GraphQL request (`UsageSource::account`): a total without
  dimensions, and each `customIdentifier`'s sum, heaviest first, at most
  10,000 rows. The budget guard uses the total, never the stored rows. A
  full page doesn't speak for the hubs it leaves out: those are read alone.
  Keep it so: nothing a hub chooses (its id, how many there are) may decide
  whether it's read.
- **Free relay fails closed, paid doesn't** (`ice::unmetered`): `RELAY#METER`
  holds when every hub was last read, and past 2 hours free homes are
  `paused`. A test or a QA run that moves the clock runs a pass first
  (`POST /_local/relay/poll`).
- **A hub's identifier is `usage::tag`**: Cloudflare takes at most 32 ASCII
  characters (docs of 2026-12-14) and a hub id has 36, so it's the id
  without dashes. `usage::tags` also looks under the whole id and its first
  32 characters, for credentials issued before. If a home's usage stays 0
  while video goes through the relay, look at `unattributed_bytes` in the
  pass's log line: relayed under an identifier of no known hub.
- **Cloudflare's GraphQL quota is 300 queries per 5 minutes per token**, and
  the account request counts as two. A pass reads at most
  `Poller::max_reads` (90) hubs alone, so three passes fit. Shorten the
  schedule (`template.yaml`) and that number goes down with it.
- Testing the pass on the local server (coturn, a usage file):
  `cloud/agent-notes/local-and-tests.md` "Relay QA on the local server".

## Homes

`contracts/homes.md` (ADR 0028), `crates/homes`.

- Every hub-signed route uses `hub_auth::verify` except `POST
  /v1/homes/link`, which checks the signature with the body's `publicKey`
  first and then registers it (trust on first use, like the rendezvous'
  hello; another key → `401 bad_signature`). Link, member, rejoin and ask
  tokens are EdDSA JWTs from the auth `KeySet` (`typ` `link+jwt` /
  `member+jwt` / `rejoin+jwt` / `ask+jwt`), so a linked hub pins `/.well-known/jwks.json`'s keys. `PUT
  /v1/homes/link` on an unlinked hub is `404` with code `not_linked` (as
  the contract words it); backups and history answer `409 not_linked`.
- Members (ADR 0126) are which accounts belong to a hub, never what they may
  do: the hub says so again with every `PUT /v1/homes/link` (`members`), and
  the store drops the others. Without the field (an older hub) nobody is
  dropped. Unlinking a hub, moving it to another account or deleting an
  account forgets them.
- Requests to join a whole home (ADR 0127) are join records with `home` set and
  no camera. The owner's app answers them (`claims::owner_invite`), never a hub
  (`for_hub` hides them), and `GET /v1/me/join-requests` lists them only with
  `homes=1`.
- Plans: backups need `hubBackup`, settings `settingsSync`, history
  `alertHistoryDays` > 0, each with `Entitlements::is_paid()`. A backup's
  `restorableUntil` is null while paid (or on `hold`), then 90 × 86,400 s
  after the later of when the account was last seen paid and the end of
  the last period; an unlinked hub's, 90 days after the unlinking at most.
  `backup::settle` decides it, for reads and for the daily
  **homes sweep** (`sweep.rs`, in the `recording-sweep` Lambda, with or
  without R2; `POST /_local/homes/sweep`), which lists `BACKUP#INDEX`,
  refreshes the seen date and deletes what's past it. Both write only if
  the backup's `stamp` is the one they read, so an upload meanwhile wins.
  Keep that when adding a date to `BackupRecord`: put it in `stamp()`.
  History keeps each entry `alertHistoryDays` from its own `at`
  (entries already older aren't stored; more than 5 min ahead is `400`).
  Any Ed25519 key can register a hub and link it, so history uploads
  have daily quotas in entries (`HomesLimits::history_per_*`, `RL#`
  counters `history_hub` then `history_acct`, a UTC day): 500 a hub and
  1,000 an account free, 5,000 and 20,000 paid (the push relay's 500 and
  5,000 a hub), plus the route throttle in `template.yaml`. Guests get
  `403` on link tickets, so they never own a hub.
- Claims: a hub's own claim follows it (re-linked or unlinked); `reset:
  true` moves another account's claim (or releases it for an unlinked hub)
  and emails the previous owner; asking twice for a camera returns the
  pending request.
- **The hub setup email** (§8, ADR 0103; `hub_setup.rs`, `POST
  /v1/me/hub-setup-email`) goes only to `Accounts::email` (the profile's
  address, set only by a verified sign-in) and never reads the request
  body, so no caller can choose the recipient, the link
  (`mail::HUB_SETUP_URL`) or a word of it. Limits (`HomesLimits`): 20 an
  hour per source address first, then `409 no_email`, then 3 a UTC day
  per account (the `RL#` window is the day since the epoch, so
  `Retry-After` runs to midnight UTC). Logs carry the account id and
  `mask_email` only. Deployed e2e checks only `401` and a guest's `409`:
  sending to an e2e address (`.test`) would bounce at SES.
- **Hidden Apple addresses** (`…@privaterelay.appleid.com`) receive these
  emails only once `no-reply@mycamstead.com` (or the domain) is registered
  under Sign in with Apple's email sources in the Apple Developer portal;
  until then Apple's relay drops them.
- **Account deletion touches the hubs table** (homes purge through
  `AccountHooks`): the auth Lambda has Get/Query/Delete there, limited to
  `HUB#`, `ACCT#`, `CLAIM#`, `JOIN#`, `SET#`, `ALERT#`, `BACKUP#INDEX` (and
  recording's and AI's) keys. Alert history is too much for its 10 s: the
  hook only queues the streams (`HIST#PURGE`), and the hourly
  `{"only":"purges"}` run deletes them. A new homes item
  prefix that a purge deletes needs adding to that policy too.
- **A hub's owner is a `HUB#…/OWNER` read on the hubs table** (homes): the
  relay API, the relay meter (alert limits, the paid relay) and the homes
  API need GetItem on `HUB#*` there, and the purchases' `ACCT#*` reads on
  the commerce table for the owner's plan.
- **A route in a router needs its `HttpApi` event in `template.yaml`**, or
  the deployed API answers API Gateway's `404 {"message":"Not Found"}`
  while the local server serves it (`GET /v1/homes/plan` was missing until
  2026-12-14). `crates/wiring/tests/template_routes.rs` checks both ways.

## Cloud AI

`crates/ai` (hosted only, ADRs 0116 and 0123, `contracts/ai.md`); its items
are listed at the top of `src/ddb.rs`.

- **The day's limits come from the entitlements**, not a constant:
  `AiLimits::of` (`domain/src/ai.rs`) reads `aiEventsPerDay` and
  `aiQuestionsPerDay`, and the spend ceiling of the plan that gives as many
  questions. So a sandbox purchase's caps (20 descriptions, at most 50
  questions and $0.30) hold here too. A plan's numbers are
  `AiLimits::CLOUD_AI` and `AiLimits::MAX`, nowhere else.
- **Busy kinds** (`busy_kind`: vehicle, motion, sound) use at most 60 % of
  the day's descriptions and spend, from `kind` alone, so it works for older
  hubs. `DayUsage::allows` is the rule; `ddb.rs` says the same as a
  condition on `busyDescribed` and `busyNanoUsd`: change both together
  (`tests/ddb_usage.rs`, `make test-integration`).
- **`also` and `skipped`** are stored on the described event. A caption is
  returned for each `also` id but counts once in summaries, Ask and usage;
  `skipped` adds to their totals as "not described".
- **Cloud AI Max is `tier: "ai"` with `max: true` on the wire.** Apps up to
  1.0.6 read an unknown tier as no bundle at all (`CloudTier.parse`), so a
  new name would have hidden a paid plan. In Rust it's `CloudTier::AiMax`;
  a document that stores a tier keeps `CloudTier::named()`.

## Cloud recording

`contracts/recording.md` (ADR 0029), `crates/recording`.

- **`recording` in the entitlements comes through a hook.** `commerce`
  can't depend on `recording` (which reads purchases), so
  `Commerce::recording` is a `OnceLock<RecordingView>` the wiring sets
  (`attach_recording`, and `LocalRecording` locally). Without it the
  entitlements answer `{ "cameras": [] }`. The relay allowance reads
  `Commerce::purchased` (no recording read on every ICE request).
- **The cloud recording types are the hub's.** `camstead_domain::recording`
  re-exports `camstead_core::recording` (stream plans, usage, the hub's
  answer, the storage layout): a change there changes the relay Lambda
  and the hub at once, like the alerts crate ("Push relay").
- **The daily sweep measures every account that stores clips**
  (`Sweeper::measure`, `AccountRecording::stored_prefixes`): the bundle's
  folders against its cap, the per-camera plans' against what their prices
  pay for (`plans.rs` `decide_own`: warned at 130 %, uploads stopped at
  200 %, never thinned). A stopped camera is `ended` to hubs and apps, a
  state they all know.
- The FTPS ingest's host: `cloud/agent-notes/infra.md`.
- **Deleting the account deletes its clips through a queue.**
  `RecordingHooks::purge` only queues the account's camera folders
  (`REC#PURGE/<accountId>`, `hooks::clip_prefixes`); `Sweeper::run_purges`
  (the hourly `{"only":"purges"}` event, and first in `run_once`) deletes
  them through `bucket::delete_all` and keeps what failed queued. A new
  kind of clip folder must be under `r<d>/<hubId>/<cameraId>/` or the purge
  won't find it; `hooks::queued_hub` refuses anything that isn't exactly
  one camera's folder. The sweep reads `HUB#<id>/OWNER` (its IAM allows
  `HUB#*` reads for that).

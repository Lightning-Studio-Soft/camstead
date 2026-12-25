# Cloud layout: crates, tables and SSM
Read when looking for the crate or folder that holds something, or before adding a crate, a Lambda, a DynamoDB item or an SSM parameter.

## Crates and folders

```
Cargo.toml          workspace, edition 2024, [workspace.dependencies] pins
rust-toolchain.toml 1.98.1 (+ aarch64-unknown-linux-gnu)
template.yaml       SAM: HTTP API (auth, relay, homes, turn) + WebSocket API (rendezvous) + relay-meter (every 2 minutes) + tables
Makefile            check, ddb-local, test-integration, local, e2e, build; deploy/ssm-init are a maintainer's
crates/        AWS-free (ADR 0026, tools/aws-free-paths): domain, platform,
               rendezvous, relay, and selfhost/ build the self-hosted helper
               with no AWS SDK (tools/check_aws_free.sh, in `make check`).
  domain/      wire types: auth, rendezvous frames, push, relay (IceConfig), turn (serde, camelCase)
  platform/    Router/App, ApiError, Clock/FakeClock, EdDSA jwt + auth::require,
               ed25519 (hub signatures), Env, rate_limit (hit/take over a
               `Counters` store) and idempotency (over a `Replies` store;
               memory ones for the helper), ids, i18n/locale, logging,
               AccountHooks
  auth/        accounts + sessions: /v1/auth/*, /v1/me*, JWKS
  rendezvous/  engine (protocol) + Registry/Outbox/HubKeys traits;
               memory registry, File/Memory hub keys; `local` feature = axum
               WS adapter; testing.rs = recording outbox + protocol scenarios
               every registry must pass
  relay/       POST /v1/relay/push (hub-signed, rate-limited, FCM HTTP v1),
               hub_auth (the hub signature check every hub-signed route uses),
               TurnProvider + CoturnRest, GET /v1/turn (STUN only in our cloud),
               alerts (contracts/alerts.md: /v1/alerts/channels and the
               cameras' own posts, /v1/alerts/in/{id}/{secret}; parsing and
               push encryption from hub/crates/camstead-alerts) + alert_store
               and pictures (file for the helper, memory); push and pictures
               take a hub's alert limits from its owner's plan (`plans`
               field: HubPlans; None in the helper = free limits)
  plans/       EntitlementSource + HubOwners (contracts/plans.md), memory
               versions, HubPlans (hub → owner → entitlements, cached 60 s)
  homes/       contracts/homes.md: hub links + members (ADR 0126) + rejoin
               tokens, camera claims +
               join requests, sealed backups, settings sync, alert history,
               the hub setup email (hub_setup.rs, §8, ADR 0103);
               HomeStore (memory; testing.rs = scenarios every store passes),
               Accounts (owner emails), HomeMail (+ FakeHomeMail), tokens
               (link/member/rejoin/ask JWTs from the auth KeySet), HomesHooks (purge)
  aws/         everything that only runs on AWS (ADR 0026). config
               (Tables, cached SSM, ssm_prefix), context::Shared, ddb helpers
               (+ `test-util`: isolated DynamoDB Local tables), lambda (HTTP API
               adapter), DynamoDB stores for the open traits (DdbCounters,
               DdbReplies, DdbHubKeys, DdbRegistry, DdbAlertChannels,
               DdbPictures, DdbHomes; `rate_limiter()`, `idempotency()`),
               DdbAccounts (profile emails, read only), SesHomeMail,
               rendezvous_ws (API Gateway WebSocket Lambda adapter)
  metering/    hosted only: POST /v1/relay/ice (ADR 0015, relay.md),
               status rules, Allowances (month-aware; `settle` charges
               top-ups in the metering pass), store (RELAY# items), usage sources
               (Cloudflare GraphQL, file, fake), CloudflareTurn, FakeTurn, Poller
  commerce/    hosted only (ADR 0027, contracts/purchases.md):
               catalog, rows (entitlements computed on read), store
               (DdbCommerce/MemoryCommerce), purchases (Commerce: bind,
               restore, apply, notifications), apple (StoreKit 2 JWS, Server
               Notifications V2, App Store Server API), google (Play
               Developer API, RTDN + Pub/Sub OIDC), stripe (ADR 0110:
               HttpStripe, webhook signatures, Checkout, the portal,
               re-reading events), allowances
               (AccountAllowances, CommerceEntitlements), hooks, fakes (and
               FakeStripe, /_local/stripe/*),
               testing (`test-util`: an Apple-shaped test chain + signer);
               `Kind::Recording` (the 28 `recording.tier.<cents>`) and the
               `RecordingView` hook that fills `recording`
  recording/   hosted only (ADR 0029, contracts/recording.md): plans (an
               account's document and the budget rules, pure), service
               (read-decide-save, the hub's answer), routes (/v1/recording*,
               POST /v1/recording/hub), minter (R2 temporary credentials;
               StaticMinter for the local S3), bucket (prefix deletes),
               store (REC# items), subscriptions (CommerceSubscriptions),
               sweep (daily)
  wiring/      THE place services are assembled (AWS and local states, full_app;
               hub_owners() reads hub linking's records, entitlement_source_aws()
               the purchases)
functions/     thin Lambda binaries: auth-api, relay-api (also cloud recording), homes-api, relay-meter (every 2 minutes), recording-sweep (daily and hourly; also the homes sweep), commerce-api, rendezvous-ws, mail-forwarder (prod: support@ to the support inbox)
local/         camstead-cloud (dev server, all routes) and camstead-admin (signing keys)
selfhost/      camstead-helper: rendezvous + push relay without AWS (file hub keys,
               memory limits), Dockerfile, docker-compose (Caddy + coturn), README
e2e/           HTTP + WebSocket tests against a running server (local or dev)
infra/         ssm-init.sh (a maintainer); dns/, ftps/, ftps-lightsail/, site/ (Terraform)
               and stores/ (a maintainer's scripts): cloud/agent-notes/infra.md "Files in infra/"
tools/         env.sh (PATH, JDK, DynamoDB Local), lock.sh, setup.sh (installs JDK + DynamoDB Local)
```

## DynamoDB tables

| Table | Items |
|---|---|
| `camstead-identity-{env}` | `USER#`/`PROFILE` (with `appleRefreshClient` when Apple's token is a Services ID's, and `termsAccepted` + `termsAcceptedAt` once the terms are accepted), `IDP#…`/`IDP`, `SESSION#`/`SESSION` (gsi1 `USER#<uid>#SESSIONS`), `OTP#`, `BROWSER#<sha256(code)>`/`BROWSER` (a computer's one-time sign-in code, ADR 0111, ttl), `RL#` (also `browser_page`, `browser_return`, `browser_exchange`) |
| `camstead-hubs-{env}` | `HUB#<hubId>`/`KEY` (publicKey, trust on first use), `RL#push_*`, `RL#relay_ice*`, `IDEM#push#<hubId>#<sha256(body)>`, `RELAY#<yyyy-mm>`/`HUB#<hubId>` (usage) and `/MONTH` (budget guard), `RELAY#HUB#<hubId>`/`CRED#<expiry>#<username>` (issued TURN credentials, ttl), `ALERT#<channelId>`/`CH` (camera alert channels: `doc` JSON with the secret's and key's SHA-256, hub and camera ids, name, FCM targets; ttl) + `ALERT#HUB#<hubId>`/`<channelId>` (ttl), `RL#alerts_*`, `RL#hub_setup_email*` (the hub setup email, per account and per address); homes (`crates/aws/src/homes.rs`): `HUB#<hubId>`/`OWNER` (link) + `ACCT#<account>`/`HOME#<hubId>`, `LINKJTI#<jti>` (spent link tickets, ttl), `CLAIM#<hash>`/`CLAIM` + `ACCT#…`/`CLAIM#<hash>`, `JOIN#<id>`/`JOIN` + `ACCT#<owner and asker>`/`JOIN#<id>` (ttl a week after expiry), `HUB#<hubId>`/`BACKUP` (`sealed`, `stamp`) + `ACCT#…`/`BACKUP#<hubId>` + `BACKUP#INDEX`/`<hubId>` (every backup, for the sweep), `SET#<account>`/`SETTINGS` (`revision`), `HISTBIND#<stream>`/`HUB` + `HUB#<hubId>`/`STREAM#<stream>` (ttl), `HIST#PURGE`/`<stream>` (deleted accounts' history, for the hourly pass), `HIST#<stream>`/`<ms>#<id>` (ttl); cloud recording: `REC#<account>`/`PLANS` (`doc` JSON, `version` for conditional saves) and `REC#INDEX`/`<account>` (accounts with plans, for the sweep) |
| `camstead-connections-{env}` | AWS rendezvous only: `CONN#`, `HUB#`/`CONN`, `SESSION#`/`ROUTE`, route pointers, `RL#rvf#` (all with ttl) |
| `camstead-commerce-{env}` | `ACCT#<uid>`/`ENT#<store>#<originalId>` (entitlement rows), `/TOPUP` (balanceBytes), `/PURCH#<store>#<originalId>` (top-ups, credited once), `/CHARGE#<yyyy-mm>#<hubId>` (top-ups a hub's month used, ttl), `/STRIPE` (the account's Stripe customer), `TXN#<store>#<originalId>`/`TXN` (who holds a purchase; accountId absent once released), `EVT#stripe#<eventId>`/`EVT` (Stripe events handled, ttl 30 days), `FOUNDER`/`COUNT`, `RL#purchase*` |

A new homes item prefix that an account purge deletes, or a new reader of
a hub's owner, needs IAM in the template: `cloud/agent-notes/services.md`
"Homes".

## SSM parameters

SSM (`/camstead/{env}/…`): `auth/signing_keys`, `auth/otp_pepper`,
`e2e/email_code` (non-prod), `review/account`, `apple/signin` (optional),
`fcm/service_account`, `cloudflare/turn` (`{accountId, keyId, keyToken,
analyticsToken}`; absent = relay `unavailable`), `relay/budget_usd` (50),
`cloudflare/r2` (`{accountId, bucket, accessKeyId, secretAccessKey,
apiToken}`; absent = cloud recording `503 recording_unavailable`),
`ftps` (`{host, port, serverToken}`, `make ftps-ssm`; absent = both
`/v1/recording/ftps*` routes `404`), and for purchases (each optional; missing = that store feature off):
`apple/iap_key` (`{issuerId, keyId, privateKey}`, the In-App Purchase
key), `google/play_service_account`, `google/rtdn` (`{audience,
serviceAccountEmail}`), `plans/launch_at` (RFC 3339), `stripe/api_key` (a restricted key in prod, the sandbox's secret key in dev; absent = Stripe Checkout and the portal `502`) and `stripe/webhook_secret` (absent = Stripe's webhook `401`; ADR 0110). Cloud AI
(ADR 0116) needs `ai/enabled` reading `true` (anything else = off) and the
Claude API key, read from the parameter the template's `AnthropicKeyParameter`
names (`ANTHROPIC_KEY_PARAM` in `relay-api` and `ai-summary`): `make deploy`
passes `/camstead/<env>/anthropic/api_key`, the only key those Lambdas may
read, and stops when Cloud AI is on and that parameter is missing. The template's
`AppleAppId` (default the app's, `6821680528`) lets production App Store
data through.

Every secret is also listed in `docs/SECRETS.md` (root rule 10).

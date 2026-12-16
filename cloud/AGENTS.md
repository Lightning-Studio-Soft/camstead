# Agent Guide — `cloud/` (Rust on AWS Lambda, or one self-host binary)

Accounts, the rendezvous, the push relay, relay metering, homes, purchases
and cloud recording. One Cargo workspace, one SAM template, one stack per
environment (`camstead-cloud-{env}`), on Lambda + API Gateway + DynamoDB:
that is what we run, optimized for cost at scale. Everything also runs as
one binary (`camstead-cloud`) with all routes on one port, and self-hosters
get `camstead-helper` (`selfhost/`): the rendezvous and relay only, no AWS
or DynamoDB (ADR 0013).

This adds to the root `AGENTS.md`. Read `contracts/signaling.md`,
`contracts/push.md` and `docs/decisions/0002-cloud-auth-service.md`
first.

The rest is in `cloud/agent-notes/` (index at the end). **Before changing
an area, read its note's sections for your change**: list them with
`grep -n '^## ' cloud/agent-notes/<note>.md` and Read those line ranges.
Read the whole note when the change spans the area or you can't tell which
sections apply.

## Shape

`crates/`: `domain` (wire types), `platform` (Router, ApiError, Clock,
jwt, rate limits, idempotency), `auth`, `rendezvous`, `relay`, `plans` and
`homes` also build the self-hosted helper, so they stay AWS-free; `aws`
holds everything that only runs on AWS; `metering`, `commerce` and
`recording` are hosted only; `wiring` is THE place services are assembled.
`functions/`: thin Lambda binaries. `local/`: the dev server and
`camstead-admin`. `e2e/`: HTTP + WebSocket tests against a running server.
`infra/`: a maintainer's scripts and Terraform. Tables
`camstead-{identity,hubs,connections,commerce}-{env}`, SSM under
`/camstead/{env}/`. Every crate, item and parameter:
`cloud/agent-notes/layout.md`.

## Commands

```bash
tools/setup.sh                  # once: JDK 21 + DynamoDB Local in ~/.local/share
make check                      # fmt --check, clippy -D warnings, unit tests (no DynamoDB needed), AWS-free check
make deny                       # cargo deny check licenses (deny.toml; CI runs it too)
make ddb-local                  # DynamoDB Local on :8000 (tables are prefixed; make ddb-stop stops it)
make test-integration           # #[ignore]d tests that need DynamoDB Local
make local                      # camstead-cloud on :8787, CAMSTEAD_DEV=1 (fakes + /_local routes)
make e2e                        # e2e crate against a fresh local server on :8799 (E2E_PORT=… when another run uses it)
make e2e ENV=dev                # against deployed dev (after a deploy)
make build                      # arm64 zips: target/lambda/<fn>/bootstrap.zip
```

Deploys, DNS, the FTPS host, the website's hosting and the store scripts:
root rule 9 and the root `agent-notes/cloud-and-release.md`; the `dns-*`
and `ftps-*` targets in detail: `cloud/agent-notes/infra.md`.

## Rules

- Handlers are framework-agnostic `http::Request → http::Response` functions
  (platform `Router`), so the same code runs under Lambda and the local
  server. Lambda and AWS types stay in `functions/*` and `crates/aws`.
- **Nothing AWS in the helper's crates** (ADR 0026). A DynamoDB store or
  SSM read goes in `crates/aws` behind the crate's trait;
  `tools/check_aws_free.sh` fails `make check` otherwise.
- **The relay builds two hub crates by path** (`camstead-alerts`,
  `camstead-core`, `[workspace.dependencies]` entries `../hub/…`; ADR 0017),
  and `camstead_domain::recording` re-exports `camstead_core::recording`.
  A change there changes the relay Lambda and the hub at once: run `make
  check` here too, and deploy.
- No `unwrap()`/`expect()` outside tests and startup. Errors are `ApiError`
  with a short user-safe message; wire shape `{"error":{"code","message"}}`.
- Time comes from the injected `Clock`; tests use `FakeClock`, the local
  server an `OffsetClock` that e2e moves through `/_local/clock`.
- Access tokens are verified in-process (`platform::auth::require`).
  Issuer/audience: `JWT_ISSUER` / `JWT_AUDIENCE` (defaults
  `https://api.camstead.example` / `camstead-api`; a deploy sets its own).
- The rendezvous never reads or verifies envelopes; it only verifies the hub
  `hello` (Ed25519 over `camstead-rv-hub:<nonce>`). New protocol behaviour
  goes in `engine.rs` with a scenario in `testing.rs`, so it runs against
  both the memory and the DynamoDB registry.
- Logs are structured JSON in Lambda; never log tokens, keys, ciphertexts or
  full emails (`logging::mask_email`).
- `/_local/*` routes exist only with `CAMSTEAD_DEV=1`: never expose them,
  they mint identity tokens and show sign-in codes.
- AWS writes (deploy, SSM) are a maintainer's, except the `camstead-cloud-*`
  stacks agents may deploy with `AWS_PROFILE=<profile>` (root rule 9; prod
  only with a maintainer's OK, `CONFIRM_PROD=yes`, built from a clean tree).
  Other AWS changes: give the maintainer the exact commands.

## Traps

Each area's traps are in its note (`grep -n '^## ' cloud/agent-notes/*.md`).
By symptom:

- `ld.lld: undefined symbol:` with blank names (zig), or `unrecognized
  command-line option '-m64'` → `build-and-deploy.md` "Building the Lambdas".
- A panic at the first JWT sign/verify: a dependency turned on
  jsonwebtoken's `rust_crypto` (check `cargo tree -e features -i
  jsonwebtoken` when adding one) → `services.md` "Accounts and tokens".
- Ambiguity errors on `core`, "implementation of `FnOnce` is not general
  enough" → `build-and-deploy.md` "Traps: Rust compile errors".
- A bare 400 from the custom-domain rendezvous (`Server: awselb/2.0`) →
  `services.md` "Rendezvous".
- A home's relay usage stays 0, Cloudflare's GraphQL quota →
  `services.md` "Relay ICE and metering".
- A new homes item prefix, a new reader of a hub's owner (IAM on the hubs
  table) → `services.md` "Homes".
- A template default that never reached the stack, the shared SES rule
  set, building prod from a clean tree → `build-and-deploy.md` "Deploying".
- e2e: a `401` after another test moved the clock, `invalid_token` from
  FCM on dev; DynamoDB Local on :8000 → `local-and-tests.md`.
- The FTPS host: an apply stopped half way (`InvalidParameterValue`), a
  530, `$` lost in `make ftps-run`, Lightsail names and host keys →
  `infra.md`.
- Google's button falling apart on the cloud's sign-in page (CSP), a
  redirect from the browser sign-in → `services.md` "Traps: the browser
  sign-in"; "Circular dependency" from an env var naming the HTTP API →
  `build-and-deploy.md` "Deploying".
- Apple refunds, production App Store data, Play notifications in dev, a
  `401` from the App Store Server API; a Stripe field that isn't there
  (API versions), a webhook signature that never matches, a Stripe price
  to change → `purchases.md`.

## Index of cloud/agent-notes/

Code and docs cite `cloud/AGENTS.md` → Traps (above, by symptom); any
other cited title is a `## ` heading in a note: `grep -rn '^## <title>'
cloud/agent-notes/`.

| Note | Read before working on |
|---|---|
| `layout.md` | finding a crate; adding a crate, a Lambda, a DynamoDB item or an SSM parameter |
| `services.md` | accounts and tokens, the rendezvous, the push relay, relay ICE and metering, homes, Cloud AI, cloud recording |
| `purchases.md` | `crates/commerce`, store notifications, entitlements, purchases on the local server |
| `local-and-tests.md` | the local server and its `/_local` routes, e2e, DynamoDB Local tests, relay QA (coturn, a usage file) |
| `build-and-deploy.md` | `make build`, the cross compilers in `flake.nix`, the helper's Docker image, `template.yaml`, deploying |
| `infra.md` | `infra/dns`, `infra/ftps`, `infra/ftps-lightsail` and the `dns-*` and `ftps-*` targets |

## Keeping these notes useful

Put new knowledge in the area's note in `cloud/agent-notes/` (or a new
note added to the index), not here: this file loads with every cloud task.
Each `## ` section stands alone: put a rule in the section it governs, and
point to another section rather than relying on the note's top. Write the
rule, the reason in a few words, the paths and the command; leave out the
story of how it was found. Keep `## ` titles stable: code and docs cite
them.

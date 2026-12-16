# Building and deploying the cloud
Read before changing `make build`, the cross compilers in `flake.nix`, the helper's Docker image or `template.yaml`, or before a deploy. Rule 9 and the deploy commands: the root `agent-notes/cloud-and-release.md`.

## Building the Lambdas

- **cargo-lambda's zig can't link our arm64 Lambdas** (Rust 1.98 with zig
  0.14–0.16: `ld.lld: undefined symbol:` with blank names, referenced from
  aws-lc-sys `obj.c`). `make build` cross-compiles static
  `aarch64-unknown-linux-musl` binaries with nixpkgs' gcc instead
  (`--compiler cargo`; `flake.nix` exports `CC_/AR_/CARGO_TARGET_…MUSL…`).
  Never put that cross gcc in the shell's `packages`: its setup hook makes it
  the default `CC`, and host builds (tests, `ssm-init`) then compile aws-lc
  for arm64 (`unrecognized command-line option '-m64'`).
- `cargo lambda build` prints "ignoring deprecated linker optimization
  setting '1'" for every binary: a harmless zig linker notice.
- The FTPS ingest's binary is built the same way (x86_64 for Lightsail):
  `cloud/agent-notes/infra.md` "Traps: prod's FTPS host on Lightsail".

## The helper's Docker image

- **The helper's Docker image builds from the repository root**
  (2026-10-12): since the relay uses hub crates, a `cloud/` context can't
  see `../hub` and `cargo build` failed in the image. `selfhost/Dockerfile`
  copies `hub/` and `cloud/`; `Dockerfile.dockerignore` next to it (BuildKit)
  keeps the context to those two.

## Deploying

- **Build prod from a clean tree.** Uncommitted work in `cloud/` or `hub/`
  would ship with `make deploy` or `ftps-deploy` from the main checkout. Run
  both from a worktree at the commit, with its own target dir (the root
  `agent-notes/git-and-privacy.md` "Traps: worktrees").
- **A template default doesn't reach an existing stack.** `aws cloudformation
  deploy` keeps an existing stack's previous value for every parameter that
  isn't passed. Changing `AppleAudiences`' default left dev on the old value
  until `APPLE_AUDIENCES=…` was passed (2026-10-11). Check the function's
  environment after the deploy.
- **A function can't name its own HTTP API** in its environment
  (`${HttpApi}`): SAM's generated API body names the function, so the two
  would depend on each other. `BROWSER_ORIGIN` is the custom domain or empty
  (Apple's browser sign-in then stays off).
- **Inbound mail shares the account's one active SES rule set** (an account
  has one active set, which other stacks may share). Prod adds
  `camstead-forward-support-prod` through the template (`InboundRuleSet`).
  Never activate another rule set or edit rules that aren't Camstead's: their
  mail would stop. The domain needs the MX record (template, prod) and a
  verified SES identity (`infra/dns`).
- IAM for the homes items on the hubs table (account deletion, a hub's owner):
  `cloud/agent-notes/services.md` "Homes".
- **Tables use the AWS owned key** (`SSESpecification: { SSEEnabled: false
  }`), never `SSEEnabled: true`: the AWS managed key (`alias/aws/dynamodb`)
  made DynamoDB call KMS about 1.4 million times a month in one account
  (2026-11-02).

## Traps: Rust compile errors

- A module named `core` in a crate shadows the `core` crate in `use` paths
  (ambiguity errors); the rendezvous protocol lives in `engine.rs`.
- A `futures` stream whose `map` closure borrows `&str` items, inside a
  `tokio::spawn`ed future, fails with "implementation of `FnOnce` is not
  general enough": stream owned `String`s and `async move` instead.

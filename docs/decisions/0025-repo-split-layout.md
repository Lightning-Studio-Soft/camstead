# The repo split: layout and dependencies

Date: 2026-10-12. Status: **superseded (2026-10-12) by ADR 0026**. The split
was built, checked and pushed to a private repo, then reverted (`b829504`)
when everything went open source. Kept: `camstead-aws` and the AWS-free
check (`tools/check_aws_free.sh`).

## Context

ADR 0017 opens the hub, the contracts and the self-hosted helper with the
cloud crates it's built from, and closes the rest. The public repo must
build and pass `make check` alone, and the private repo must build against
it, including the app's embedded hub and the app's tests, which read
`contracts/fixtures`.

## Decision

1. **Code that only runs on AWS leaves the open crates now**, into the
   closed `camstead-aws`: the rendezvous' API Gateway adapter and DynamoDB
   registry, and every DynamoDB store, SSM, `Shared` and the Lambda
   adapter. The open crates keep traits with file and memory stores
   (`Counters`, `Replies` for rate limits and replies, as `HubKeys`,
   `AlertChannels` and `PictureStore` already were), so the helper builds
   without the AWS SDK. `tools/split/check_boundary.sh` (in `make check`)
   fails if an open crate reaches a closed one or the AWS SDK.
2. **One policy file**, `tools/split/public-paths`, lists what goes public.
   Whole folders, so new hub files follow; a new cloud crate stays closed
   until listed.
3. **Public layout:** `hub/`, `contracts/`, `docs/drivers.md`, `tools/`
   (privacy check), and `helper/`, the open cloud crates as their own Cargo
   workspace. Its manifest is generated from `cloud/Cargo.toml` (same pins,
   same lockfile versions), and `helper/crates/x` sits as deep as
   `cloud/crates/x`, so the `../hub` paths work unchanged. Not folded into
   the hub workspace: that would merge two sets of pins and features and
   change the hub's build. The history is `git filter-repo` on those paths
   (renamed to `helper/`), with the author rewritten to the LLC, files that
   left the public paths dropped (the AWS adapter's history stays private),
   and the privacy check run on every commit before the first push.
4. **Private layout:** this repo's history continues. The public repo is
   the submodule `public/`; `hub` and `contracts` are symlinks into it, so
   `app/tool/build_native.sh`, `make themes` and the app's fixture tests keep
   their paths and build with the hub's own lockfile and `embed` profile,
   exactly what public CI tested. Camstead cloud takes the open crates as
   cargo git dependencies, pinned in `cloud/Cargo.lock`.
5. **Licences:** the public repo is Apache-2.0 with DCO sign-off; the
   private one becomes "all rights reserved" (`LICENSE`,
   `LicenseRef-Proprietary`).

## Consequences

- Two pins of the public repo: the submodule (app) and `cloud/Cargo.lock`
  (cloud). They move separately, like any library two deployables share.
- Changing the hub means a public commit first, then a submodule bump.
  Cloud work against unpushed hub changes uses a `[patch]` in a gitignored
  `.cargo/config.toml`.
- The hub console's themes, fonts and demo pictures are copies of the app's
  (`make web-assets APP=…`); their drift test runs only next to the app.
- Docs and QA that mention `cloud/selfhost` or the open cloud crates mean
  `public/helper/…` after the split; the tool lists them.

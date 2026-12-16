# Everything open source

Date: 2026-10-12. Status: accepted. Its licence
(Apache-2.0) is **superseded by ADR 0105** (2026-10-25, replacing ADR
0104 the same day): MPL-2.0 for the hub and the app, AGPL-3.0-only for the
cloud, the driver kit and the contracts Apache-2.0, sign-off only. The
rest stands.
Supersedes ADR 0017's items 1, 2 and 5 (what is open, the repo split) and
ADR 0025 (the split's layout). ADR 0017's items 3 and 4 stand: camera code
lives in the hub, and the app and the cloud stay camera-agnostic.

## Context

ADR 0017 planned to open only the hub and the self-hosted helper, for business
reasons. The split was built and checked (ADR 0025) and pushed to a private
repo. Then it was decided to open everything.

Opening the code doesn't weaken Camstead's security, which never relied on
hidden code. Pushes and alert pictures are end-to-end encrypted, the hub's
certificate is pinned at pairing, signaling is signed, device tokens are
stored hashed, and secrets live in SSM or gitignored files. A scan of every
commit (2026-10-12) found no secret in any file.

## Decision

1. **One repository, all of it Apache-2.0** (as ADR 0001): the hub, the
   contracts, the cloud with its AWS side, the app, the site, docs and QA
   scripts. The split is reverted (`b829504`); `camstead-hub` is archived.
   *The licence is superseded by ADR 0105: MPL-2.0 for the hub and the
   app, AGPL-3.0-only for the cloud, the driver SDK, driver kit, sample
   driver and contracts Apache-2.0.*
2. **Kept from the split:**
   - AWS-only code stays in `camstead-aws`;
   - `tools/check_aws_free.sh` (in `cd cloud && make check`) keeps the hub
     and the self-hosted helper free of the AWS SDK, so self-hosters build
     without it;
   - `tools/scan_history.sh` checks every commit.
3. **Before the first public push:**
   - a security audit of the cloud (sign-in with its e2e and App Review
     shortcuts, purchases and plans, relay metering, TURN credentials,
     rate limits) and of the app;
   - `tools/publish_history.sh` rewrites every author and committer to
     Lightning Studio LLC and checks every commit;
   - that history goes to a new public repo. This private one is archived:
     its history is never force-pushed.
4. **The product is protected by its name and its stores**, not by closed
   code: the trademark, the official app's listings and
   the hosted cloud. Anyone may run their own cloud, or build the app
   under another name.
5. **Contributors:** `CONTRIBUTING.md` (DCO sign-off), `CODE_OF_CONDUCT.md`
   and `SECURITY.md` at the root.

## Consequences

- The cloud's licence stays Apache-2.0 for now. AGPL, which would keep
  hosted copies open, is an open question. *Settled by ADR
  0105: AGPL-3.0-only for the cloud, MPL-2.0 for the hub and the app.*
- Account details in the docs become public: AWS profile and stack names,
  the Apple team id, the Firebase project, domains. They aren't secrets,
  but the audit reviews them. Every secret value stays in SSM or gitignored
  files (`docs/SECRETS.md`).
- Paid plans (ADR 0016) are visible in the code. Entitlements are decided
  in the cloud, which stays authoritative.
- Self-builders can build the app. F-Droid becomes possible, with a build
  without Google services.

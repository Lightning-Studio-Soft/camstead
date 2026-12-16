# Licence: AGPL-3.0-only with a CLA

Date: 2026-10-25. Status: **superseded by ADR 0105** (the same day): MPL-2.0
for the hub and the app, AGPL-3.0-only for the cloud, the driver kit and
contracts still Apache-2.0, and no CLA, only the DCO sign-off. An AGPL iPhone
app with outside contributions conflicts with the App Store's terms. Kept as
history. It superseded ADR 0026's licence choice (item 1's "all of it
Apache-2.0", and its open question about AGPL) and the licence parts of ADR
0001 and research §6 and §10. The rest of ADR 0026 stands: everything is open
source, in one repository, published after the security audit.

## Context

- ADR 0026 opened everything under Apache-2.0 and left AGPL as an open
  question. Apache-2.0 lets anyone run a modified Camstead cloud or hub as
  a service, or ship a closed fork, without sharing their changes.
- ADR 0017 had ruled out AGPL because a closed app linked the hub's
  crates, "unless every contributor signs a CLA". The app is open since
  ADR 0026, and a CLA is now part of the plan.
- Research §6 worried that GPL terms clash with app store terms (VLC was
  pulled from the App Store in 2011). That binds people who distribute
  someone else's GPL code there. The copyright holder isn't bound by its
  own licence, and a CLA gives it the same freedom for contributions.
- Nothing is published: the repository is private, and its code is the
  LLC's own, plus ported third-party code under its own licence
  (`NOTICE`). So the LLC can relicense without asking anyone.

## Decision

1. **AGPL-3.0-only** for Lightning Studio LLC's own code: the hub, the
   cloud (its AWS side and the self-hosted helper), the app, the site,
   docs and scripts. The root `LICENSE` is the GNU AGPL v3 text from
   gnu.org; both Cargo workspaces set `license = "AGPL-3.0-only"`, which
   every crate inherits. "Only", not "or later": a later version is the
   LLC's choice through the CLA, not automatic.
2. **Apache-2.0 for what a driver builds on**, each folder with its own
   `LICENSE`, so drivers and other implementations can use any licence:
   - `hub/crates/camstead-driver-sdk` and `hub/crates/camstead-driver-kit`
     (`license = "Apache-2.0"` in their Cargo.toml);
   - `hub/drivers/sample-python`;
   - `contracts/`, the protocols and their fixtures;
   - `docs/drivers.md`'s protocol text (its "Licence" says which).
3. **Third-party code keeps its own licence**: `hub/vendor/nix` (MIT) and
   the ports in `NOTICE` (MIT, Apache-2.0, ISC), with their header
   comments. Those licences are compatible with AGPL-3.0. Still never copy
   GPL or AGPL code: the LLC couldn't license it under other terms.
4. **A contributor licence agreement** (`CLA.md`, from the Apache ICLA
   V2.2 with an explicit right to relicense). Contributors keep their
   copyright; the LLC gets a licence wide enough for its store builds and
   any later licence. The CLA assistant GitHub app enforces it once the
   public repository exists. The DCO sign-off stays (ADR 0026, item 5).

5. **`NOTICE`, the README, `CONTRIBUTING.md`** and the app's About
   ("Open source · AGPL-3.0") say so.

## Why

- **Copyleft reaches a hosted copy.** AGPL's section 13 makes anyone who
  runs a modified Camstead cloud or hub for others over a network offer
  them its source. Apache-2.0 allowed a closed hosted copy.
- **The LLC keeps its store builds and its options.** Its own code, and
  contributions through the CLA, aren't bound by the AGPL for the LLC, so
  the App Store and Play builds go on as before, and the licence can
  change later.
- **Drivers stay free to write.** A camera maker or a hobbyist writes a
  driver, open or closed, under any licence: it is a separate program
  that speaks the protocol over stdio (ADR 0021).

## Consequences

- **Open, before the repository goes public:**
  - **The Rust SDK uses AGPL types.** `camstead-driver-sdk` re-exports
    `camstead-core`'s `api` and `driver` types, and the kit links the
    hub's `camstead-extdriver` and `camstead-rtsp`. So a Rust driver built
    on the SDK links AGPL code; drivers in other languages, like the
    Python sample, don't. The fix to choose: move those types into an
    Apache-2.0 crate that `camstead-core` and the SDK share, or license
    those modules Apache-2.0.

  - **The app's proprietary pieces.** The app builds with Google Play
    services and Firebase, Apple's frameworks and StoreKit. Others who
    build the app may need an extra permission (AGPL section 7) for them.
    The hub's and the cloud's Rust dependencies are all permissive or
    MPL-2.0 (`cargo metadata`, 2026-10-25), which the AGPL accepts; the
    app's pub packages are still to check.

- Contributors sign the CLA once, which some find off-putting; a driver,
  the most common contribution, can still be written without it, outside
  this repository.
- Forks and self-hosters may run, change and redistribute Camstead under
  the AGPL; a hosted fork offers its users the source. The brand stays
  the LLC's (ADR 0026, item 4).

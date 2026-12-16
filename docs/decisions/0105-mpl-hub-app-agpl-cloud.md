# Licences: MPL-2.0 for the hub and app, AGPL-3.0 for the cloud, sign-off only

Date: 2026-10-25. Status: accepted. Supersedes ADR
0104 (AGPL-3.0-only everywhere, with a CLA), the same day. ADR 0026 stands:
everything is open source, in one repository, published after the
security audit.

## Context

- ADR 0104 put the hub and the app under AGPL-3.0-only and relied on a CLA
  so that Lightning Studio LLC could ship them in the App Store. The App
  Store's terms (its Usage Rules) add restrictions that the GPL family
  forbids, so an AGPL iPhone app with outside contributions conflicts with
  them unless every contributor signs a CLA (VLC was pulled in 2011 for
  this).
- Both the app and the hub go into the phone builds: the hub runs inside
  the app in Phone only (`camstead-embed`, ADR 0018). The cloud never
  does: it runs on AWS or as the self-hosted helper, and no hub crate
  depends on it.
- Nothing is published and all of the code is the LLC's own, so it can
  still relicense without asking anyone.

## Decision

1. **MPL-2.0** for the hub (`hub/`, but for item 3), the app (`app/`), the
   tools (`tools/`), the website's code (`site/`) and everything else not
   named below. The root `LICENSE` is the MPL-2.0 text from mozilla.org;
   the hub workspace sets `license = "MPL-2.0"`, which its crates inherit.
   No file carries Exhibit B ("Incompatible With Secondary Licenses"); the
   only match in the tree is that exhibit's template in `LICENSE` itself.
   The Exhibit A notice is in `NOTICE`, not in each file (MPL allows a
   notice where a recipient would look).
2. **AGPL-3.0-only** for the cloud (`cloud/`: its AWS side, the
   self-hosted helper, `cloud/infra/`). `cloud/LICENSE` is the GNU AGPL v3
   text; the cloud workspace and its crates say `AGPL-3.0-only`.
3. **Apache-2.0, unchanged** (ADR 0104, item 2): the driver SDK, its
   types (`camstead-driver-types`), the driver kit,
   `hub/drivers/sample-python`, `contracts/` and `docs/drivers.md`'s
   protocol text, each folder with its own `LICENSE`.
4. **No CLA.** Contributions are accepted under the licence of the folder
   they change, with the DCO sign-off (`git commit -s`, ADR 0026 item 5).
   `CLA.md` is removed.
5. **Third-party code keeps its own licence**: `hub/vendor/nix` (MIT) and
   the ports in `NOTICE`. Never copy GPL or AGPL code into the hub or the
   app.
6. **The name and logo aren't licensed**: `NOTICE` says "Camstead" and its
   logo are trademarks of Lightning Studio LLC.
7. `NOTICE`, the README's "Licence" (a table by folder), `CONTRIBUTING.md`
   and the app's About ("Open source · MPL-2.0") say so.

## Why

- **App Store distribution without a CLA.** MPL-2.0 lets the executable go
  out under other terms as long as the source stays available and those
  terms don't limit anyone's rights in it (section 3.2). Firefox for iOS
  ships in the App Store under it, outside contributions included.
- **Copyleft on the files we ship.** Changes to Camstead's own files stay
  MPL-2.0 and open, file by file, while the app can still link Apple's and
  Google's closed SDKs (StoreKit, Firebase, Play services): a "Larger Work"
  (section 3.3), with no extra permission needed.
- **AGPL where running the code as a service is the risk.** Someone who
  runs a modified Camstead cloud for others must offer them its source
  (AGPL section 13). The cloud never goes through a store, so the conflict
  above never arises.
- **The two fit together.** The cloud links MPL-2.0 hub crates
  (`camstead-core`, `camstead-alerts`, `camstead-clipseal`). AGPL-3.0 is
  one of MPL-2.0's Secondary Licenses, so that combination may be
  distributed under the AGPL (section 3.3), since no hub file is marked
  Incompatible With Secondary Licenses.

## Consequences

- **Contributed code can't be relicensed.** Without a CLA, each contribution
  stays under its folder's licence for good: the LLC can relicense only its
  own code, and moving the cloud to another licence later needs every cloud
  contributor's consent. (MPL-2.0 code may also be used under a later MPL
  version from Mozilla, section 10.2.)
- **Store builds and hub downloads say where the source is.** MPL-2.0 section
  3.2(a) asks whoever ships the executable to tell its users how to get the
  source: once the public repository exists, About and the downloads'
  `README.txt` (`hub/release/readme.sh`) link it. The downloads carry the root
  `LICENSE` (MPL-2.0) and `NOTICE`, and the Docker image's licence label says
  MPL-2.0.
- **A Rust driver links no hub code.** ADR 0104's open point is closed: the
  protocol's types moved from `camstead-core` into the Apache-2.0
  `camstead-driver-types` (`8b7c2783`), and
  `camstead-driver-kit/tests/licences.rs` fails if the SDK or the kit links a
  hub crate or any copyleft crate, MPL-2.0 included.
- **The app's pub packages** still get the licence check that the Rust
  dependencies had (all permissive or MPL-2.0, `cargo metadata`, 2026-10-25),
  for MPL-2.0 now.

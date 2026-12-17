# Agent Guide — Camstead

Camstead is an **open-source, self-hosted-first app for controlling your own cameras from your phone**:
a **hub** at home (Rust) talks to the cameras on the LAN (Reolink first, other brands through drivers),
restreams over WebRTC, collects events, runs Home/Away and records to the user's own storage; the
**app** (Flutter, iOS + Android) pairs with it; optional **cloud** helpers (Rust) give accounts,
remote-connection setup and a push relay. No subscription for the core.

Published by **Lightning Studio LLC** (copyright holder); legal copy names the LLC (`NOTICE`, README,
About, store listings, site). **Open source, all of it (ADR 0026):** hub and app MPL-2.0, cloud
AGPL-3.0-only, driver kit and contracts Apache-2.0, no CLA, one repo (`Lightning-Studio-Soft/camstead`).
The hub and self-hosted helper never depend on the AWS side (`make check` in `cloud/` checks it). Plan:
`docs/research/2026-10-camlink-research.md`; decisions the plan doesn't cover: `docs/decisions/`; what is
built: `docs/STATUS.md`. `hub/`, `app/`, `cloud/`, `site/` each have an AGENTS.md: read it before working
there. Notes are read by section: `grep -n '^## ' agent-notes/<note>.md`, then Read those line ranges.

## If you aren't a maintainer

This guide is for every agent, the maintainers' and anyone else's. Without a maintainer's machines and
accounts these don't apply to you: the test camera ("Owner's camera"), AWS, deploys, store uploads and
signing (rule 9), and the keys in `private/` (rule 10). Everything else does: the dev shell and `make
check` run on any Linux or macOS with Nix, and you work on a fork, sign commits off as the person you work
for and send a pull request (rule 12, `CONTRIBUTING.md`).

## Non-negotiable rules

Code and docs cite these by number.

1. **Local first.** Everything that can work on the home network works with
   no account and no internet: pairing, live view, PTZ, events, Home/Away, recording. The cloud only
   adds remote-connection setup, push, accounts and config backup. A feature that needs the internet
   degrades to a short offline state, never a spinner that never ends.
2. **Cameras never leave the LAN.** The hub is the camera's only client and
   restreams to everyone else. Never use Reolink's P2P/UID relay, never ask users to forward router
   ports. Remote access is WebRTC (P2P, then TURN) set up through the rendezvous. *Exceptions*, each an
   opt-in, off by default and labelled: Phone only's remote viewing through the camera's own UID/P2P
   (ADR 0012, not built; ADR 0103); keys from the maker's cloud with video on the LAN; video through
   the maker's cloud, asked per camera. Which makers, their ADRs and terms: `agent-notes/brands.md`
   "Maker clouds: exceptions to rules 2 and 3".
3. **Security is a feature.** Hub API is HTTPS with a self-signed certificate
   whose fingerprint is **pinned at pairing** (QR code). Device tokens are random 256-bit secrets stored
   hashed. Camera passwords stay on the hub; they are never logged, never sent to the cloud, never shown
   back in the app. *Exception:* in "Just this phone" mode (ADR 0012) they stay on that phone instead,
   never synced, and move to the hub when one is added. The hub inside the app keeps them (and its
   other secrets, and makers' logins and tokens) sealed with a key that the phone's Keychain (this
   device only) or Keystore holds (ADR 0044; `agent-notes/brands.md`). Redact secrets in every log line.
4. **UX/UI is a first-class feature.** Very simple screens, great motion.
   Design tokens and shared components only (no hard-coded colors, sizes, durations or fonts). Copy
   rules: headlines ≤ 5 words, buttons ≤ 2 words, helper text ≤ 1 line, no paragraphs. Every
   screen has golden tests in the default light theme, the default dark theme and one other theme.
5. **Everything themeable.** Colors, gradients, radii, fonts and motion come
   from the active `ThemeSpec` and the user's appearance settings. A widget that ignores the theme is
   a bug. The default theme's primary color is **teal, never violet**.
6. **Test as you go; a feature isn't done until it's verified.** Unit tests
   for logic, widget/golden tests for UI, e2e for journeys. Hardware-facing code (Reolink driver, media
   engine) is verified against the test camera when it is reachable (see "Owner's camera"). Report
   failing tests with their output; never describe something as working without running it.
7. **Latest stable versions.** Look up current versions on crates.io /
   pub.dev before adding a dependency (don't rely on memory), pin them in the workspace / pubspec,
   never add a discontinued package.
8. **Time and randomness are injected.** Domain logic takes a `Clock` (Rust
   `camstead_core::clock::Clock`, Dart `package:clock`). Never call `Utc::now()` / `DateTime.now()`
   directly in domain code.
9. **AWS writes are a maintainer's.** Agents may make read-only AWS calls. Deploys, SSM writes and stack
   changes go to the maintainer as exact commands. Never run a prod deploy or a store upload, never push
   a `v*` tag. *Exception:* a maintainer's agents may deploy the `camstead-cloud-*` stacks, the Terraform in `cloud/infra/` and the website,
   creating what they need. Prod deploys and taking the website off mycamstead.com still need a
   maintainer's OK each time (`CONFIRM_PROD=yes`, `SITE_LIVE=false`). Never touch other stacks,
   buy domains or change billing. Full text and commands: `agent-notes/cloud-and-release.md`.
10. **Secrets never enter git or the app binary.** `.env`/`env/*.json` with
    real values are gitignored; only `*.example.*` files are committed.  Key files go in
    `private/<provider>/<purpose>/` (gitignored, refused by the privacy check), and every secret is
    listed in `docs/SECRETS.md`.
11. **No images of real homes in git.** The repository is open source:
    screenshots and goldens use demo mode or illustrations. Frames from real cameras (live view,
    snapshots, clips) go in a gitignored `docs/qa/**/private/` folder if they're needed for local
    review.  `tools/privacy_check.sh` enforces this on every commit (hook: `git config core.hooksPath
    tools/hooks`; CI). Before any push run `tools/privacy_check.sh --all` alone and push only if it
    passes (`… && git push`, never `;` or a pipe). Never bypass it with `--no-verify`. What it refuses:
    `agent-notes/git-and-privacy.md`.
12. **Every change reaches `main` through a pull request**, squashed into one commit that takes the pull
    request's title (a Conventional Commit) and description. Branch from the latest `main`, push the branch
    (to your fork unless you're a maintainer) and open the pull request with the template's description:
    Summary, Problem, Fix, Reproduction steps, How you tested it, Screenshots. Never push to
    `main` (the ruleset refuses it), never `[skip ci]` in a pull request, and merge only with the go-ahead
    of the person you work for. **A change anyone can see carries before and after screenshots** in the
    description, from demo mode or the goldens (`tools/pr_screenshots.sh <n> --goldens`; rule 11).
    Commits are authored and signed off by the person you work for, and no commit or pull request links
    a chat or agent session. How: `agent-notes/git-and-privacy.md` "Pull requests" and "Pull request
    descriptions".

## Owner's camera

Only on a maintainer's network (anyone else tests against the fakes and says so in the pull request, DoD 5):
a Reolink E1 Pro test camera on the local test LAN (`$CAM_HOST`). **Never sound
the siren without asking first**, and never over the camera's HTTP API (it wedges the camera). **Never
log in as `admin`.** Agents use the `test` login in `~/.config/camstead/cam.env`, sourced inside the
locked command (`app/tool/lock.sh camera …`), never printed or written into the repo. The camera
locks logins for 5 minutes after 10 failed tries. How to pass the login, its traps and the probes:
`agent-notes/owners-camera.md`.

## Dev environment and core commands

Any Linux or macOS with Nix (flakes on) works; the maintainers' machine is NixOS. **Work inside the flake's dev shell**:
`nix develop` (everything) or `nix develop .#rust` (hub and cloud, no
Android SDK); one command with `-c` (`nix develop .#rust -c make check`).
Flutter is FVM's (`app/.fvmrc`): `make` targets or `fvm flutter …`, never
bare `flutter`. Versions, the emulator, the sandbox:
`agent-notes/toolchain.md`.

| Goal | Command |
|---|---|
| Hub fmt + clippy + tests | `cd hub && make check` |
| Run the hub locally | `cd hub && make run` (data in `hub/.data/`) |
| Cloud fmt + clippy + tests (with `tools/check_aws_free.sh`) | `cd cloud && make check` |
| Cloud local server (all routes, fakes) | `cd cloud && make local` |
| App static checks + tests | `cd app && make check` |
| The hub built into the app (before phone and desktop builds) | `cd app && make native` (Android; `tool/build_native.sh ios` or `macos` on a Mac, `linux` and `windows` from Linux: app/agent-notes/builds-and-release.md "The hub library") |
| Update goldens (review the diff!) | `cd app && make goldens` |
| Deploy the cloud (rule 9 exception) | `cd cloud && make deploy ENV=dev`, then `make e2e ENV=dev` (pass `AWS_PROFILE=<profile>` when needed) |

Every other command (QA scripts, probes, DNS, the stores, the website) is a
row in its area's note: keep those rows true.

## Definition of done

Seven points, in `agent-notes/repository-map.md` "Working rules" (cited as `DoD`): tests for logic, bloc and
golden tests for screens, fixtures for cross-language payloads, `make check` in every workspace you
touched (paste each summary line), the test camera for hardware changes, screenshots for visible
changes, docs and `docs/STATUS.md`.

## Traps

Each area's traps are under `## Traps: <area>` in its note (`grep -rn '^## Traps' agent-notes/`).

## Read before…

Code and docs cite `AGENTS.md rule N`, `DoD`, "Owner's camera" and `AGENTS.md → Traps`; those and
every other cited title are `## ` headings in a note: `grep -rn '^## <title>' AGENTS.md agent-notes/`.

- Starting any task (commits, worktrees, the shared disk, zsh, ports, the
  definition of done, conventions): `agent-notes/repository-map.md` "Working rules"; the crate/folder
  map and reference projects are there too.
- The test camera (logins, lock, probes): `agent-notes/owners-camera.md`.  - Other brands and drivers,
maker clouds (rules 2, 3), ONVIF, bridges,
  presets, external drivers, MQTT: `agent-notes/brands.md`.
- QA of hub features and app journeys, the iPhone and Simulator, "Address
  already in use", a mediamtx 404: `agent-notes/qa.md`.
- CI (`ci.yml`, what a pull request runs, the merge queue), deploys, `cloud/infra/`, store builds, uploads, listings, "No space left"
  in a release bundle: `agent-notes/cloud-and-release.md`.
- Commits, pull requests, screenshots in them, pushes, the privacy check, worktrees, the public history,
  licences by folder, a worktree lacking files: `agent-notes/git-and-privacy.md`.
- The dev shell, tool versions, emulator, sandbox, `GLIBC_2.43 not found`,
  no `/bin/bash`: `agent-notes/toolchain.md`.
- Traps by area: `grep -rn '^## Traps' agent-notes/`.

New knowledge goes in the area's note, not here; each `## ` section stands alone and its title stays stable.

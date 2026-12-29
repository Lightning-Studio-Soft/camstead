# Cloud deploys, the website and the stores
Read before changing CI (`ci.yml`, the merge queue), deploying the cloud or the website, changing `cloud/infra/` (DNS, the FTPS host, the site's hosting), building or uploading store builds or the hub's downloads, or changing store plans and listings. The cloud's code: `cloud/AGENTS.md`; the site's: `site/AGENTS.md`.

## Deploys and infrastructure (rule 9)

This is for the maintainers of Camstead's own cloud, website and store
listings, and their agents (what only their machines need: the maintainers'
private notes). Rule 9 in full:

- **AWS writes are a maintainer's.** Agents may make read-only AWS calls.
  Deploys, SSM writes and stack changes are handed to the maintainer as exact
  commands. Never run a prod deploy or a store upload, never push a `v*` tag.
  *Exception:* a maintainer's agent may deploy the `camstead-cloud-*` stacks
  and create what they need (their SSM parameters under `/camstead/`, ACM
  certificates and DNS records for mycamstead.com, the artifact bucket),
  apply the Terraform in `cloud/infra/` (the mycamstead.com zone and the
  website's bucket and CloudFront) and deploy the website. Prod deploys still
  need a maintainer's OK each time (`CONFIRM_PROD=yes`), and so does taking
  the website off mycamstead.com (`SITE_LIVE=false`). Never touch other
  stacks in the account, never buy domains or change billing.

**GitHub Actions deploys:** every merge to main
deploys `camstead-cloud-dev` and refreshes the `dev` pre-release
(`dev.yml`); prod is a maintainer's `release.yml` dispatch, of the version a
pull request put on main (`tools/release_bump.sh`): journeys, the builds,
prod cloud, tag, GitHub Release, GHCR, mycamstead.com downloads, Play
internal, TestFlight. Nothing waits for an approval since 2026-12-27:
starting it is the go-ahead for all of it, and only the owner's account can
(`docs/RELEASING.md` "Who can release"). So agents never start `release.yml`,
or run its failed jobs again, without a maintainer's OK for that release. A
`dry_run` is the exception: it publishes
nothing, though it costs macOS minutes. The roles are
`camstead-github-deploy-{dev,prod}` (`cloud/infra/github`, Terraform under
this rule's exception); the secrets are GitHub environment secrets
(`tools/setup_github_repo.sh --sync-secrets`, `docs/SECRETS.md`).

| Goal | Command |
|---|---|
| GitHub's deploy roles (OIDC; Terraform, rule 9 exception) | `cd cloud && make github-plan AWS_PROFILE=<profile>`, read the plan, `make github-apply`; then `SECRETS_ROOT=<main checkout> ASC_KEY_ID=… ASC_ISSUER_ID=… tools/setup_github_repo.sh --sync-secrets` (in `nix develop .#rust`) |
| Check the deploy roles and the functions' boundary (read-only) | after `make github-plan`: `make github-check AWS_PROFILE=<profile>` (IAM's simulator, ~10 min) |
| Deploy the cloud (rule 9 exception) | `cd cloud && make deploy ENV=dev AWS_PROFILE=<profile>`, then `make e2e ENV=dev AWS_PROFILE=<profile>` (first time: `make ssm-init ENV=dev AWS_PROFILE=<profile> FCM_SERVICE_ACCOUNT_FILE=<service account file>`) |
| DNS for mycamstead.com (Terraform; rule 9) | `cd cloud && make dns-plan`, read the plan, then `make dns-apply`; `make dns-outputs` for the zone id and nameservers |
| The FTPS ingest's host, `ftps[-<env>].mycamstead.com` (hubless cameras' uploads, ADR 0034; Terraform; dev on EC2, prod on Lightsail; prod needs a maintainer's OK and `CONFIRM_PROD=yes`) | `cd cloud && make ftps-ssm ENV=dev` (token, once), `make ftps-plan ENV=dev`, read the plan, `make ftps-apply ENV=dev`; a new build: `make ftps-deploy ENV=dev`; on the host as root (dev through SSM, prod over SSH): `make ftps-run ENV=dev CMD='journalctl -u camstead-ftps -n 50 --no-pager'`; dev's host was removed 2026-12-05 (recreate with `ftps-plan`/`ftps-apply ENV=dev`); once recreated it runs on demand: `make ftps-start ENV=dev` (it stops itself after an hour without an upload), `make ftps-stop`, `make ftps-status` (`cloud/agent-notes/infra.md` "Dev's FTPS host on demand") |
| Website: build, QA shots, deploy | `nix develop .#site -c make -C site media build shots deploy` (hosting: `cd cloud && make site-plan site-apply`; site/AGENTS.md) |
| The hub's downloads: build, upload (maintainers only, rule 9) | `hub/release/release.sh linux\|image\|macos\|windows\|sums` into `hub/release/out/<version>/` (`hub/agent-notes/platforms.md` "Release downloads"); the upload to the site's bucket under `downloads/hub/<version>/`, signing and notarization: `hub/release/README.md`. `site/scripts/deploy.sh` never deletes `downloads/` |

## Self-hosted helper and purchases locally

| Goal | Command |
|---|---|
| Self-hosted helper (no AWS, no accounts) | `cd cloud && cargo run -p camstead-selfhost` (`PORT`, `DATA_DIR`), or `docker compose up -d` in `cloud/selfhost` (README there) |
| Purchases locally (fake store and fake Stripe, `contracts/purchases.md`) | `cd cloud && make local`, then `fake:` purchases and `POST /_local/store/notify`, Stripe Checkout and `POST /_local/stripe/pay` / `event`; tests: `cargo test -p camstead-commerce`, `make test-integration` |

## Store builds and uploads

Uploading is a maintainer's (rule 9): only with their OK, never a `v*` tag.

| Goal | Command |
|---|---|
| Store builds | Android: `cd app && fvm flutter build appbundle --release --dart-define-from-file=env/prod.json` (upload key); iOS, on a Mac: `app/tool/ios_release.sh prod <build>`. Uploading, with a maintainer's OK: `PLAY_KEY_FILE=<publisher key> app/tool/play_upload.sh <aab> internal`; `ASC_KEY_FILE=<.p8> ASC_KEY_ID=<id> ASC_ISSUER_ID=<id> app/tool/testflight_upload.sh <ipa> <version> <build>`, from any computer (`JAVA_TOOL_OPTIONS=-Djava.io.tmpdir=…` when `/tmp` is full) |
| Desktop downloads (ADR 0109): the DMG, the installer, the AppImage, `SHA256SUMS`, `release.json` | `app/release/desktop.sh linux macos windows sums` (`app/release/README.md`); signing, notarizing and the upload to `downloads/app/` are a maintainer's |

- **Export compliance is in `Info.plist`** (`ITSAppUsesNonExemptEncryption`
  false, the "standard encryption" answer since build 3), so a new
  TestFlight build goes to the internal group without waiting. Before
  1.0.0 (24) each build was set by API (`usesNonExemptEncryption` false).
- **GitHub's Macs run short** (2026-12-25: a job queued for 5 hours, another
  cancelled after 18 minutes with "The job was not acquired by Runner of type
  hosted"; `macos-latest` too, but `xcode-27` most; 2026-12-28: the Mac app four
  times in a row). Run the job again, once the whole run is over
  (`gh run rerun <run> --failed`). A cancelled Mac build doesn't stop
  `assemble`: it uploads a `bundle` without the Mac files, and only the skipped
  publish jobs keep it from going out. For 1.0.12 that artifact was deleted
  before each rerun, which made a full one. The
  TestFlight upload needs none since 1.0.8 (`app/tool/testflight_upload.sh`);
  building the iPhone and Mac apps still does. For 1.0.13's TestFlight build a
  maintainer's Mac made the `.ipa` instead (2026-12-29, 15 minutes, Xcode 27.1):
  a `git archive` of the commit in a fresh folder, then the commands of
  `build.yml`'s iOS job, which need only our distribution certificate and
  profiles (`camstead.keychain-db`), no development key as `ios_release.sh` does.
- **App Store Connect's build upload API takes the file's MD5 only**: the
  documented `SHA_256` gets a 409 on the commit, after every part was sent.
  Commit again with the MD5: the parts are still there. It has no "validate"
  either: Apple checks an `.ipa` once it's uploaded, so a dry run can't.
- **Gradle's bundletool writes to `/tmp`, whatever `TMPDIR` says**: a
  release bundle failed with "No space left on device" while `/tmp` was
  99% full. Build with `JAVA_TOOL_OPTIONS=-Djava.io.tmpdir=$PWD/build/tmp/java`
  after `./gradlew --stop`.
- **Play production works by API** since 2026-12-26, when the publisher key
  got the permission in Play Console (Users and permissions, for Camstead
  only). Before that, an edit that touched production failed to validate
  ("The caller does not have permission"), though setting the track was
  accepted: only `:validate` tells. Put the build on internal first, then in
  one edit set the production track to its version code with `releaseNotes`
  (`en-US`, 500 characters at most), validate and commit; the commit sends it
  for review. A maintainer's OK each time (rule 9).
- **Play's "Sign in details" (App content) say Yes, with the review
  account.** The app has sign-in and paid plans, so "No" got a build
  rejected ("You didn't provide an active demo/guest account"). The entry
  holds the address and code from SSM `review/account` (`docs/SECRETS.md`)
  and how to reach "Try demo" without an account; keep it in step with the
  parameter.
- **`changesNotSentForReview` depends on the app's state.** While Play
  holds a rejected or unsent change, a commit needs `?changesNotSentForReview=true`;
  once the app is live with nothing pending, Play refuses that parameter
  ("Changes are sent for review automatically"). Try without it first.

## Plans and listings in the stores

Rule 9 applies as each row says. Big JSON goes through files, not
arguments (one argument can't exceed 128 KB: `agent-notes/toolchain.md`
"Traps: writing scripts and the shell").

| Goal | Command |
|---|---|
| Plans in the stores (a maintainer's, or an agent with their OK for that change; dry run unless `--apply`, and a dry run with the key reads for real) | `nix develop -c cloud/infra/stores/asc_plans.sh` and `cloud/infra/stores/play_plans.sh products` / `pubsub <env> <url>`; one subscription's price: `asc_plans.sh [--apply] price plus.monthly`, `PLAY_KEY_FILE=… play_plans.sh [--apply] price plus.monthly` (Play's key: `docs/SECRETS.md`); read back: `asc_plans.sh show <id>…`, `play_plans.sh show <id>…` |
| Plans in Stripe (live: a maintainer's; test mode: agents too; dry run unless `--apply`; ADR 0110) | `nix develop -c cloud/infra/stores/stripe_plans.sh products` / `webhook <env> <url>` (`STRIPE_MODE=test\|live`; the key from `STRIPE_KEY_SSM=/camstead/dev/stripe/api_key` in test mode, else a key file, `STRIPE_KEY_FILE`; `WEBHOOK_SECRET_SSM=/camstead/<env>/stripe/webhook_secret` puts a new endpoint's secret straight into SSM) |
| Recording bucket expiry (R2 lifecycle, one rule per retention; a maintainer's; dry run unless `--apply`; ADR 0118) | `nix develop -c cloud/infra/r2/lifecycle.sh <env>` (prints the rules it would set), `… --apply <env>`, `… show <env>`; keeps the other environment's rules |
| Store listing and review assets (a maintainer's OK; dry run unless `--apply`) | Play graphics: `PLAY_KEY_FILE=<publisher key> cloud/infra/stores/play_listing_images.sh [--apply] [folder]` (`docs/qa/2026-10-13-store-listing`, rendered by `app/test/store/store_shots_test.dart`); App Store review screenshots and notes: `cloud/infra/stores/asc_review_screenshots.sh [--apply]` |

## CI and the merge queue

`ci.yml`, `privacy.yml` and `dco.yml` give the three checks `main-protection`
requires (`ci`, `privacy`, `dco`), on pull requests and in the merge queue
(`merge_group`) alike. `ci` is a gate job over the others: green when each
passed or was skipped. `privacy` and `dco` run in full every time (under a
minute each).

| Run | What `ci.yml` runs |
|---|---|
| Pull request | What its change can affect (`tools/ci/changes.sh`), on Linux: the jobs of the folders it touches; `images` only for Dockerfiles, lock files, `cloud/selfhost/` and licence files. `hub (macos)` and `hub (windows)` only for the hub's toolchain, manifests, lock file, build scripts, `vendor/` or a `.rs` file with platform code (`cfg(windows)`, `target_os`, `std::os::unix`…), so a break there shows before the queue. Docs, notes, other workflows, `tools/` scripts and the flake: nothing |
| Merge queue | The same jobs for what the group changed since its base, with the hub on Linux, macOS and Windows; every job for what all jobs share (workflows and actions, `tools/ci/`, the flake, the toolchains, the Rust workspaces' `Cargo.toml` and `Cargo.lock`). A docs-only change: no job |
| Push to main | When the queue checked that commit (a green `ci` check run on it): only the jobs whose build cache it changed (lock files, manifests, toolchains, `pubspec.lock`), to save the cache. Otherwise (a merge that bypassed the queue): what the queue would have run |
| By hand | The scope it's given, in full |

- **The table is `tools/ci/changes.sh`**, first matching rule wins; a path no
  rule names runs everything, and `tools/ci/changes_test.sh` (run by the
  `changes` job) fails until a rule names it. Change both together.
- **The expensive runs happen once:** the hub on macOS and Windows runs in
  the queue, and on a pull request only for the changes likeliest to break
  one system.
- **Caches are saved only by runs on main** (`save-if`); pull requests and
  the queue restore main's. Swatinem/rust-cache keeps only dependencies, so
  a push the queue checked that changes no lock file, manifest or toolchain
  saves nothing and runs nothing.
- **A new push to a pull request cancels its old run**; every other run has a
  concurrency group of its own, so none is cancelled or left pending.
- **`dco` in the queue** checks the queued pull request's own commits
  (`refs/pull/<n>/head`, `<n>` from the queue's branch name): GitHub's
  squash takes the pull request's description, with no sign-off of its own
  (`tools/ci/dco.sh`, `dco_test.sh`).
- **The queue is a ruleset rule** (`merge_queue`, squash, in
  `tools/setup_github_repo.sh`); a required check that doesn't report on
  `merge_group` holds every queued pull request until its timeout (180
  minutes). A workflow behind a required check needs the `merge_group`
  trigger. No approving review is required, so a maintainer's own pull
  request goes through the queue, not `gh pr merge --admin` past it; only
  people with write access can merge or queue.
- **Cost, from hosted runs with no cache (2026-12):** hub on Windows
  80–90 minutes (tests about 60), hub on Linux 22–46, on macOS 22–27,
  images 21 (the hub's container 18), app 19, cloud 13–16, site 1.

## Self-hosted runners

**None now** (the repository is public). `make journeys`, the one job that
needed the NixOS runner, runs on GitHub's (`journeys.yml`, through Nix). There the
Nix-built app needs Mesa's drivers at `/run/opengl-driver`: without them it
listed no journeys (2026-12-24); with them, 40 of 40 passed in 51 minutes.

The workflows can run on self-hosted machines while the repository is
private (a private repository's free minutes run out). Every `runs-on` reads a repository
variable and falls back to GitHub's runners: `vars.RUNNER_LINUX`
(`camstead-linux`), `vars.RUNNER_MACOS` (`camstead-macos`),
`vars.RUNNER_WINDOWS` (`camstead-windows`). Delete the three variables
(`gh variable delete RUNNER_LINUX -R Lightning-Studio-Soft/camstead`, and the
other two) to go back to GitHub-hosted runners; set them again to come back.

**Before the repository goes public, take the self-hosted runners off it**
(remove each runner in the repository's settings or with `config.sh remove`,
and delete the three variables). GitHub's own runners are free for public
repositories. A fork's pull request runs the fork's copy of the workflow
file, so it can put `self-hosted` back in `runs-on`: the guard below doesn't
stop that, and only the approval click would. `tools/setup_github_repo.sh
--apply` refuses to go on while a public repository still has either.

**While the repository is private, our own workflow files keep pull requests
off the self-hosted runners.** The runners are persistent
machines on a maintainer's network, and a pull request runs its own scripts, so
every `runs-on` in a workflow that a `pull_request` event can start (`ci.yml`,
`dco.yml`, `privacy.yml`; the reusable `build.yml`, `images.yml` and
`deploy-cloud.yml` too, to be safe, though only `dev.yml` and `release.yml`
call them) reads `github.event_name == 'pull_request' && 'ubuntu-latest'
|| vars.RUNNER_LINUX || 'ubuntu-latest'` (macos-latest, windows-latest
likewise); in `ci.yml`, `dco.yml` and `privacy.yml`, which the merge queue
runs on a pull request's code too, the test is `(github.event_name ==
'pull_request' || github.event_name == 'merge_group')`. Pushes to main,
dispatches and releases keep the self-hosted
runners. Keep that guard on any new job. `tools/setup_github_repo.sh --apply`
also sets the fork-PR approval to "all external contributors" (GitHub refuses
it while the repository is private): run it right after going public,
before any outside pull request.
`runners.yml` (Actions → runners → Run workflow, pick one) checks that a
runner picks up jobs.

| Label | System | Runs |
|---|---|---|
| `camstead-linux` | NixOS | always: a systemd user unit |
| `camstead-macos` | macOS | always: a LaunchAgent (`./svc.sh status`, `stop`, `start`) |
| `camstead-windows` | Windows | on demand only: start it, run, stop it |

- **The Windows runner's scripts** are in `tools/runners/windows/`:
  `setup-runner.ps1` registers it (a token on stdin), `start-runner.ps1`
  checks free memory and disk, starts it hidden (no window, no admin) and
  waits for "started: listening for jobs", `stop-runner.ps1` refuses while a
  job runs (`-Force` kills it). Windows jobs queue until it runs.
- **No host changes:** the self-hosted NixOS runner takes every tool from
  the flake's dev shells (`tools/ci/devshell.sh <shell> <command>`, or
  `--export <shell>` for a whole job); installers, disk freeing, swap,
  `docker system prune`, `choco`, `sudo` and `git config --global` run on
  GitHub's runners only. Each runner's `.env` points Cargo, rustup (macOS
  and Windows), pub, Gradle, npm and the Android user folder into its own
  `_work/_cache`, and its job-completed hook (`tools/runners/job-completed.sh`,
  `job-completed.ps1`) empties the checkout and the temp folder after every
  job. The iOS job puts back the Mac's keychain search list and removes only
  the provisioning profiles it added.
- **Runner updates:** macOS' and Windows' update themselves; the Linux
  one is registered with `--disableupdate` (its scripts' `#!/bin/bash`
  lines are patched to `#!/usr/bin/env bash`), so after a new
  `actions/runner` release download it again into the same folder (GitHub
  stops sending jobs to a runner a month behind).

## Traps: self-hosted runners

- **A killed Windows runner's session lingers**: the next start waits up to
  about two minutes ("Conflict. Retrying until reconnected"), and a job
  queued before it listens can stay queued: cancel it and run it again.
- **`bash` on Windows is WSL's** (`C:\Windows\system32\bash.exe`) unless Git
  Bash comes first: `runner.cmd` puts the portable pwsh and Git Bash first on
  PATH. Windows PowerShell 5 has no `||`.
- **PowerShell variables ignore case** (`$r` is `$R`).
- **An agent's sandbox can't reach the systemd user bus** ("Access denied"):
  a person enables the runner's unit, with `systemctl --user enable --now`.
- **GitHub's free plan stores 500 MB a month**, artifacts and private
  GHCR images together, counted over the month and recounted every few
  hours. Past it, builds fail at `upload-artifact` ("Artifact storage quota
  has been hit", 2026-12-08), so `build.yml`'s uploads keep 3 days
  (`retention-days`).
  The error is in the job's annotations
  (`gh api repos/<repo>/check-runs/<job id>/annotations`), not in the
  build step's log.
- **Goldens follow the locale**: the Linux runner's `.env` has
  `LANG=en_US.UTF-8` (and `LOCALE_ARCHIVE`); with `C.UTF-8` about 47
  goldens differ by about 0.04 %.
- **`docker` on the Linux runner is rootless Podman**: it needs `XDG_RUNTIME_DIR` (in the
  runner's `.env`) and has no Compose plugin (the `images` job uses
  nixpkgs' `docker-compose`). While the runner runs detached from an agent's shell, it
  inherits that shell's sandbox, which has no `/sys/fs/cgroup`: Podman then
  fails with "Error: no such file or directory" unless it goes through the
  user's `podman.socket` (`CONTAINER_HOST` in the `.env`). Never unset it in
  a job.
- **The GHCR images build natively, one architecture per machine**
  (`images.yml`): arm64 on a Mac (Colima's Docker and buildx, pushed by
  digest), then amd64 on Linux with Podman (through `CONTAINER_HOST`), which pushes the
  `X.Y.Z` and `latest` lists of both. Podman's `docker buildx` is
  buildah's and fails the buildx actions ("unknown flag: --builder"); both
  architectures on one Mac ran Colima's 8 GiB VM out of memory, amd64
  under QEMU being about 10 times slower, and even arm64 alone needs more
  than 8 GiB (rs-matter). The Mac job starts its own Colima profile,
  `camstead-ci` (16 GiB), deletes it afterwards with its disk (about 8 GB
  after a release) and puts the Docker context back; the `default` profile
  is left alone. A new package on GHCR is private until a maintainer makes
  it public.

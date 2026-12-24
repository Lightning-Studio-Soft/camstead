# Releasing and deploying

For the maintainers. To build Camstead yourself, see
[`CONTRIBUTING.md`](../CONTRIBUTING.md).

Camstead deploys from GitHub Actions. Nobody runs a deploy from a laptop,
and no AWS keys are stored anywhere: the workflows sign in to AWS
through GitHub's OIDC provider.

| What | When | Workflow |
|---|---|---|
| Dev cloud (`camstead-cloud-dev`, api-dev.mycamstead.com), then its e2e suite | Every merge to main that touches `cloud/`, `hub/`, `contracts/` or the flake | `dev.yml` → `deploy-cloud.yml` |
| Dev builds: hub downloads, Android APK, desktop apps, pointed at the dev cloud | Every merge to main that touches `hub/` or `app/` | `dev.yml` → `build.yml`, published on the rolling [`dev` pre-release](https://github.com/Lightning-Studio-Soft/camstead/releases/tag/dev) |
| A release: version bump, tag, prod cloud, GitHub Release, GHCR images, mycamstead.com downloads, Play internal track, TestFlight | By hand: Actions → **release** → Run workflow (from main) | `release.yml` → `build.yml`, `deploy-cloud.yml` |
| Checks: fmt, clippy, tests, goldens, the site, images | A pull request: what its change can affect, on Linux; the merge queue: the same folders, with the hub on Linux, macOS and Windows (`agent-notes/cloud-and-release.md` "CI and the merge queue") | `ci.yml`, `privacy.yml`, `dco.yml` |

macOS and Windows dev builds run on every merge only while the repository is
public; in a private copy, start `dev.yml` by hand for them.

## Before any build goes out

`make journeys` (in `app/`) must pass before a TestFlight, Play or download
build: the whole app, with its real wiring, against a real hub process and
the local cloud, one tap at a time, and sweeps that open every page and tap
every control (`docs/qa/USER_FLOWS.md`: which flows it covers and which it
doesn't). It runs headless on Linux in about 15 minutes. The
release workflow runs it first (job `journeys`, on the self-hosted NixOS
runner only) and stops before the version is bumped if it fails; for a
build made by hand, run it yourself and paste its summary line
(`journeys: N passed, N known bugs, 0 failed, 0 fixed but still marked`).

A journey marked `KnownBug` is a bug not fixed yet: the run passes while it
fails for that reason. Shipping with one is a maintainer's decision, said in the
release. A `FIXED` result fails the run until its mark comes off.

By hand, because nothing here can drive them (on phones, from TestFlight and
Play internal testing): Apple's StoreKit sheet (buy, cancel, Ask to
Buy) on a sandbox account; Play's billing sheet; an alert on a locked phone,
its picture and its buttons; Sign in with Apple and Google on a phone; live
view away on mobile data. The list is at the end of `docs/qa/USER_FLOWS.md`.

## Cutting a release

1. Actions → **release** → Run workflow, on `main`.
2. Pick the bump (`patch`, `minor`, `major`). The other switches default to
   everything on; turn one off to skip the prod cloud, the downloads (GitHub
   Release, GHCR, mycamstead.com) or the stores.
3. **Dry run** first when the build changed a lot: it builds everything
   from main as it is, Play and App Store Connect only validate, and nothing
   is tagged, deployed or uploaded.

What it does, in order (a step that fails stops the ones after it):

1. **prepare**: `X.Y.Z` from the bump, build number +1, in `hub/Cargo.toml`,
   both `Cargo.lock`s and `app/pubspec.yaml`; commits
   `chore(release): vX.Y.Z (build N)` to main and pushes the `vX.Y.Z` tag.
2. **build**: every download, the Play bundle and the App Store `.ipa`.
3. **cloud**: `camstead-cloud-prod`, then its public routes answer.
4. **publish**: the GitHub Release (downloads, `SHA256SUMS`), the
   `camstead-hub` and `camstead-helper` images on GHCR (`X.Y.Z` and
   `latest`), the downloads at `mycamstead.com/downloads/{hub,app}/X.Y.Z/`
   plus `downloads/app/latest/release.json` (installed desktop apps then
   offer the update), Play's internal track and TestFlight.

Pull requests always run on GitHub's own runners. Pushes to main, dispatches
and releases run on the maintainers' own runners while the `RUNNER_*`
repository variables are set (`agent-notes/cloud-and-release.md` "Self-hosted
runners"): start the Windows runner before a release that builds for Windows,
and stop it afterwards.

To publish the GHCR images of a tag that's already out (the release's images
job failed, say): Actions → **images** → Run workflow on `main` with the tag
(`gh workflow run images.yml -R Lightning-Studio-Soft/camstead --ref main -f tag=vX.Y.Z`).

The website's download links name the release and are written by hand in
`site/hub.html` and `site/download.html`: a release uploads the files but
doesn't change the pages, so after one, change the version there and deploy
the site (`site/AGENTS.md`).

## Where the secrets are

GitHub environments, each deployable from `main` only. Set or refresh them
with `tools/setup_github_repo.sh --sync-secrets`, which reads the gitignored
files listed in [`SECRETS.md`](SECRETS.md) and never prints a value.

| Environment | Used by | Secrets |
|---|---|---|
| `dev` | dev cloud deploy, dev builds | `AWS_DEPLOY_ROLE_ARN`, `APP_ENV_JSON` (the dev cloud's dart-defines), `GOOGLE_SERVICES_JSON`, `ANDROID_DEBUG_KEYSTORE_BASE64` |
| `release` | prod builds (signing) | `APP_ENV_JSON`, `GOOGLE_SERVICES_JSON`, `GOOGLE_SERVICE_INFO_PLIST`, `ANDROID_KEYSTORE_*`, `ANDROID_KEY_*`, `IOS_DIST_P12`, `IOS_DIST_P12_PASSWORD`, `IOS_PROFILES_TGZ`, `MACOS_CERT_P12`, `MACOS_CERT_PASSWORD`, `APPLE_SIGN_IDENTITY` (and `ASC_KEY_*` for notarization), `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, `WINDOWS_SIGNING_JSON` ("Windows signing" below) |
| `prod` | prod cloud deploy, downloads, stores | `AWS_DEPLOY_ROLE_ARN`, `SITE_BUCKET`, `SITE_DISTRIBUTION_ID`, `PLAY_SERVICE_ACCOUNT_JSON`, `ASC_KEY_P8`, `ASC_KEY_ID`, `ASC_ISSUER_ID` |

The Mac downloads are signed with Lightning Studio LLC's Developer ID and
notarized. A build without that certificate (a fork's) is signed ad hoc, and
macOS refuses it when it's downloaded in a browser.

## Windows signing

The Windows downloads are signed as Lightning Studio LLC with Microsoft's
Artifact Signing, by `build.yml`'s `windows-package` job in a prod build, or by
hand on the Windows PC (`hub/release/README.md` "Signing for Windows"; how each
file is checked is there too). A dev build's files are unsigned.

- **No key or password.** The job shows Azure GitHub's own token for the run,
  and Azure lets in this repository's `release` environment, so only runs on
  `main`. It is the only job in `build.yml` with `id-token: write`, and it
  compiles nothing.
- **In Azure** (set up 2026-12-24): an app registration, "camstead release
  signing", with one federated credential whose subject is
  `repo:Lightning-Studio-Soft@<owner id>/camstead@<repository id>:environment:release`
  (the ids: `gh api repos/Lightning-Studio-Soft/camstead/actions/oidc/customization/sub`),
  and one role, "Artifact Signing Certificate Profile Signer", on the one
  certificate profile. To stop it signing, delete that credential.
- **With none of the three secrets** (a fork) the files are unsigned and the run
  warns; with only some of them the job fails.
- **To try it without a release:** Actions → **build** → Run workflow on `main`,
  channel `prod`. It builds and signs, and publishes nothing.
- **To replace published files by hand**, change their lines in `SHA256SUMS` and
  `release.json` (and `downloads/app/latest/`) too, on mycamstead.com and in the
  GitHub release, and refresh those paths in CloudFront (the files are cached
  for a year).

## AWS access

`cloud/infra/github` (Terraform: `cd cloud && make github-plan`, read it,
`make github-apply`) holds GitHub's OIDC provider and two roles:

- `camstead-github-deploy-dev` trusts only this repository's `dev`
  environment;
- `camstead-github-deploy-prod` trusts only its `prod` environment.

Each reaches only its own stack's resources, by name: the stack, its
functions, tables, log groups, roles, schedules, its two APIs and custom
domains, its DNS records. Prod's also writes the website's `downloads/` and
adds the support@ mail rule. Neither can touch the other environment or
anything else in the account.

The function roles a deploy makes are confined too: each must carry the
permissions boundary `camstead-function-boundary-<env>` (this environment's
tables, `/camstead/<env>/` parameters, logs, functions and sockets, email
from the product's domain; prod also its inbound mail and Cloud AI's key),
and a deploy role can't make one without it or take it off. `make
github-check` (after `make github-plan`, read-only, about 10 minutes) tries
the planned policies and every deployed function role's rights in IAM's
simulator.

## The repository's settings

`tools/setup_github_repo.sh --apply` sets the Actions permissions, the
three environments and, on a public repository, the rulesets:

- **main** needs a pull request with `privacy`, `dco` and `ci` green, and
  lands through the merge queue (squash), which checks it once more; no
  approving review is required (only people with write access can queue).
  Admins, and GitHub Actions (for the release's version commit), may
  bypass it.
- **`v*` tags** can be made only by admins and the release workflow.

GitHub Free allows rulesets and required reviewers on public repositories
only. Run `--apply` again after the repository goes public: that also makes
the repository's owner a required reviewer of the `prod` environment.

Run it **right after going public, before any outside pull request**: it also
sets the fork-PR approval to "all external contributors" (GitHub refuses that
while the repository is private), so a first-time contributor's workflows wait
for a maintainer's click.

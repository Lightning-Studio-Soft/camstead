# Contributing to Camstead

Thanks for helping. Camera drivers, brand presets and reports from real
cameras help the most, but fixes and features anywhere are welcome.

**On this page:** [Ways to help](#ways-to-help) ·
[Set up](#set-up) · [Check your work](#check-your-work) ·
[Add a camera brand](#add-a-camera-brand) ·
[Privacy check](#privacy-check) · [Commits and sign-off](#commits-and-sign-off) ·
[Pull requests](#pull-requests) · [Security](#security)

## Ways to help

- **Tell us about your camera.** Try Camstead with it and open a
  [camera report](.github/ISSUE_TEMPLATE/camera_support.yml) with the model
  and firmware.
- **Add a camera brand** (see [below](#add-a-camera-brand)).
- **Fix a bug or build a feature** in the hub (Rust), the app (Flutter) or
  the cloud helpers (Rust).

For anything big, open an issue first so we can agree on the design. Please
follow the [Code of Conduct](CODE_OF_CONDUCT.md). The project's rules
(local first, cameras stay on the home network, security) are in
[`AGENTS.md`](AGENTS.md).

### Never send these

Not in an issue, a pull request or a commit:

- a camera maker's SDK code, libraries or binaries (not even a few lines);
- documents under NDA, or anything a maker gave you in confidence;
- keys, tokens or certificates taken from a maker's app or firmware.

Not sure? Ask in an issue first.

## Set up

### 1. Clone and turn on the privacy hook

```bash
git clone https://github.com/Lightning-Studio-Soft/camstead.git
cd camstead
git config core.hooksPath tools/hooks
```

On Windows, run `git config --global core.autocrlf false` **before**
cloning, so the test fixtures keep their line endings.

### 2. Get the tools

**With Nix (Linux x86_64), one command.** The flake's dev shell has Rust,
Flutter (through FVM), the JDK and the Android SDK:

```bash
nix develop            # everything
nix develop .#rust     # only the hub and the cloud (smaller)
nix develop .#desktop  # adds what the Linux desktop app needs
```

**Without Nix (macOS, Ubuntu, Fedora, Windows):**

1. Build tools: a C/C++ compiler, CMake, `pkg-config`, Python 3, `git`,
   `curl`, `jq` and `sqlite3`.
   - Ubuntu/Debian: `sudo apt-get install -y build-essential clang cmake pkg-config perl python3 git curl jq sqlite3`
   - Fedora: `sudo dnf install -y gcc gcc-c++ clang cmake make pkgconf-pkg-config perl python3 git curl jq sqlite`
   - macOS: `xcode-select --install`, then `brew install cmake pkg-config jq flock fvm cocoapods`
     (full Xcode for iPhone and Mac builds)
   - Windows: Git for Windows, Visual Studio 2022 Build Tools ("Desktop
     development with C++"), Python 3, and NASM for the Windows app.
2. Rust: install [rustup](https://rustup.rs). It picks the pinned version
   from [`hub/rust-toolchain.toml`](hub/rust-toolchain.toml) and
   [`cloud/rust-toolchain.toml`](cloud/rust-toolchain.toml).
3. Flutter: install [FVM](https://fvm.app), then `cd app && fvm install`
   (the version is pinned in [`app/.fvmrc`](app/.fvmrc)). Always use
   `fvm flutter …` or the `make` targets, never a global `flutter`.

The Linux desktop app's packages, the Android emulator and other details:
[`agent-notes/toolchain.md`](agent-notes/toolchain.md) and
[`app/README.md`](app/README.md).

### 3. Run it

**The hub**, against your own cameras (data in `hub/.data/`):

```bash
cd hub && make run       # then `make pair` for a pairing QR code
cd hub && make demo      # no camera: demo cameras at http://127.0.0.1:8182
```

**The app**, on a phone, the emulator or your computer:

```bash
cd app
make env && make l10n && make gen    # once: settings, translations, generated code
fvm flutter run -d linux --dart-define-from-file=env/local.json    # or macos, windows
make run DEVICE=<id>                 # an Android phone or emulator
```

On the first screen, tap **Try demo**: demo mode has illustrated cameras,
events and clips, and needs no hub. To pair with the hub you started, tap
**I have a hub** and scan its QR code, or paste its link.

`make run` first builds the hub into the app, which needs Rust and the
Android NDK and takes a while the first time. iPhones, and the desktop app
as the hub: [`app/README.md`](app/README.md).

**The self-hosted helper** (remote access without Camstead's cloud):
`cd cloud && cargo run -p camstead-selfhost`, or the Docker Compose setup
in [`cloud/selfhost/`](cloud/selfhost/README.md).

## Check your work

Run `make check` in every folder you changed, and paste each summary line
in your pull request:

| Folder | Command | What it runs |
|---|---|---|
| `hub/` | `cd hub && make check` | format, clippy (warnings are errors), all tests, the Python sample driver's tests |
| `cloud/` | `cd cloud && make check` | format, clippy, tests, and a check that the self-hosted parts don't use AWS |
| `app/` | `cd app && make check` | translations, code generation, analyzer, unit, widget and golden tests |

With Nix: `nix develop .#rust -c make check` in `hub/` or `cloud/`.
`app/`'s check needs no Rust build and no emulator.
Before a release, `cd app && make journeys` runs the whole app against a real hub
and the local cloud, headless on Linux ([`docs/qa/USER_FLOWS.md`](docs/qa/USER_FLOWS.md)).

What a change needs:

- **Logic:** unit tests.
- **A screen:** widget tests, and golden tests in the light theme, the dark
  theme and one other. Colors, sizes, fonts and motion come from the theme,
  never hard-coded ([`app/AGENTS.md`](app/AGENTS.md)).
- **A wire format:** fixtures in [`contracts/fixtures/`](contracts/fixtures/),
  checked from both Rust and Dart.

**Goldens.** After a visible change, `cd app && make goldens` redraws them
in `app/test/goldens/`. Open the changed pictures and check them before you
commit.

Windows has no `make`: run `cargo fmt --all -- --check`,
`cargo clippy --workspace --all-targets -- -D warnings` and
`cargo test --workspace` in `hub/` or `cloud/`.

## Add a camera brand

Pick the smallest step that works for your camera:

1. **A preset.** If the camera streams RTSP, add its paths to
   [`hub/crates/camstead-presets/catalog.json`](hub/crates/camstead-presets/catalog.json).
2. **An external driver**, in any language and under any licence. It talks
   JSON-RPC to the hub over stdin and stdout. Start from the Rust SDK
   (`hub/crates/camstead-driver-sdk`) or the Python sample
   (`hub/drivers/sample-python`), then test it with the driver kit:
   ```bash
   cd hub && cargo run -p camstead-driver-kit -- --host <camera ip> --username <user> --password '<password>' -- <your driver command>
   ```
3. **A built-in Rust driver** in `hub/crates/`, with fake-camera tests and
   protocol fixtures (serials, MACs, IPs and passwords taken out).

The guide: [`docs/drivers.md`](docs/drivers.md). The protocol:
[`contracts/driver-protocol.md`](contracts/driver-protocol.md). What's
supported today: [`docs/cameras.md`](docs/cameras.md).

## Privacy check

The repository is public, so nothing from anyone's home goes into it.
**No pictures or video of real homes** (rule 11): screenshots and goldens
use demo mode or drawings. Frames from your own cameras stay out of git.

The hook you turned on runs the check before each commit. Run it on the
whole tree before you push, as CI does:

```bash
tools/privacy_check.sh --all
```

It refuses databases, private keys, `.env` files, recordings and stray
images. To catch your own private strings (camera serials, MAC addresses,
your public IP, your email), list them one per line in `.privacy-denylist`
at the repository root; that file is ignored by git. Never skip the hook
with `--no-verify`. More: [`agent-notes/git-and-privacy.md`](agent-notes/git-and-privacy.md).

## Commits and sign-off

- **Commit messages** follow [Conventional Commits](https://www.conventionalcommits.org/):
  `feat(hub): …`, `fix(app): …`, `docs: …`. Keep each commit to one change.
- **Sign off every commit** with `git commit -s`. This adds
  `Signed-off-by: Your Name <you@example.com>`: your statement, under the
  [Developer Certificate of Origin](https://developercertificate.org/), that
  you wrote the change or have the right to send it. There is **no CLA**.
- **Your licence:** you keep the copyright. Your change is accepted under
  the licence of the folder it touches (MPL-2.0 for most, AGPL-3.0-only for
  `cloud/`, Apache-2.0 for the driver kit and `contracts/`; see the
  [README](README.md#licences)).
- **Code from elsewhere:** MIT or Apache-2.0 code keeps its notice in the
  file and a line in [`NOTICE`](NOTICE). Never copy GPL or AGPL code into
  the hub or the app.
- **New dependencies:** the latest stable version from crates.io or
  pub.dev, pinned.

## Pull requests

Every change reaches `main` through a pull request, the maintainers' too:

- Branch from `main` on your fork, and keep one change per pull request.
- The pull request is squashed into one commit that takes its title and
  description, so title it like a commit: `feat(app): …`, `fix(hub): …`,
  `docs: …`.
- Fill in the [template](.github/PULL_REQUEST_TEMPLATE.md): a short
  summary, the problem, the fix, steps to reproduce it (or to try a new
  feature), how you tested it, and screenshots for anything visible.
- **A change anyone can see shows it:** before and after screenshots in the
  description, from demo mode or the goldens that changed, never a picture
  of a real home. Drag them into the description on GitHub, or run
  `tools/pr_screenshots.sh <number> --goldens`: it keeps them on a
  `pr-assets` branch of your fork and adds them for you.
- Code written with an AI agent is welcome. You answer for it, so read it
  and run it first. Agents find their guide in [`AGENTS.md`](AGENTS.md).

CI checks every pull request:

- **ci:** `make check` for each folder your change can affect, on Linux
  (the hub; the cloud with its local integration tests; the app with
  goldens; the website). The hub on macOS and Windows runs too when you
  change its toolchain, dependencies, build scripts or platform-specific
  code, and the container images when you change what they're built from.
  A change to docs only runs nothing here. `tools/ci/changes.sh` decides;
- **privacy:** `tools/privacy_check.sh --all`;
- **dco:** every commit is signed off.

A maintainer reviews once these pass, then adds the pull request to the
merge queue. The queue checks your change on top of the latest `main`
once more, with the hub on Linux, macOS and Windows (everything, for a
change to the workflows, toolchains or lock files), and merges it only
if that passes. If the queue finds a failure, the pull request comes back
to you with the failing run linked. Hardware changes say which camera
(brand, model, firmware) they were tested on, or that they were tested
against fakes only.

## Security

Don't open a public issue for a vulnerability: email
support@mycamstead.com. Details: [`SECURITY.md`](SECURITY.md).

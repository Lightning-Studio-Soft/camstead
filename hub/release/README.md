# The hub's downloads

For the maintainers. To build the hub for yourself: [`hub/README.md`](../README.md#build-it).

`release.sh` builds the downloads the website's `/hub` page will link to,
for the hub crate's version (`hub/Cargo.toml`, `[workspace.package]`) at
`HEAD`. Nothing here uploads or publishes: that is a maintainer's.

```sh
hub/release/release.sh linux     # Linux x86_64 and arm64
hub/release/release.sh image     # Docker image amd64 (hub/Dockerfile), arm64 (from the arm64 binary)
hub/release/release.sh macos     # macOS arm64 and x86_64, on a Mac
hub/release/release.sh windows   # Windows x86_64, on a Windows PC (needs Rust 1.98.1 there first)
hub/release/release.sh sums      # SHA256SUMS and release.json
hub/release/release.sh all       # linux, image, macos, sums
```

Run it outside `nix develop` or inside, from any folder; it needs `git`,
`docker` (podman's works too), `ssh`/`scp` for the Mac and the Windows PC, and
nothing else. Every build is `CARGO_INCREMENTAL=0`.

| Option (environment) | Step | What it does |
|---|---|---|
| `RELEASE_REF=<commit>` | all | builds that commit's sources (`git archive`) with the scripts of this checkout, instead of `HEAD`'s; `release.json` names it. Give every step the same one: `sums` refuses when the last build was another commit |
| `SIGN_IDENTITY="Developer ID Application: … (TEAM)"` | macos | signs both binaries (hardened runtime, timestamp, identifier `com.mycamstead.hub`) |
| `NOTARY_PROFILE=<notarytool profile>` | macos | with `SIGN_IDENTITY`: notarizes each and asks Gatekeeper |
| `MAC_SESSION=gui` | macos | builds over SSH, then signs and notarizes in a signed-in session ("Signing on a Mac"); default `ssh` |
| `SIGN_KEYCHAIN=<path>`, `NOTARY_KEYCHAIN=<path>` | macos | the one keychain codesign (notarytool) uses; both default to the Mac's login keychain |
| `MAC`, `MAC_DIR`, `MAC_GUI_TIMEOUT` | macos | `<user>@<mac-host>`, `dev/camstead-hub-release`, 7200 s |
| `SIGN_METADATA=<file>` | windows | signs `camstead-hub.exe` with Microsoft's Artifact Signing ("Signing for Windows" below) |
| `PACK_ONLY=1` | windows | builds nothing: signs and packs what the PC built from that commit already |
| `INSTALL_RUST=1`, `SIGN_THUMBPRINT=<sha1>`, `PC`, `PC_DIR` | windows | "Windows" below |

## What comes out

`hub/release/out/<version>/` (gitignored):

| File | Built | Holds |
|---|---|---|
| `camstead-hub-<v>-linux-x86_64.tar.gz` | builder container (Debian bookworm) | `camstead-hub`, `LICENSE`, `NOTICE`, `LICENSES/` (the MIT and Apache-2.0 texts), `README.txt` |
| `camstead-hub-<v>-linux-arm64.tar.gz` | same, cross-compiled with Debian's `aarch64-linux-gnu-gcc` (Raspberry Pi with a 64-bit OS) | same |
| `camstead-hub-<v>-macos-arm64.tar.gz`, `…-macos-x86_64.tar.gz` | a Mac (`mac_build.sh`), packed by `package.sh` | same; macOS 11 or newer |
| `camstead-hub-<v>-windows-x86_64.zip` | a Windows PC (`windows.ps1`), packed by `package.sh` | `camstead-hub.exe`, the same texts with CRLF |
| `camstead-hub-<v>-docker-amd64.tar.gz`, `…-docker-arm64.tar.gz` | `docker build` of `hub/Dockerfile`; arm64 from `image-arm64.Containerfile` | `docker save` of `camstead-hub:<v>` (`:<v>-arm64`); `docker load < file` |
| `SHA256SUMS`, `release.json` | `sums.sh` | sha256 of each file; version, commit, dates, sizes |

- **Sources:** `git archive HEAD` (or `RELEASE_REF`) of `hub/`, `LICENSE`,
  `NOTICE` and `LICENSES` into `hub/release/work/src/`. Commit first: uncommitted
  changes are left out (the script says so). The archives' `README.txt` comes from `readme.sh`.
- **Same bytes for the same commit:** names sorted, the commit's time on
  every file, owner 0, `gzip -n`, `zip -X` (`package.sh`).
- **Caches:** `hub/release/work/` (gitignored, `RELEASE_WORK` elsewhere):
  the unpacked binaries (`staging/<version>/<platform>/`), the Linux
  target folder, cargo's registry, the arm64 image's context.
  It is this checkout's own; never point it at another checkout's.
  Delete it to free the disk (several GB).

## Linux

`linux.Containerfile` is the builder (`camstead-hub-release-builder:1.98.1`:
Rust 1.98.1 bookworm, cmake, clang, the aarch64 cross gcc, zip, file,
binutils). A binary built inside `nix develop` would need nix's own loader, so
the downloads are built in this container instead. Both need glibc 2.34 or
newer (`linux_build.sh` prints the newest symbol each uses; 0.1.0:
`GLIBC_2.34`): Debian 12, Ubuntu 22.04, RHEL 9, Fedora 35, Raspberry Pi OS
(64-bit) bookworm and newer; not Debian 11 or Ubuntu 20.04. The x86_64 one ran
`--help`; the arm64 one is checked with `file` only. Since ADR 0106 both also
link `libstdc++.so.6` (OpenH264 is C++), with only its oldest versions
(`GLIBCXX_3.4`, `CXXABI_1.3`): every glibc system has it (apt and dnf depend
on it), and so does the distroless runtime image.

## Docker

`docker load < camstead-hub-<v>-docker-amd64.tar.gz` (or `-arm64`) gives
`localhost/camstead-hub:<v>` either way (podman names it so), so one compose
file serves both. The image runs as distroless `nonroot` (uid 65532):
a named volume for `/data` works (checked with podman,
`docker run --rm -v camstead-data:/data localhost/camstead-hub:<v> info`),
while a bind-mounted folder owned by your user doesn't ("unable to open
database file") until it belongs to 65532 (`sudo chown 65532:65532 data`).

**"error getting credentials" from `gcloud.auth.docker-helper`** in the image
step: when `docker` is podman, it has no auth file of its own and reads
`~/.docker/config.json`, which may name a gcloud credential helper for another
registry; the base images are public, so build with no credentials at all:
`A=$(mktemp -d); echo '{}' > $A/config.json; echo '{}' > $A/auth.json;
DOCKER_CONFIG=$A REGISTRY_AUTH_FILE=$A/auth.json hub/release/release.sh
image`.

## macOS

`release.sh macos` copies the sources to `~/dev/camstead-hub-release/src` on a
Mac (`MAC=<user>@<mac-host>`, `MAC_DIR`) and runs `mac_build.sh` there. It
installs its own Rust 1.98.1 with both targets into
`~/dev/camstead-hub-release/{rustup,cargo}` the first time (the Mac's own
`~/.rustup` is never changed), builds into its own `target/`, and prints each
binary's `file`, `minos` and signature. The archives are packed on the Linux
machine that started it. It never touches `~/dev/camstead` or
`~/camstead-hub-port`. Without Rosetta on the Mac, only the arm64 binary is
run there (`--help`). The arm64 archive's full run on a Mac, as a user gets it
(Gatekeeper, pairing, a fake ONVIF camera, live view, a recording):
`docs/qa/2026-10-25-hub-downloads-mac/run.sh <out>` after `release.sh macos
sums`.

`mac_build.sh build|sign|all`: `build` is Rust and the two binaries (no
keychain), `sign` signs, notarizes and prints what it made (`file`,
`minos`, the signature, Gatekeeper's verdict, `--version`), `all` both.

Without the publisher's signature the arm64 binary carries the linker's ad-hoc
signature and the x86_64 one none. Both run when downloaded with `curl`
(no quarantine). Downloaded in a browser, Gatekeeper stops them until
`xattr -d com.apple.quarantine camstead-hub`. To open without a warning
they need the publisher's **Developer ID Application: Lightning Studio LLC**
certificate and notarization, both in Camstead's signing keychain on a
Mac ("Signing on a Mac"), so the whole run works over SSH:

```sh
KC=/Users/<user>/dev/camstead/private/apple/distribution/camstead.keychain-db
SIGN_IDENTITY="Developer ID Application: Lightning Studio LLC (365XF65394)" \
  NOTARY_PROFILE=camstead-notary SIGN_KEYCHAIN=$KC NOTARY_KEYCHAIN=$KC \
  SIGN_KEYCHAIN_PASSWORD_FILE=$(dirname $KC)/keychain-password \
  hub/release/release.sh macos
```

A bare binary can't be stapled: Gatekeeper fetches its notarization
ticket online on the first run. Check the archives as a user gets them:
`docs/qa/2026-10-27-mac-signing/check.sh` (README there).

## Signing on a Mac

`codesign` needs the Developer ID identity (certificate and key) in
`SIGN_KEYCHAIN`, and `notarytool` the `camstead-notary` profile in
`NOTARY_KEYCHAIN`. Since 2026-12-09 both are in **Camstead's signing
keychain** on a Mac,
`~/dev/camstead/private/apple/distribution/camstead.keychain-db`
(`app/tool/mac_signing_keychain.sh` sets it up): the identity "Developer ID
Application: Lightning Studio LLC (365XF65394)" (the certificate expires
2028-01-08; key and `.p12` in `private/apple/developer-id/`,
`docs/SECRETS.md`) and a `camstead-notary` profile made from the App Store
Connect API key. `SIGN_KEYCHAIN_PASSWORD_FILE` (that keychain's
`keychain-password`) lets the signing step unlock it in its own SSH session:
unlocking it from another connection doesn't count, as each SSH connection is
its own session. Both default to the Mac's login keychain, which the downloads
don't use. Every signing call names its keychain (`mac_signing.sh`'s
`sign_with_identity` and `notary`), so neither tool searches the rest of the
user's search list. Both scripts that build on a Mac (`release.sh macos`,
`app/release/desktop.sh macos`) can reach it two ways (`MAC_SESSION`):

- **`ssh`** (the default): everything over SSH. With Camstead's keychain and
  `SIGN_KEYCHAIN_PASSWORD_FILE` nothing else is needed. The login keychain is
  locked there ("User interaction is not allowed"), so a signing run works
  only after its user unlocks it in that session: `ssh <user>@<mac-host>
  'security unlock-keychain ~/Library/Keychains/login.keychain-db'` (their
  password).
- **`gui`**: the build over SSH, then the signing phase in a signed-in
  session, where the keychain is unlocked (`mac_session.sh`). It writes
  `MAC_DIR/gui/<name>.command` on a Mac and opens it with `open -a Terminal`:
  a Terminal window shows on the Mac's screen while it signs and notarizes
  (several minutes). The file logs to `<name>.log`, writes `<name>.exit`, and
  closes its own window; the script prints the log as it grows, fails with its
  tail, and says whether the window closed (`<name>.closed`,
  `<name>.closer.log`). Keep the screen unlocked the first time: macOS may ask
  whether codesign may use the key, and nobody can answer it behind the lock
  screen.

Before signing, `mac_signing.sh` (copied beside each `mac_build.sh`)
checks the keychain, that the identity is in it, signs a copy of
`/usr/bin/true` with it and asks `notarytool history`, so a locked
keychain or a missing identity stops the run with the reason. Its `notarize` stops unless Apple answers
`status: Accepted` (printing the submission's log), and prints each
submission's id.

## Windows

`release.sh windows` copies the sources to
`C:\Users\<user>\camstead-hub-release` on a Windows PC
(`PC=<user>@<windows-host>`, `PC_DIR`) and runs `windows.ps1`, which builds
with a Rust 1.98.1 in that folder only, calling the toolchain's own
`cargo.exe` (an SSH session can't start rustup's proxies). The MSVC runtime is
linked statically (`+crt-static`, so no Visual C++ Redistributable is needed;
`-DynamicCrt` turns it off). The first time, `INSTALL_RUST=1
hub/release/release.sh windows` lets `windows.ps1 -InstallRust` put Rust
1.98.1 in that folder alone; after that `release.sh windows` needs no flag;
without the toolchain the script stops and says so. The link prints LNK4217
warnings for `opusic-sys` (its C objects import the CRT's stdio while it's
linked statically): harmless, the exe runs. `SIGN_METADATA=<file>` signs the
exe (next section); `SIGN_THUMBPRINT=<sha1>` signs it with a certificate in the
PC's own store instead (a fork's; we have none).
`windows.ps1` runs in Windows PowerShell 5.1.

## Signing for Windows

The hub's exe and the desktop app (`app/release/desktop.sh windows`) are signed
as "Lightning Studio LLC" with Microsoft's Artifact Signing, since 2026-12-24.
There is no key or password: Microsoft keeps the key and signs for whoever ran
`az login` on the PC and has the role "Artifact Signing Certificate Profile
Signer" on the account.

```sh
SIGN_METADATA=<main checkout>/private/microsoft/artifact-signing/windows_signing.json \
  PC=<user>@<windows-host> PC_DIR=C:/Users/<user>/camstead-hub-release \
  hub/release/release.sh windows sums
```

- **The metadata file** names the account, as SignTool's library reads it:
  `Endpoint`, `CodeSigningAccountName`, `CertificateProfileName`, and
  `ExcludeCredentials` with every sign-in but the Azure CLI's. It holds no
  secret; it stays in `private/` because it is one maintainer's account.
- **The PC needs** SignTool of Windows SDK 22621 or newer, the x64 .NET 8
  runtime, the Azure CLI and Microsoft's client library
  (`winget install -e --id Microsoft.Azure.ArtifactSigningClientTools`).
- **`sign_windows.ps1`** signs a scratch file before the build, so a missing
  sign-in stops it at once. Then it signs and checks each file: valid, our
  name, a timestamp (the certificates last three days; the timestamp keeps the
  signature good). A file with a valid signature stays as it is.
- **"not signed in to Azure":** on the PC, `az login --tenant <the signing
  account's tenant>`. While it is signed in, anything running as that user can
  use the account: `az logout` when done if wanted.
  **Signed in, and it still says so over SSH:** Azure's token for signing lasts
  about an hour, and Windows renews it only in the desktop session. In a window
  there, run `az account get-access-token --scope
  https://codesigning.azure.net/.default`, then sign over SSH within the hour.
- **Signing failed after the build, or came later:** the same command with
  `PACK_ONLY=1` (and `RELEASE_REF`). It stops when the PC's last build was
  another commit.
- **SmartScreen** may still warn about a new signature until enough people
  have run it. The warning then names Lightning Studio LLC.
- **The release workflow signs with the same script**, as an app of its own that
  Azure lets in from GitHub (`docs/RELEASING.md` "Windows signing").

## Hosting

The site's bucket, under `downloads/hub/<version>/`, served at
`https://mycamstead.com/downloads/hub/<version>/<file>`.
`site/scripts/deploy.sh` keeps `downloads/` (it deletes only the site's own
stale keys), and the CloudFront function passes `/downloads/…` through
(`cloud/infra/site/redirects.test.mjs`). Uploading is a maintainer's.

## Traps

- **The Mac's login keychain is locked over SSH** even while the signed-in
  session has it unlocked: `security show-keychain-info` says "User
  interaction is not allowed" (exit 36), codesign `errSecInternalComponent`,
  notarytool `keychainLocked`. Sign in that session (`MAC_SESSION=gui`) or
  unlock it in the SSH session first.
- **Another locked keychain in the search list makes codesign prompt: sign
  with `--keychain` login** (2026-10-27). The search list held another locked
  keychain, and the Developer ID identity was only there. A bare `codesign
  --sign "Developer ID Application: …"` found it, and macOS asked for that
  keychain's password: behind a locked screen codesign failed at once with
  `errSecInternalComponent`; with the screen unlocked a prompt appears.
  `security find-identity -v -p codesigning` without a keychain lists
  identities from every keychain; with the login keychain's path it said 0.
  The scripts name the keychain (`SIGN_KEYCHAIN`, `NOTARY_KEYCHAIN`), and
  agents never unlock, read or change that keychain or the search list.
- **`notarytool store-credentials` without `--keychain` failed in a signed-in
  session** ("User interaction is not allowed", the screen locked; most likely
  the same locked keychain in the list). With `--keychain
  ~/Library/Keychains/login.keychain-db` it stored the profile; the scripts
  pass that `--keychain` on every notarytool call.
- **Two steps at once (`linux`, and `macos` packing) failed with "io:
  read/write on closed pipe"** from podman: the builder's build context was
  this folder, `work/` included, which the Linux build was writing. The
  builders now build from an empty `work/context`.
- **`echo -` prints an empty line in the Mac's zsh** (a lone `-` ends its
  options), which made `mac_gui` read the log's size as the exit code. Remote
  commands print a word instead.

- **Licences in the Docker images:** `LICENSE`, `NOTICE` and `LICENSES/` sit at
  the repository root, outside `hub/` (the image's build context). `release.sh
  image` passes them as the named context `legal` (`--build-context
  legal=<dir>`) and `hub/Dockerfile` copies it to `/usr/share/doc/camstead/`; a
  plain `docker build hub` has an empty `legal` stage and no licence files.

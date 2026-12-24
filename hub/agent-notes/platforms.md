# The hub inside the app, other systems and the console
Read before working on `camstead-embed` (Phone only, the desktop hub), builds for iOS, Android, 32-bit ARM or the desktop app, one hub per computer (`hub.lock`), the hub on macOS or Windows, the release downloads (`hub/release/`), Docker and the Home Assistant add-on, or the hub console (`--dev-http`, `src/dev.rs`, `web/`).

## The hub inside the app

Files: `hub/agent-notes/crates.md` "camstead-embed".

From `hub/`:

| Goal | Command |
|---|---|
| The hub library for the app ("Phone only", `camstead-embed`) | `cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 --platform 26 build --profile embed -p camstead-embed` (Android NDK; armeabi-v7a for 32-bit phones); iOS: `cargo build --profile embed -p camstead-embed --target aarch64-apple-ios` (and `-sim`) on a Mac. The app's `tool/build_native.sh` runs these |
| The hub library for the desktop app (ADR 0109, the desktop hub) | from `app/`: `tool/build_native.sh linux` (in the release builder container), `tool/build_native.sh windows` (from a Linux machine: ships `hub/` to a Windows PC, builds with its Rust and static CRT, copies the DLL back), `tool/build_native.sh macos` (on a Mac, in a copy folder: `docs/qa/2026-10-26-desktop-hub/mac/ship.sh`) |
| One hub per data folder and per computer (`hub.lock`, the API port; `src/instance.rs`) | `cargo test -p camstead-hub --lib instance`, `cargo test -p camstead-hub --test one_hub`, `cargo test -p camstead-embed refuses_a_second_hub` |

The standalone hub and the hub inside the app both call
`instance::claim(data_dir, api_port)` before anything starts and keep the
`HubLock` until they stop: `main.rs::run` (the lock goes with `run`, so a
restore's restart can take it), `camstead-embed`'s `Running` (dropped in
`shut_down`, after the runtime). Subcommands (`pair`, `info`, `devices`)
take no lock: they run beside the hub.

## Traps: the hub inside the app and iOS

- **nix 0.31 with `net` doesn't build for iOS** (2026-10-22, iOS build 19):
  `UtunIfname` and `KextControl` use `libc::SYSPROTO_CONTROL`, which libc
  defines for macOS only, and rs-matter turns `net` on. `hub/vendor/nix` is
  nix 0.31.3 with them limited to macOS, through `[patch.crates-io]`
  (`hub/vendor/README.md`). Nothing on Linux builds for iOS: a new
  dependency's iOS break shows only on a Mac (`tool/build_native.sh ios`),
  so build it there before an iOS release.
- **No Matter in the iOS library** (2026-10-25, ADR 0102; App Store
  guideline 2.5.17 wants any non-Apple Matter component in an iOS app
  CSA-certified).
  - `camstead-matter` is a `cfg(not(target_os = "ios"))` dependency of
    `camstead-embed` and `camstead-hub`, and both factory lists carry
    `#[cfg(not(target_os = "ios"))]`. The catalog then leaves the Matter
    preset out of the iPhone app's own hub.
  - Check after a build: `nm -gU libcamstead_embed.dylib | grep -c
    ' _camstead_'` is 13, and `strings` finds no `camstead_matter` or
    `rs_matter`.
  - Don't add a Matter dependency to another crate that iOS builds.
    Android and the hubs keep Matter.
- **C++ in the Android library links libc++ statically** (2026-10-25,
  OpenH264 in `camstead-picture`, ADR 0106). The cc crate's default on
  Android is `libc++_shared.so`, which the app doesn't ship, so
  `libcamstead_embed.so` would build but not load on a phone.
  `hub/.cargo/config.toml` sets `CXXSTDLIB_<android target>=c++_static`,
  and `camstead-picture/build.rs` adds `c++abi` (the NDK's `libc++.a` is
  `INPUT(-lc++_static -lc++abi)`). Check after a build: `readelf -d
  libcamstead_embed.so | grep NEEDED` lists only `libdl`, `libm`, `libc`.
  A new C++ dependency gets the same. iOS links the system `libc++`.
- **The hub inside the app also runs on 32-bit ARM phones** (armeabi-v7a,
  2026-10-18), where `usize` is 32 bits. A `u64 as usize` from a file or
  the network (a box size, an offset, a byte range) silently truncates
  there, and `a + b` on offsets wraps in release builds. Use
  `usize::try_from` and `checked_add` (`camstead-media`'s fMP4 reader,
  the archive's Range fallback). `AtomicU64` is fine on armv7. Check a
  change with `cargo ndk -t armeabi-v7a --platform 26 clippy --profile
  embed -p camstead-embed -- -D warnings`.
- **reqwest's `rustls` feature fails on Android inside the app**
  (2026-10-11). It verifies through rustls-platform-verifier, which needs
  Android's Java context, so every HTTPS call from the hub inside the app
  failed (push, relay, the rendezvous lookup, Away alerts). Build clients
  with `crate::http::client_builder()`, which uses webpki-roots on Android.

## Traps: the desktop hub

- **Binding the port isn't enough to find another hub on macOS** (2026-10-27).
  Rust's `TcpListener::bind` sets `SO_REUSEADDR` on Unix, and on macOS that
  lets `127.0.0.1:8443` (the app's hub in this computer only mode) and
  `0.0.0.0:8443` (the standalone hub) listen side by side.
  `instance::port_free` connects to loopback instead: any listener there,
  wildcard or not, answers.
- **`hub.lock` is per open file, not per process** (`flock`, `LockFileEx`):
  the hub inside the app must drop its lock before it starts again in the
  other mode in the same process, or its second start refuses its own folder.
  `shut_down` drops it last, after the runtime.
- **The Linux hub library is built in the release builder container** (glibc
  2.36): it needs glibc 2.34 and `GLIBCXX_3.4` at most and links
  `libstdc++.so.6`. `build_native.sh linux` prints that from the container, as
  a NixOS PATH outside `nix develop` has no `file` or `readelf`. A nix build
  would ask for the nix loader's glibc.
- **The Windows DLL links the MSVC runtime statically** (`-C
  target-feature=+crt-static`), so a fresh Windows loads it with no Visual C++
  Redistributable; check with `objdump -p camstead_embed.dll` (`nix shell
  nixpkgs#binutils`): only system DLLs, 13 `camstead_*` exports.
- **The macOS dylib keeps Matter** (only iOS leaves it out, ADR 0102) and is
  built for macOS 11 (the app needs 12) with `-install_name
  @rpath/libcamstead_embed.dylib`. Flutter joins the two into a universal
  `Contents/Frameworks/camstead_embed.framework` (install name
  `@rpath/camstead_embed.framework/camstead_embed`) and signs it with the app
  (ad hoc in a local build; phase 5 signs it with the Developer ID and the
  hardened runtime before notarizing).

## macOS and Windows

From `hub/`:

| Goal | Command |
|---|---|
| The hub on macOS or Windows (hub/README.md "Mac and Windows") | macOS: `make check`, `cargo build --release -p camstead-hub`; Windows (no make): `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (`-j 8` on a PC in use: 32 jobs ran out of memory on one), `python -m unittest discover -s drivers/sample-python`. A real run on a Mac or a PC (pair, the camera, a snapshot, live video in headless Chrome, a recording), from a Linux machine under the camera lock: `../docs/qa/2026-10-18-hub-macos-windows/run.sh mac\|windows <out>` (README there) |

## Traps: macOS and Windows

- **Windows builds need NASM for aws-lc-sys** unless it may use its own
  prebuilt objects: `hub/.cargo/config.toml` sets `AWS_LC_SYS_PREBUILT_NASM`
  (no effect elsewhere). With Visual Studio 2026 installed, the cmake crate
  asks for the "Visual Studio 18 2026" generator, which CMake before 4.2
  doesn't have (`opusic-sys` fails): `CMAKE_GENERATOR=Visual Studio 17 2022`,
  or a newer CMake.
- **Windows has no exec.** A restore's restart (`main.rs::restart_hub`) starts
  the hub again as a child on the same console and waits for it. The runtime
  is shut down first (`shutdown_timeout`), so the ports and the database are
  free. Not exercised on Windows yet (it needs a backup).
- **Ctrl+C can't be sent to another process group on Windows**: drivers start
  with CREATE_NEW_PROCESS_GROUP (Ctrl+C in the hub's console stays the hub's),
  and a program stops a hub it started with Ctrl+Break to its group
  (`tests/shutdown.rs`). Closing the console window ends the hub at once:
  tokio's close handler returns right away, and Windows then ends the process.
- **Tests that assume Unix, fixed for Windows** (2026-10-18): the scripted
  drivers need a POSIX `sh` (Git for Windows' `bin\sh.exe` is found by path,
  or the test is skipped); the samples have `.exe` (`EXE_SUFFIX`);
  `/nonexistent/…` isn't absolute there (no drive). And `disk::space` now
  measures Windows disks (it said `(0, 0)`, never full): one PC's C: was 94 %
  full, so the exports test sets `keepFreePercent` 1 rather than depend on the
  machine's disk.
- **Windows ends a UDP socket's reads on an ICMP bounce**: when a datagram it
  sent comes back "port unreachable", the next `recv` fails with
  `ConnectionReset` (WSAECONNRESET; "TTL expired" gives WSAENETRESET), and a
  read loop that stops on errors ends its session (eufy, SimpliSafe and the
  other cloud-key WebRTC senders, TUTK, Xiaomi, Nest, Home Assistant, the
  Matter node, and the fakes in their tests). Linux and macOS don't report it.
  Every UDP socket comes from `camstead-udp` (`bind`, `bind_std`, `from_std`;
  `ignore_resets` for a socket2 socket), which turns `SIO_UDP_CONNRESET` and
  `SIO_UDP_NETRESET` off; `hub/clippy.toml` refuses std's and tokio's plain
  binds. A socket2 UDP socket can't be refused there: hand it to
  `camstead_udp::from_std` or call `ignore_resets`. str0m is sans-IO, so
  WebRTC's sockets are the hub's own; a new library that opens UDP sockets
  itself isn't covered.
- **Hyper-V and WSL reserve TCP port ranges inside UDP's dynamic ports**
  (`netsh int ipv4 show excludedportrange protocol=tcp`; 58045-58799 on one
  PC): a test that binds UDP port 0 and then TCP on the same number can get
  WSAEACCES (10013, `PermissionDenied`). The Matter fake's `bind_pair` picks
  again.
- **An IPv6 socket on Windows is IPv6-only** unless `set_only_v6(false)`
  (Linux and macOS default to dual stack): a connect to an IPv4-mapped address
  (`::ffff:a.b.c.d`) from one fails. The Matter node keeps peers as mapped
  addresses for its dual-stack UDP socket, and rs-matter's TCP connected with
  an IPv6 socket, so on Windows commissioning waited 90 s for its UDP fallback
  and a restored camera didn't answer. `node.rs`'s `PlainTcp` connects to IPv4
  peers as plain IPv4, and the node's TCP listener is dual-stack like its UDP
  socket.
- **Windows lists virtual adapters with low addresses**: WSL's `vEthernet (WSL
  (Hyper-V firewall))` at 172.x came before the Wi-Fi address in the pairing
  QR. `net.rs` puts virtual adapters (vEthernet, Hyper-V, WSL, Docker,
  VirtualBox, VMware, bridges, veths) after the physical ones on every OS, and
  keeps them: a Hyper-V external switch or a Linux `br0` holds the host's own
  LAN address.
- **A Windows hub is reachable only on a Private network**: the downloads'
  firewall rule is `-Profile Private` on purpose, and Windows often puts Wi-Fi
  on Public (seen on one: every LAN request timed out while SSH answered). The
  READMEs say where to set it to Private.
- **The hub's log colours its field names** (`report=` is wrapped in escapes):
  strip them before matching a field (QA scripts on macOS and Windows).

macOS's time zone database: `hub/agent-notes/camera-settings.md` "Traps: camera time".

## Release downloads

The files mycamstead.com's `/hub` page will link to, built but not published
(uploading, signing and notarizing are a maintainer's: rule 9). Everything is
built from `git archive HEAD`, so commit first. Details:
`hub/release/README.md`. From the repository root:

| Goal | Command |
|---|---|
| Linux x86_64 and arm64 (`.tar.gz`; a Debian bookworm container, arm64 cross-compiled with no emulation) | `hub/release/release.sh linux` |
| The Docker images, saved (amd64 from `hub/Dockerfile`; arm64 from the arm64 binary, after `linux`) | `hub/release/release.sh image` |
| macOS arm64 and x86_64 on a Mac (`~/dev/camstead-hub-release`, its own Rust; never `~/dev/camstead`) | `hub/release/release.sh macos`; signed and notarized: `SIGN_IDENTITY=… NOTARY_PROFILE=camstead-notary MAC_SESSION=gui`, the identity in the login keychain (`SIGN_KEYCHAIN`; `hub/release/README.md` → "Signing on a Mac") |
| A given commit's sources (with this checkout's scripts) | `RELEASE_REF=<commit>` for every step |
| Windows x86_64 on a Windows PC (`%USERPROFILE%\camstead-hub-release`; needs Rust 1.98.1 there: `windows.ps1 -InstallRust`) | `hub/release/release.sh windows`; signed: `SIGN_METADATA=<file>` (`hub/release/README.md` "Signing for Windows") |
| `SHA256SUMS` and `release.json`; pack again after a README change | `hub/release/release.sh sums`; `release.sh package` |

Output: `hub/release/out/<version>/` and caches in `hub/release/work/`
(both gitignored, and in `hub/.dockerignore`). The archive's
`README.txt` comes from `hub/release/readme.sh`: keep it true to
`hub/README.md`. The desktop app's downloads (the
app with this hub inside) follow the same model: `app/release/README.md`.

## Traps: release downloads

- **A binary built in `nix develop` doesn't run on other Linux systems**: its
  loader is `/nix/store/…/ld-linux-x86-64.so.2`. The downloads are built in a
  Debian bookworm container (`hub/release/linux.Containerfile`).
- **Without QEMU and binfmt**, `docker build --platform linux/arm64` can't run
  a `RUN` step. The arm64 binary is cross-compiled (`aarch64-linux-gnu-gcc`,
  `CC_aarch64_unknown_linux_gnu`…), and its image
  (`image-arm64.Containerfile`) only copies it onto distroless.
- **The Mac's login keychain is locked over SSH** (sign with
  `MAC_SESSION=gui`), and another locked keychain in the search list makes
  codesign prompt: the scripts sign with `--keychain` login (`SIGN_KEYCHAIN`)
  and never touch any other keychain (`hub/release/README.md` →
  "Traps").
- **A Mac may have no Rosetta, and its rustup no x86_64 target**:
  `mac_build.sh` keeps its own Rust in `~/dev/camstead-hub-release/rustup`,
  and only the arm64 binary is run there.
- **The Linux binaries link `libstdc++.so.6`** since OpenH264 (C++, ADR 0106).
  Keep it to the oldest symbol versions, so any glibc system and distroless's
  `cc` image (it has `libstdc++6`) run it. Check after a build: `readelf -V
  camstead-hub | grep -o 'GLIBCXX_[0-9.]*' | sort -uV` says only `GLIBCXX_3.4`
  (2026-10-25). macOS links the system's `libc++`, Android its static libc++
  ("Traps: the hub inside the app and iOS").
- **A system without CA certificates** (stock `ubuntu:24.04` or `debian:12`
  images, LXC templates, stripped NAS systems: no `ca-certificates`) made
  reqwest's own verifier refuse to build a client, and the hub panicked at
  start (Ring's client, 2026-11-18). Every TLS client takes its roots from
  `camstead_core::tls` (`roots()`, `client_config()`, `http_client_builder()`,
  `http_client()`): the system's, else Mozilla's bundled ones, with one info
  line ("no CA certificates on this system"). A new client goes through it,
  never `reqwest::Client::new()` or a bare `Client::builder()` for the web (a
  camera's own certificate, pinned or accepted on the LAN, keeps its own
  configuration). Check a download in a stock container: `docker run --rm
  --network host -v <dir>:/hub:ro ubuntu:24.04 /hub/camstead-hub --data-dir
  /tmp/d --no-cloud run`.

## Docker and the Home Assistant add-on

From `hub/`:

| Goal | Command |
|---|---|
| Home Assistant add-on | `config.yaml`, `build.yaml` and `DOCS.md` here, `repository.yaml` at the repo root; Home Assistant builds `Dockerfile` from this folder with `RUNTIME=latest` (root). Options come from `/data/options.json` (`cloud_url`, `advertise`, `turn_url`, `turn_secret`, `mqtt_url`, `mqtt_password`, `mqtt_prefix`, `mqtt_discovery_prefix`); keep `version` equal to the crate's (test). Lint: build `frenck/action-addon-linter`'s `src/` image and run it with `-e INPUT_PATH=/addon -v $PWD:/addon` |
| Container image (41 MB, distroless, non-root) | `docker build -t camstead-hub .`, or `docker compose up -d` (host networking, data in the named volume `camstead-data`) |

- **The Supervisor's `/data` belongs to root**: an add-on image running as
  distroless `nonroot` can't create `hub.db`. `build.yaml` builds the add-on with
  `RUNTIME=latest`; plain Docker keeps `nonroot`.
- **Plain Docker can't write a bind-mounted folder you own** (2026-10-25):
  the image's `nonroot` is uid 65532, so compose's old `./data:/data` failed
  with "unable to open database file". `docker-compose.yml` uses the named
  volume `camstead-data` (Docker creates it writable for the image's user);
  a folder works once `sudo chown 65532:65532` it.

## The hub console

`make demo`, `make web-assets`, the benchmark and simulated detections: `hub/AGENTS.md` "Commands". From `hub/`:

| Goal | Command |
|---|---|
| A camera's PTZ motor position / Wi-Fi signal / settings (dev page running) | `curl http://127.0.0.1:8181/dev/cameras/<id>/ptz` / `…/wifi` (Baichuan) / `…/settings/<section>` (read only, as the owner sees them) |

## Traps: the hub console

- **The hub console (`--dev-http`, `src/dev.rs`, `web/`) uses copies of the app's
  themes and fonts**: Docker builds see only `hub/`. `dev::tests` fails when the
  copies drift or a new theme file isn't listed in `dev.rs`; run `make web-assets`.
  Colors, radii, shadows and fonts come from the theme JSON as CSS custom
  properties: no literal colors in `console.css` outside the Lagoon fallback.
  Headless screenshots need `--force-prefers-reduced-motion`, or they catch
  entrance animations half way.
- **The hub never reads the app's folder at build time** (2026-10-12): its
  Docker image builds from `hub/` alone. The console's themes
  and fonts (`web/`) and `make demo`'s pictures (`examples/demo/`) are
  copies the app's `make themes` refreshes (`make web-assets APP=…`); the
  tests that compare them skip when no app is next to the hub
  (`CAMSTEAD_APP_ASSETS` points them at one).
- **The hub console stops a viewer when the camera isn't online** (a
  reconnect makes an RTSP camera `connecting`): a QA viewer that must
  ride through one uses `?soak=` (it keeps its session).

## Traps: the pairing QR in a terminal

- **The QR's characters draw its dark squares in the text colour**, so a
  dark terminal shows it light on dark, and phones' scanners can't read
  it (2026-12-08, a real iPhone). `pairing::terminal_qr` wraps each
  line in black text on a bright white background (`\x1b[30;107m`); with
  `NO_COLOR`, or a Windows console that refuses colour codes, it prints
  the characters alone (right on a light terminal). Check a change in a
  real terminal: xterm on Xvfb, a screenshot, `zbarimg` (open the font's
  thin seams first: `magick … -morphology Open Rectangle:1x3`).
- **One terminal draws block characters short**, leaving a dark stripe under
  every row: no drawing of ours reads there. Pair with a picture of the
  link instead (`qrencode -t PNG`), or from another terminal.

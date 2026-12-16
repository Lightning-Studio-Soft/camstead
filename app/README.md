# Camstead App

Cross-platform Flutter app for **iOS, Android, macOS, Windows, and Linux**, with an optional embedded Rust hub (`camstead-embed` over FFI).

## Runtime Modes

1. **Paired to a Home Hub:** connects directly over pinned LAN HTTPS + WebRTC at home, and peer-to-peer (or TURN) away from home via Tailscale/WireGuard, your own [`camstead-helper`](../cloud/selfhost/README.md), or optional Camstead Cloud.
2. **This phone, and Use as hub (Android & iOS):** embeds the Rust hub inside the app so you can use cameras on home Wi-Fi with no separate server, or plug in a spare Android phone as a dedicated home hub.
3. **This Computer (macOS, Windows & Linux):** runs the home hub inside the desktop app (`8443/tcp` and `8555/udp`), stays in the menu bar / system tray when closed, and can launch automatically at sign-in.

---

## See it run

With the tools below and `make env && make l10n && make gen` done once:

| On | Run, from `app/` |
|---|---|
| This computer (Linux, Mac, Windows) | `fvm flutter run -d linux --dart-define-from-file=env/local.json` (or `-d macos`, `-d windows`) |
| An Android phone or emulator | `make run DEVICE=<id>` (`fvm flutter devices` lists them; this builds the hub into the app first, which needs Rust and the NDK) |
| An iPhone or the Simulator | `tool/build_native.sh ios`, then `fvm flutter run -d <id> --dart-define-from-file=env/local.json` |

Tap **Try demo** on the first screen: no hub and no camera needed.

---

## Quick Start (Tests & Analyzer)

You do **not** need a camera, an emulator, or a Rust build to run the app's static checks, unit tests, widget tests, and golden tests (`camstead_hub_native`'s build hook automatically skips missing native desktop libraries during `flutter test`):

```bash
cd app
make check          # creates env/local.json from example, generates l10n & mocks, runs flutter analyze + all tests
```

---

## Prerequisites

### With Nix (Linux `x86_64`)

```bash
nix develop              # Flutter (FVM), Rust, JDK 21, and Android SDK/NDK
nix develop ..#desktop   # Linux desktop GTK/libmpv/libsecret/ayatana headers
```

### Without Nix (macOS, Ubuntu/Debian, Fedora, Windows)

1. **Flutter via [FVM](https://fvm.app):**
   ```bash
   dart pub global activate fvm   # or: brew install leoafarias/fvm/fvm
   cd app && fvm install          # installs the exact Flutter version pinned in .fvmrc
   ```
   *(The `Makefile` uses FVM's pinned Flutter automatically when installed under `~/fvm`, or falls back to `flutter` on `PATH`.)*

2. **Target-specific SDKs (install only for the platforms you want to build):**
   - **Android:** JDK 21, Android SDK (`ANDROID_HOME`) with NDK `28.2.13676358`, Rust (`rustup`), and `cargo-ndk` (`cargo install cargo-ndk`). On a Mac, also `brew install flock`.
   - **iOS & macOS:** Xcode (`sudo xcode-select -s /Applications/Xcode.app/Contents/Developer`), CocoaPods (`brew install cocoapods flock`), and Rust (`rustup`).
   - **Linux Desktop (Ubuntu 22.04+ / Debian 12+):**
     ```bash
     sudo apt-get install -y clang cmake ninja-build pkg-config \
       libgtk-3-dev libsecret-1-dev libepoxy-dev libmpv-dev libayatana-appindicator3-dev
     ```
     *(Note: `libmpv` 0.40+ is recommended on X11 sessions for clip playback; `app/release/desktop.sh linux` bundles `libmpv` 0.41 automatically inside the AppImage.)*
   - **Windows Desktop:** Visual Studio 2022 (*Desktop development with C++* + CMake), **NASM** on `PATH` (needed by `webcrypto`'s BoringSSL build), and Rust (`rustup`). Set `git config --global core.autocrlf false` before cloning on Windows.

---

## Building the Embedded Hub Library (`camstead-embed`)

- **Required before building for Android or iOS** (`packages/camstead_hub_native/hook/build.dart` fails mobile builds if `libcamstead_embed` is missing so a phone app never ships without Phone-only mode).
- **Optional for desktop client builds** (needed if you want **This computer** hub mode enabled; without it, the desktop app still runs and pairs with external hubs).

### Android (Linux / macOS)
```bash
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
cargo install cargo-ndk
cd app && make native     # runs tool/build_native.sh android
```

### iOS (macOS)
```bash
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
cd app && tool/build_native.sh ios
```

### macOS Desktop (`macos-arm64` & `macos-x64`)
```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cd app && tool/build_native.sh macos
```

### Linux Desktop (`linux-x64`)
```bash
# Reproducible Debian Bookworm Docker build (compatible with glibc 2.34+):
cd app && tool/build_native.sh linux

# Or quick local build for your own machine:
cargo build --manifest-path ../hub/Cargo.toml --profile embed -p camstead-embed
mkdir -p packages/camstead_hub_native/native/linux-x64
cp ../hub/target/embed/libcamstead_embed.so packages/camstead_hub_native/native/linux-x64/
```

### Windows Desktop (`windows-x64`, PowerShell)
```powershell
$env:RUSTFLAGS = "-C target-feature=+crt-static"
cargo build --manifest-path ..\hub\Cargo.toml --profile embed -p camstead-embed
New-Item -ItemType Directory -Force packages\camstead_hub_native\native\windows-x64 | Out-Null
Copy-Item ..\hub\target\embed\camstead_embed.dll packages\camstead_hub_native\native\windows-x64\
```

---

## Environment Files (`env/*.json`)

Real `env/*.json` files are gitignored; only `*.example.json` templates are committed:
- **`env/local.example.json` → `env/local.json`** (created automatically by `make env`): enables the in-app dev/demo menu in debug builds and keeps `RENDEZVOUS_URL` empty (LAN-only) unless pointed at a local `camstead-cloud` (`http://127.0.0.1:8787`, or `http://10.0.2.2:8787` from the Android emulator).
- **`env/prod.example.json`**: production endpoint defaults (`https://api.mycamstead.com` and `wss://rendezvous.mycamstead.com`, `DEV_MENU: false`).

---

## Common Commands

| Command | Description |
|---|---|
| `make check` | Merge ARB files, `gen-l10n`, `build_runner`, `flutter analyze`, and all unit/widget/golden tests |
| `make run DEVICE=<id>` | Build `native`, then run on an Android device (the first running emulator without `DEVICE`). On a computer, see [See it run](#see-it-run) |
| `make native` | Build the Android embedded hub `.so` libraries (`arm64-v8a`, `armeabi-v7a`, `x86_64`) |
| `make apk` | Build `native` + a debug Android APK |
| `make goldens` | Regenerate Alchemist golden PNGs (`TZ=America/New_York`; review `git diff` carefully) |
| `make l10n` | Merge `lib/l10n/fragments/*.arb` into `app_en.arb` and regenerate Dart localizations |
| `make themes` | Regenerate built-in theme JSON specs (`assets/themes/`) |
| `make licenses` | Sync embedded Rust/C crate attributions into `assets/licenses/hub-licenses.json` |

For architecture conventions, design-system rules (all colors, radii, fonts, and motion come from the active `ThemeSpec`), and contributor guidelines, see **[`../CONTRIBUTING.md`](../CONTRIBUTING.md)** and **[`AGENTS.md`](AGENTS.md)**.

#!/usr/bin/env bash
# Builds the hub library the app embeds ("Just this phone", ADR 0018; the
# desktop hub, ADR 0109) into packages/camstead_hub_native/native/
# (gitignored), where its build hook picks it up.
#   tool/build_native.sh android   # Linux/macOS with ANDROID_HOME + cargo-ndk (or `nix develop`)
#   tool/build_native.sh ios       # on macOS (rustup 1.98.1 with the iOS targets)
#   tool/build_native.sh macos     # on macOS: arm64 and x86_64
#   tool/build_native.sh linux     # x86_64 in the hub's Debian bookworm
#                                  # builder container (never a nix-built .so: it
#                                  # would need the nix loader)
#   tool/build_native.sh windows   # on Windows locally, or over SSH when PC=user@host
#                                  # is set (static CRT)
# Android: every ABI the bundle ships Flutter for, so no phone gets an app
# without its hub: arm64-v8a, armeabi-v7a (32-bit phones, often the old ones
# kept as the hub) and x86_64 (emulators).
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
hub="$here/../hub"
out="$here/packages/camstead_hub_native/native"
profile=embed

case "${1:-}" in
  android)
    : "${ANDROID_HOME:?set ANDROID_HOME (or run inside nix develop)}"
    export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_HOME/ndk/28.2.13676358}"
    (cd "$hub" && cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 --platform 26 build --profile "$profile" -p camstead-embed)
    for pair in "aarch64-linux-android:android-arm64" "armv7-linux-androideabi:android-arm" "x86_64-linux-android:android-x64"; do
      triple=${pair%%:*}; dir=${pair##*:}
      mkdir -p "$out/$dir"
      cp "$hub/target/$triple/$profile/libcamstead_embed.so" "$out/$dir/"
    done
    ;;
  ios)
    # Xcode.app unless DEVELOPER_DIR names another (an Xcode update waiting for its first launch).
    export DEVELOPER_DIR=${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer} IPHONEOS_DEPLOYMENT_TARGET=15.0
    for pair in "aarch64-apple-ios:ios-arm64" "aarch64-apple-ios-sim:ios-sim-arm64"; do
      triple=${pair%%:*}; dir=${pair##*:}
      (cd "$hub" && cargo +1.98.1 build --profile "$profile" -p camstead-embed --target "$triple")
      mkdir -p "$out/$dir"
      cp "$hub/target/$triple/$profile/libcamstead_embed.dylib" "$out/$dir/"
    done
    ;;
  macos)
    export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer MACOSX_DEPLOYMENT_TARGET=11.0
    export CARGO_INCREMENTAL=0
    rel="$HOME/dev/camstead-hub-release"
    if [ -x "$rel/cargo/bin/cargo" ]; then
      export RUSTUP_HOME="$rel/rustup" CARGO_HOME="$rel/cargo"
      export PATH="$CARGO_HOME/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
      export RUSTUP_TOOLCHAIN=1.98.1-aarch64-apple-darwin RUSTUP_AUTO_INSTALL=0
    fi
    for pair in "aarch64-apple-darwin:macos-arm64" "x86_64-apple-darwin:macos-x64"; do
      triple=${pair%%:*}; dir=${pair##*:}
      # Loaded from the app's Frameworks folder (Flutter wraps it in a
      # framework there and signs it with the app).
      (cd "$hub" && RUSTFLAGS="-C link-arg=-Wl,-install_name,@rpath/libcamstead_embed.dylib" \
        cargo build --profile "$profile" -p camstead-embed --target "$triple")
      mkdir -p "$out/$dir"
      cp "$hub/target/$triple/$profile/libcamstead_embed.dylib" "$out/$dir/"
      echo "$dir: $(file -b "$out/$dir/libcamstead_embed.dylib")"
      echo "$dir: $(otool -D "$out/$dir/libcamstead_embed.dylib" | tail -1), minos $(otool -l "$out/$dir/libcamstead_embed.dylib" | awk '/LC_BUILD_VERSION/{f=1} f&&/minos/{print $2; exit}')"
    done
    ;;
  linux)
    # The hub's Linux release builder (hub/release/linux.Containerfile):
    # glibc 2.36, so the library loads on any recent distribution, like the
    # hub's own downloads. Caches under hub/release/work/embed-linux.
    image=camstead-hub-release-builder:1.98.1
    work="$hub/release/work/embed-linux"
    mkdir -p "$work/target" "$work/registry" "$work/git"
    docker build -q -t "$image" -f "$hub/release/linux.Containerfile" "$hub/release" > /dev/null
    # Then what it links and the newest glibc and libstdc++ symbols it
    # needs (the oldest systems it loads on), with the builder's binutils.
    so=/target/x86_64-unknown-linux-gnu/$profile/libcamstead_embed.so
    docker run --rm \
      -v "$(cd "$hub" && pwd):/src/hub:ro" -v "$work/target:/target" \
      -v "$work/registry:/usr/local/cargo/registry" -v "$work/git:/usr/local/cargo/git" \
      -e CARGO_TARGET_DIR=/target -e CARGO_INCREMENTAL=0 -w /src/hub "$image" bash -c "
        cargo build --locked --profile $profile -p camstead-embed --target x86_64-unknown-linux-gnu &&
        echo \"linux-x64: \$(file -b $so)\" &&
        echo \"linux-x64: needs \$(readelf -d $so | grep -o 'Shared library: \[[^]]*' | cut -d[ -f2 | tr '\n' ' ')\" &&
        echo \"linux-x64: newest \$(readelf -V $so | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1), \$(readelf -V $so | grep -o 'GLIBCXX_[0-9.]*' | sort -uV | tail -1)\""
    mkdir -p "$out/linux-x64"
    cp "$work/target/x86_64-unknown-linux-gnu/$profile/libcamstead_embed.so" "$out/linux-x64/"
    ;;
  windows)
    case "$(uname -s)" in
      MINGW* | MSYS* | CYGWIN*)
        (cd "$hub" && RUSTFLAGS="-C target-feature=+crt-static" cargo build --profile "$profile" -p camstead-embed)
        mkdir -p "$out/windows-x64"
        cp "$hub/target/$profile/camstead_embed.dll" "$out/windows-x64/camstead_embed.dll"
        ;;
      *)
        pc=${PC:?set PC=user@windows-host (or run directly on Windows)}
        rel=${PC_DIR:?set PC_DIR=C:/path/to/camstead-hub-release}
        app=${PC_APP:-}
        list=$(mktemp)
        tarball=$(mktemp --suffix=.tar)
        trap 'rm -f "$list" "$tarball"' EXIT
        git -C "$hub/.." ls-files --cached --others --exclude-standard hub contracts LICENSE NOTICE LICENSES | grep -v '^hub/release/' > "$list"
        tar -C "$hub/.." -cf "$tarball" -T "$list"
        ssh -o BatchMode=yes "$pc" "powershell -NoProfile -Command \"New-Item -ItemType Directory -Force '$rel' | Out-Null\""
        scp -q -o BatchMode=yes "$tarball" "$pc:$rel/embed-src.tar"
        scp -q -o BatchMode=yes "$here/tool/build_native_windows.ps1" "$pc:$rel/build_native_windows.ps1"
        ssh -o BatchMode=yes "$pc" "powershell -NoProfile -ExecutionPolicy Bypass -File $rel/build_native_windows.ps1 -Root $rel -AppDir '$app'"
        mkdir -p "$out/windows-x64"
        scp -q -o BatchMode=yes "$pc:$rel/bin-embed/camstead_embed.dll" "$out/windows-x64/camstead_embed.dll"
        echo "windows-x64: sha256 $(sha256sum "$out/windows-x64/camstead_embed.dll" | cut -d' ' -f1)"
        ;;
    esac
    ;;
  *)
    echo "usage: $0 android|ios|macos|linux|windows" >&2
    exit 2
    ;;
esac
ls -la "$out"/*/

{
  description = "Camstead development shells: hub and cloud (Rust), app (Flutter via FVM, Android SDK), the Linux desktop app";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { nixpkgs, rust-overlay, ... }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs {
        inherit system;
        overlays = [ rust-overlay.overlays.default ];
        config = {
          allowUnfree = true; # Android SDK
          android_sdk.accept_license = true;
        };
      };
      inherit (pkgs) lib;

      # hub/ and cloud/ pin the same channel; cloud's file adds the arm64 Lambda target.
      rust = pkgs.rust-bin.fromRustupToolchainFile ./cloud/rust-toolchain.toml;

      buildTools = "36.0.0";
      android = pkgs.androidenv.composeAndroidPackages {
        # 34 and 35: plugins (firebase_core, jni) compile against them.
        platformVersions = [
          "34"
          "35"
          "36"
          "37"
        ];
        buildToolsVersions = [ buildTools ];
        includeNDK = true;
        ndkVersions = [ "28.2.13676358" ]; # flutter.ndkVersion in Flutter 3.47.5
        cmakeVersions = [ "3.22.1" ];
        includeEmulator = true;
        includeSystemImages = true;
        systemImageTypes = [ "google_apis" ];
        abiVersions = [ "x86_64" ];
      };
      androidSdk = "${android.androidsdk}/libexec/android-sdk";
      jdk = pkgs.jdk21;

      rustPackages = with pkgs; [
        rust
        gnumake
        cmake # opusic-sys, aws-lc-sys
        pkg-config
        git
        curl
        jq
        sqlite
        openssl # regenerating test certificates
        ffmpeg # media debugging only
        python3 # the hub's Python sample driver tests
        git-filter-repo # tools/publish_history.sh (ADR 0026)
        cargo-deny # the licence gate: make deny in hub/ and cloud/
      ];
      # Lambdas are static arm64 musl binaries, cross-built with nixpkgs' gcc
      # (zig's linker fails on aws-lc-sys objects with Rust 1.98: cloud/AGENTS.md).
      lambdaCc = pkgs.pkgsCross.aarch64-multiplatform-musl.stdenv.cc;
      # The FTPS ingest on Lightsail (x86_64 only): a static x86_64 musl
      # camstead-ftps, built the same way (cloud/Makefile ftps-build).
      ftpsCc = pkgs.pkgsCross.musl64.stdenv.cc;
      cloudPackages = with pkgs; [
        cargo-lambda
        awscli2
        aws-sam-cli
        terraform # cloud/infra/dns (unfree: allowed above)
        openssh # cloud/infra/ftps-lightsail: deploys over SSH
        jdk # DynamoDB Local
      ];
      appPackages = [
        pkgs.fvm
        android.androidsdk
        jdk
        pkgs.cargo-ndk # the hub built into the app for Android (ADR 0012)
      ];

      # The Linux desktop app (ADR 0109): what `flutter build linux` links
      # (GTK 3 and the .pc files it pulls in, the plugins' libsecret,
      # libmpv and PulseAudio), and what runs it headless for screenshots
      # (Xvfb, a D-Bus session and GNOME Keyring for the Secret Service).
      linuxDesktopPackages = with pkgs; [
        clang
        cmake
        ninja
        pkg-config
        gtk3
        glib
        pcre2
        util-linux # libmount, libblkid (gio's .pc)
        libselinux
        libsepol
        libthai
        libdatrie
        libxkbcommon
        libepoxy
        libdeflate
        lerc
        xz
        libxdmcp
        libxtst
        at-spi2-core
        dbus
        libsysprof-capture # glib's .pc
        fontconfig # libflutter_linux_gtk.so
        libgbm # libwebrtc.so (flutter_webrtc)
        libdrm
        libsecret # flutter_secure_storage
        mpv-unwrapped # libmpv: clips (media_kit)
        libass # mpv's .pc
        libpulseaudio # flutter_webrtc's sound
        # Headless runs and screenshots.
        xvfb-run
        xwininfo
        imagemagick
        gnome-keyring
        pulseaudio # a null sound server: WebRTC's audio needs one
        mesa
        libglvnd
      ];
      linuxDesktopLibs = pkgs.lib.makeLibraryPath (
        with pkgs;
        [
          gtk3
          glib
          libepoxy
          libsecret
          mpv-unwrapped
          libpulseaudio
          libglvnd
          mesa
          fontconfig
          libgbm
          libdrm
          # The desktop hub's tray (ADR 0109): the runner dlopens it.
          libayatana-appindicator
        ]
      );

      # Host libraries on LD_LIBRARY_PATH (desktop sessions set one) can be built
      # against another glibc and break the shell's binaries (java, cmake).
      hook = ''
        unset LD_LIBRARY_PATH
        # Lambdas: C and linking for aarch64-unknown-linux-musl only (cloud/Makefile
        # build). Not in packages: its setup hook would make it the default CC.
        export CC_aarch64_unknown_linux_musl=${lambdaCc}/bin/aarch64-unknown-linux-musl-gcc
        export AR_aarch64_unknown_linux_musl=${lambdaCc}/bin/aarch64-unknown-linux-musl-ar
        export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=${lambdaCc}/bin/aarch64-unknown-linux-musl-gcc
        # The Lightsail FTPS host: x86_64-unknown-linux-musl, likewise.
        export CC_x86_64_unknown_linux_musl=${ftpsCc}/bin/x86_64-unknown-linux-musl-gcc
        export AR_x86_64_unknown_linux_musl=${ftpsCc}/bin/x86_64-unknown-linux-musl-ar
        export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=${ftpsCc}/bin/x86_64-unknown-linux-musl-gcc
      '';
      # FVM installs the Flutter pinned in app/.fvmrc under ~/fvm (the SDK's
      # prebuilt binaries run through nix-ld on NixOS). app/Makefile finds it there.
      # FVM's Flutter (app/.fvmrc) first on PATH.
      flutterPath = ''
        root=$(git rev-parse --show-toplevel 2>/dev/null || pwd)
        flutter_version=$(sed -n 's/.*"flutter": "\(.*\)".*/\1/p' "$root/app/.fvmrc" 2>/dev/null)
        if [ -n "$flutter_version" ]; then
          export PATH="$HOME/fvm/versions/$flutter_version/bin:$HOME/.pub-cache/bin:$PATH"
          [ -x "$HOME/fvm/versions/$flutter_version/bin/flutter" ] \
            || echo "Flutter $flutter_version is missing: (cd app && fvm install $flutter_version)"
        fi
        unset root flutter_version
      '';
      appHook =
        hook
        + ''
          export ANDROID_HOME=${androidSdk}
          export ANDROID_SDK_ROOT=${androidSdk}
          export JAVA_HOME=${jdk.home}
          export GRADLE_OPTS="-Dorg.gradle.project.android.aapt2FromMavenOverride=${androidSdk}/build-tools/${buildTools}/aapt2"
          export PATH="$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$PATH"
        ''
        + flutterPath;
    in
    {
      devShells.${system} = {
        # Everything: hub, cloud and app.
        default = pkgs.mkShell {
          packages = rustPackages ++ cloudPackages ++ appPackages;
          shellHook = appHook;
        };
        # The Linux desktop app (ADR 0109): `fvm flutter build linux`, and the
        # app run under Xvfb (app/agent-notes/builds-and-release.md "Desktop
        # builds"). No Android SDK. The built app finds GTK, libmpv and GL
        # through APP_LD_LIBRARY_PATH (run it with
        # `LD_LIBRARY_PATH=$APP_LD_LIBRARY_PATH`; the shell itself unsets
        # LD_LIBRARY_PATH).
        desktop = pkgs.mkShell {
          packages = [ pkgs.fvm ] ++ linuxDesktopPackages;
          shellHook =
            hook
            + flutterPath
            + ''
              export APP_LD_LIBRARY_PATH=${linuxDesktopLibs}
              # Flutter's prebuilt libflutter_linux_gtk.so and flutter_webrtc's
              # libwebrtc.so need libraries the link only finds this way.
              export LDFLAGS="-Wl,-rpath-link,${linuxDesktopLibs}"
            '';
        };
        # Hub and cloud only (no Android SDK download).
        rust = pkgs.mkShell {
          packages = rustPackages ++ cloudPackages;
          shellHook = hook;
        };
        # GitHub Actions' cloud deploys (.github/workflows/deploy-cloud.yml):
        # the Lambdas' build, the AWS CLI and the e2e tests. Everything here
        # is in the public binary cache; Terraform (unfree) isn't, so it stays out.
        deploy = pkgs.mkShell {
          packages = with pkgs; [
            rust
            gnumake
            cmake
            pkg-config
            git
            curl
            jq
            openssl
            cargo-lambda
            awscli2
          ];
          shellHook = hook;
        };
        # HomeKit cameras' QA (ADR 0062, docs/qa/2026-10-22-homekit): Python
        # with HAP-python as an independent fake HAP camera, ffmpeg for its
        # test pattern over SRTP, the hub's Rust toolchain beside them.
        homekit-qa = pkgs.mkShell {
          packages = [
            # First, so its python3 is the one on PATH.
            (pkgs.python3.withPackages (ps: [ ps.hap-python ps.base36 ps.pyqrcode ])) # base36, pyqrcode: its setup payloads
            pkgs.iproute2 # a network namespace of the QA's own
          ]
          ++ rustPackages;
          shellHook = hook;
        };
        # The website (site/): build, preview, deploy, headless screenshots.
        site = pkgs.mkShell {
          packages = with pkgs; [
            nodejs_24
            pnpm
            awscli2
            terraform
            librsvg # icons and the OG card from SVG
            imagemagick # screenshots cropped and converted to WebP
            (python3.withPackages (ps: [ ps.fonttools ps.brotli ])) # WOFF2 font subsets
            chromium # QA screenshots
            pngquant # QA screenshots, compressed for docs/qa
          ];
          shellHook = ''unset LD_LIBRARY_PATH'';
        };
      };

      formatter.${system} = pkgs.nixfmt;
    };
}

// Bundles the prebuilt camstead-embed library (app/tool/build_native.sh) for
// the device being built:
// - phones: Android arm64, 32-bit ARM (armeabi-v7a) and x86_64 (emulator),
//   iOS devices and the arm64 simulator. A missing file stops the build: a
//   phone must never ship without its hub.
// - computers (ADR 0109, the desktop hub): macOS arm64 and x86_64, Windows
//   x64, Linux x64 and arm64. A missing file adds nothing: host
//   `flutter test` and desktop builds without the hub keep working, and the
//   app then says this computer can't run the hub (`HubLibrary`).
import 'dart:io';

import 'package:code_assets/code_assets.dart';
import 'package:hooks/hooks.dart';

void main(List<String> args) async {
  await build(args, (input, output) async {
    if (!input.config.buildCodeAssets) return;
    final code = input.config.code;
    final os = code.targetOS;
    final dir = switch ((os, code.targetArchitecture)) {
      (OS.android, Architecture.arm64) => 'android-arm64',
      (OS.android, Architecture.arm) => 'android-arm',
      (OS.android, Architecture.x64) => 'android-x64',
      (OS.iOS, Architecture.arm64) =>
        code.iOS.targetSdk == IOSSdk.iPhoneSimulator
            ? 'ios-sim-arm64'
            : 'ios-arm64',
      (OS.macOS, Architecture.arm64) => 'macos-arm64',
      (OS.macOS, Architecture.x64) => 'macos-x64',
      (OS.windows, Architecture.x64) => 'windows-x64',
      (OS.linux, Architecture.x64) => 'linux-x64',
      (OS.linux, Architecture.arm64) => 'linux-arm64',
      _ => null,
    };
    if (dir == null) return;
    final name = switch (os) {
      OS.android || OS.linux => 'libcamstead_embed.so',
      OS.windows => 'camstead_embed.dll',
      _ => 'libcamstead_embed.dylib',
    };
    final file = input.packageRoot.resolve('native/$dir/$name');
    // Also while it's missing: the next build sees it once it's built.
    output.dependencies.add(file);
    if (!File.fromUri(file).existsSync()) {
      final phone = os == OS.android || os == OS.iOS;
      if (!phone) return;
      throw StateError(
        'Missing ${file.toFilePath()}: run app/tool/build_native.sh '
        '${os == OS.android ? 'android' : 'ios'} first.',
      );
    }
    output.assets.code.add(
      CodeAsset(
        package: input.packageName,
        name: 'camstead_hub_native.dart',
        linkMode: DynamicLoadingBundled(),
        file: file,
      ),
    );
  });
}

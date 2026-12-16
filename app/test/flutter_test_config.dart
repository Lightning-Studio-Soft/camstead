import 'dart:async';

import 'package:alchemist/alchemist.dart';

/// Goldens are rendered with the real bundled fonts on Linux (the dev and
/// CI OS); other hosts skip them instead of producing mismatching images.
Future<void> testExecutable(FutureOr<void> Function() testMain) async {
  await AlchemistConfig.runWithConfig(
    config: AlchemistConfig(
      platformGoldensConfig: PlatformGoldensConfig(
        platforms: {HostPlatform.linux},
      ),
      ciGoldensConfig: const CiGoldensConfig(enabled: false),
    ),
    run: testMain,
  );
}

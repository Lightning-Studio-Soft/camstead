import 'package:camstead/core/platform/platform_caps.dart';

import 'package:flutter/services.dart';

/// "Hide in app switcher" on Android: FLAG_SECURE on the activity's window
/// (`MainActivity.kt`), so the recents preview is blank and screenshots are
/// refused. iOS covers the app in Dart instead (`AppLockGate`).
abstract interface class ScreenPrivacy {
  Future<void> setSecure({required bool on});
}

class PlatformScreenPrivacy implements ScreenPrivacy {
  const PlatformScreenPrivacy();

  static const channel = MethodChannel('camstead/screen_privacy');

  @override
  Future<void> setSecure({required bool on}) async {
    if (!PlatformCaps.current.screenPrivacy) return;
    try {
      await channel.invokeMethod<void>('setSecure', on);
    } on Object {
      /* No channel (tests): nothing to hide. */
    }
  }
}

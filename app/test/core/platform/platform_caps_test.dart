import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/platform/system_settings.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';

/// ADR 0109: one place says what each OS offers, and tests can say which.
void main() {
  test('host tests: Android without plugins, following the override', () {
    expect(
      PlatformCaps.current,
      const PlatformCaps(AppOs.android, native: false),
    );
    debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    expect(PlatformCaps.current.os, AppOs.macos);
    expect(PlatformCaps.current.native, isFalse);
  });

  test('debugOverride wins until its reset runs', () {
    final reset = PlatformCaps.debugOverride(const PlatformCaps(AppOs.windows));
    expect(PlatformCaps.current.isWindows, isTrue);
    expect(PlatformCaps.current.native, isTrue);
    reset();
    expect(PlatformCaps.current.isAndroid, isTrue);
  });

  test('osOf maps every target platform', () {
    expect(TargetPlatform.values.map(PlatformCaps.osOf), [
      AppOs.android,
      AppOs.linux, // fuchsia
      AppOs.ios,
      AppOs.linux,
      AppOs.macos,
      AppOs.windows,
    ]);
  });

  test('what each OS offers', () {
    const android = PlatformCaps(AppOs.android);
    const ios = PlatformCaps(AppOs.ios);
    const mac = PlatformCaps(AppOs.macos);
    const windows = PlatformCaps(AppOs.windows);
    const linux = PlatformCaps(AppOs.linux);
    // Phones keep everything they had.
    for (final p in [android, ios]) {
      expect([
        p.mobile,
        p.phoneHub,
        p.gallery,
        p.geofences,
        p.fcmPush,
        p.homeAway,
      ], everyElement(isTrue));
      expect(
        [p.desktop, p.desktopHub, p.socketAlerts, p.saveAs, p.menuBar],
        [false, false, false, false, false],
      );
    }
    expect(android.unifiedPush, isTrue);
    expect(ios.unifiedPush, isFalse);
    expect(android.patternLock, isTrue);
    expect(ios.appleMatter, isTrue);
    // Computers: clients, and the hub inside the app (ADR 0109, the
    // desktop hub) with a tray and a login item instead of a service.
    for (final p in [mac, windows, linux]) {
      expect(p.desktop, isTrue);
      expect([p.phoneHub, p.desktopHub], everyElement(isTrue));
      expect(p.hubKeepAliveService, isFalse);
      expect([
        p.gallery,
        p.geofences,
        p.fcmPush,
        p.unifiedPush,
        p.bluetoothSetup,
        p.storePurchases,
        p.shareSheet,
        p.homeAway,
        p.patternLock,
        p.googleSignInSheet,
      ], everyElement(isFalse));
      expect([p.socketAlerts, p.saveAs, p.windowManager], everyElement(isTrue));
      expect(p.deviceKind, 'desktop');
      // Google and Apple in the browser (ADR 0111), never their sheets.
      expect(p.browserSignIn, isTrue);
      expect(p.appleSignIn, isFalse);
    }
    expect([ios.browserSignIn, android.browserSignIn], [false, false]);
    expect([ios.appleSignIn, android.appleSignIn], [true, false]);
    expect(
      [mac.qrScanner, windows.qrScanner, linux.qrScanner],
      [true, false, false],
    );
    expect([mac.menuBar, windows.menuBar, linux.menuBar], [true, false, false]);
    expect(
      [mac.biometrics, windows.biometrics, linux.biometrics],
      [true, true, false],
    );
  });

  test('host tests have no plugin-backed service, whatever the OS', () {
    const mac = PlatformCaps(AppOs.macos, native: false);
    const iphone = PlatformCaps(AppOs.ios, native: false);
    expect([
      mac.socketAlerts,
      mac.windowManager,
      iphone.appleSignIn,
      mac.gallery,
      mac.phoneHub,
      mac.desktopHub,
    ], everyElement(isFalse));
    // What the screens offer still follows the OS.
    expect(mac.qrScanner, isTrue);
    expect(mac.shareSheet, isFalse);
  });

  test(
    'system settings: privacy panes on a Mac and Windows, none on Linux',
    () {
      expect(
        systemSettingsUri(
          const PlatformCaps(AppOs.macos),
          SettingsPage.microphone,
        ).toString(),
        contains('Privacy_Microphone'),
      );
      expect(
        systemSettingsUri(
          const PlatformCaps(AppOs.windows),
          SettingsPage.camera,
        ).toString(),
        'ms-settings:privacy-webcam',
      );
      expect(
        systemSettingsUri(const PlatformCaps(AppOs.linux), SettingsPage.camera),
        isNull,
      );
      final reset = PlatformCaps.debugOverride(const PlatformCaps(AppOs.linux));
      addTearDown(reset);
      expect(canOpenSystemSettings(SettingsPage.microphone), isFalse);
    },
  );
}

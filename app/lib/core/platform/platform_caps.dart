import 'dart:io' show Platform;

import 'package:flutter/foundation.dart';

/// The operating systems the app runs on (ADR 0109).
enum AppOs { android, ios, macos, windows, linux }

/// What this platform can do: the one place the app asks which OS it is,
/// so tests can say (ADR 0109). Two things are kept apart:
/// - [os] decides what the screens offer (phones and tablets, or a
///   computer);
/// - [native] says the OS's plugins are there. Host tests (`flutter test`)
///   have none, whatever [os] says, so every service backed by a plugin is
///   off there, as it was before this class.
///
/// Read [current]; tests set it with [debugOverride].
@immutable
class PlatformCaps {
  const PlatformCaps(this.os, {this.native = true});

  /// The running OS.
  factory PlatformCaps.host() {
    if (Platform.isIOS) return const PlatformCaps(AppOs.ios);
    if (Platform.isMacOS) return const PlatformCaps(AppOs.macos);
    if (Platform.isWindows) return const PlatformCaps(AppOs.windows);
    if (Platform.isLinux) return const PlatformCaps(AppOs.linux);
    return const PlatformCaps(AppOs.android);
  }

  /// Under `flutter test`: the OS `defaultTargetPlatform` names (Android
  /// unless a test overrides it), without plugins.
  factory PlatformCaps.hostTest() =>
      PlatformCaps(osOf(defaultTargetPlatform), native: false);

  final AppOs os;

  /// The OS's plugins are there (false in host tests).
  final bool native;

  static PlatformCaps? _current;
  static PlatformCaps? _host;

  /// This platform's. In host tests it follows
  /// `debugDefaultTargetPlatformOverride`, unless [debugOverride] says.
  static PlatformCaps get current {
    if (_current case final caps?) return caps;
    if (_inHostTest) return PlatformCaps.hostTest();
    return _host ??= PlatformCaps.host();
  }

  /// [platform]'s OS (Fuchsia counts as Linux).
  static AppOs osOf(TargetPlatform platform) => switch (platform) {
    TargetPlatform.android => AppOs.android,
    TargetPlatform.iOS => AppOs.ios,
    TargetPlatform.macOS => AppOs.macos,
    TargetPlatform.windows => AppOs.windows,
    TargetPlatform.linux || TargetPlatform.fuchsia => AppOs.linux,
  };

  /// Replaces [current] until the returned function runs (tests:
  /// `addTearDown(PlatformCaps.debugOverride(…))`).
  static VoidCallback debugOverride(PlatformCaps caps) {
    final before = _current;
    _current = caps;
    return () => _current = before;
  }

  static final bool _inHostTest =
      !kIsWeb && Platform.environment.containsKey('FLUTTER_TEST');

  bool get isAndroid => os == AppOs.android;
  bool get isIOS => os == AppOs.ios;
  bool get isMacOS => os == AppOs.macos;
  bool get isWindows => os == AppOs.windows;
  bool get isLinux => os == AppOs.linux;

  /// A phone or a tablet.
  bool get mobile => isAndroid || isIOS;

  /// A computer: macOS, Windows or Linux.
  bool get desktop => !mobile;

  /// Flutter's name for [os] (themes, a test's
  /// `debugDefaultTargetPlatformOverride`).
  TargetPlatform get target => switch (os) {
    AppOs.android => TargetPlatform.android,
    AppOs.ios => TargetPlatform.iOS,
    AppOs.macos => TargetPlatform.macOS,
    AppOs.windows => TargetPlatform.windows,
    AppOs.linux => TargetPlatform.linux,
  };

  /// The device kind the hub and the cloud are told at pairing
  /// (contracts/hub-api.md: `android`, `ios`, `web` or `desktop`).
  String get deviceKind => switch (os) {
    AppOs.android => 'android',
    AppOs.ios => 'ios',
    _ => 'desktop',
  };

  // Services backed by a plugin: off in host tests.

  /// The hub built into the app ("Just this phone", Use as hub), on phones
  /// and, since the desktop hub (ADR 0109), on computers.
  bool get phoneHub => native;

  /// Android's foreground service that keeps the hub of the home running.
  bool get hubKeepAliveService => native && isAndroid;

  /// A computer as the hub of the home (ADR 0109): the runner's tray or
  /// menu-bar item, opening at login, the window that hides when closed
  /// (`DesktopShell`).
  bool get desktopHub => native && desktop;

  /// "Update available" from the site's `release.json` (`AppUpdates`): a
  /// direct download updates itself through it; the stores update phones.
  bool get updateCheck => native && desktop;

  /// Photos or the gallery (gal): Download to Photos. Computers save a
  /// file instead ([saveAs]).
  bool get gallery => native && mobile;

  /// The phone's network coming and going (connectivity_plus).
  bool get networkWatch => native && mobile;

  /// Geofences for Home and Away (native_geofence).
  bool get geofences => native && mobile;

  /// Store purchases (App Store, Play). Computers buy through Stripe
  /// instead ([stripeCheckout]).
  bool get storePurchases => native && mobile;

  /// Stripe Checkout and its Customer Portal in the browser (url_launcher,
  /// ADR 0110). Phones never link out to buy (store rules).
  bool get stripeCheckout => native && desktop;

  /// FCM push (Android, and iOS when the build has Firebase).
  bool get fcmPush => native && mobile;

  /// UnifiedPush (Android only).
  bool get unifiedPush => native && isAndroid;

  /// Alerts while the app runs, from the hub's live updates, as local
  /// notifications: computers have no push (ADR 0109).
  bool get socketAlerts => native && desktop;

  /// Bluetooth setup of a new camera (ADR 0031): phones only until the
  /// desktop hub.
  bool get bluetoothSetup => native && mobile;

  /// The phone's Wi-Fi name for a new camera.
  bool get wifiName => native && mobile;

  /// Matter through Apple's sheet (ADR 0102).
  bool get appleMatter => native && isIOS;

  /// Sign in with Apple's own sheet (sign_in_with_apple): iOS. Computers
  /// sign in to Apple in the browser instead ([browserSignIn]).
  bool get appleSignIn => native && isIOS;

  /// Google's own sign-in sheet (google_sign_in). Computers sign in to
  /// Google in the browser instead ([browserSignIn]).
  bool get googleSignInSheet => native && mobile;

  /// Hides the app's content from screenshots and the app switcher
  /// (Android's FLAG_SECURE).
  bool get screenPrivacy => native && isAndroid;

  /// permission_handler's app settings page (none on macOS, a stub on
  /// Windows, nothing on Linux).
  bool get appSettings => native && mobile;

  /// The window's size and place, remembered (window_manager).
  bool get windowManager => native && desktop;

  // What the screens offer: true in host tests as on a phone.

  /// A camera scanner for QR codes (mobile_scanner: phones and macOS).
  /// Elsewhere a link or a code is pasted or typed.
  bool get qrScanner => mobile || isMacOS;

  /// The person can refuse the app the local network (an iPhone's Local
  /// Network switch), and then no hub answers.
  bool get asksLocalNetwork => isIOS;

  /// Home and Away by where the phone is: no geofences on a computer.
  bool get homeAway => mobile;

  /// The system share sheet. Computers copy the link instead.
  bool get shareSheet => mobile;

  /// Save a file with the system's "Save as" dialog.
  bool get saveAs => desktop;

  /// Google and Apple sign-in on Camstead cloud's page in the system
  /// browser, handed back to a loopback listener (ADR 0111): computers.
  /// No OAuth secret ships in the app; phones keep the providers' sheets.
  bool get browserSignIn => desktop;

  /// Unlock with a pattern (Android only).
  bool get patternLock => isAndroid;

  /// Touch ID, Face ID, fingerprint or Windows Hello (local_auth has
  /// nothing on Linux: the PIN only).
  bool get biometrics => !isLinux;

  /// The app's own menu bar (macOS).
  bool get menuBar => isMacOS;

  @override
  bool operator ==(Object other) =>
      other is PlatformCaps && other.os == os && other.native == native;

  @override
  int get hashCode => Object.hash(os, native);

  @override
  String toString() => 'PlatformCaps($os, native: $native)';
}

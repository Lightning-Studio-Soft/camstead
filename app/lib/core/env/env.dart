import 'package:flutter/foundation.dart';

/// Build-time configuration from `--dart-define-from-file=env/<env>.json`.
///
/// Every key is optional so tests and a bare `flutter run` still work.
class Env {
  const Env({
    required this.name,
    required this.devMenu,
    required this.demoLiveEvents,
    this.rendezvousUrl = '',
    this.pushEnabled = false,
    this.cloudUrl = '',
    this.googleServerClientId = '',
    this.googleIosClientId = '',
    this.updateUrl = '',
    this.firebaseIos = const FirebaseIos(),
  });

  /// Reads the compile-time defines.
  factory Env.fromDefines() => const Env(
    name: String.fromEnvironment('CAMSTEAD_ENV', defaultValue: 'local'),
    devMenu: bool.fromEnvironment('DEV_MENU', defaultValue: !kReleaseMode),
    demoLiveEvents: bool.fromEnvironment(
      'DEMO_LIVE_EVENTS',
      defaultValue: true,
    ),
    rendezvousUrl: String.fromEnvironment('RENDEZVOUS_URL'),
    pushEnabled: bool.fromEnvironment('ENABLE_PUSH'),
    cloudUrl: String.fromEnvironment('CLOUD_URL'),
    // Public OAuth client ids (Google Cloud project `camstead`); the dev and
    // prod clouds accept both (docs/SECRETS.md).
    googleServerClientId: String.fromEnvironment(
      'GOOGLE_SERVER_CLIENT_ID',
      defaultValue: '442796955622-3k7alucn4gjse034j28onr3td36ovofu.apps.googleusercontent.com',
    ),
    googleIosClientId: String.fromEnvironment(
      'GOOGLE_IOS_CLIENT_ID',
      defaultValue: '442796955622-vbpam6t2jrtli09n8dqvk87h8rmcem7a.apps.googleusercontent.com',
    ),
    // Computers: the newest release, read at most once a day for "Update
    // available" (AppUpdates); empty turns it off.
    updateUrl: String.fromEnvironment(
      'UPDATE_URL',
      defaultValue: 'https://mycamstead.com/downloads/app/latest/release.json',
    ),
    firebaseIos: FirebaseIos(
      apiKey: String.fromEnvironment('FIREBASE_IOS_API_KEY'),
      appId: String.fromEnvironment('FIREBASE_IOS_APP_ID'),
      senderId: String.fromEnvironment('FIREBASE_SENDER_ID'),
      projectId: String.fromEnvironment('FIREBASE_PROJECT_ID'),
    ),
  );

  /// Tests: no simulated live events (no timers), dev menu on.
  factory Env.test() =>
      const Env(name: 'test', devMenu: true, demoLiveEvents: false);

  final String name;

  /// Optional helper base URL. Empty disables remote access; never a secret.
  final String rendezvousUrl;

  /// Opt-in push through Firebase (FCM). Local builds never initialize
  /// Firebase.
  final bool pushEnabled;

  /// iOS has no `GoogleService-Info.plist` in the bundle: Firebase starts
  /// from these (the gitignored `env/<env>.json`, from that file).
  final FirebaseIos firebaseIos;

  /// Camstead cloud's API (`https://api.mycamstead.com`) for the optional
  /// account (ADR 0014). Empty hides Settings → Account.
  final String cloudUrl;

  /// Google sign-in on phones: the web client id (the ID token's audience)
  /// and the iOS client id. Empty hides "Continue with Google". Computers
  /// sign in on the cloud's page instead and need neither (ADR 0111).
  final String googleServerClientId;
  final String googleIosClientId;

  /// Where a computer reads the newest release (`release.json`, ADR 0109);
  /// empty: no update check (tests, and builds that opt out).
  final String updateUrl;

  /// 7 taps on the version label open the dev menu.
  final bool devMenu;

  /// Demo mode invents a new event every so often (off in tests).
  final bool demoLiveEvents;

  bool get isProd => name == 'prod';

  bool get accountsEnabled => cloudUrl.isNotEmpty;
}

/// The iOS app's Firebase identifiers (`GoogleService-Info.plist`:
/// `API_KEY`, `GOOGLE_APP_ID`, `GCM_SENDER_ID`, `PROJECT_ID`). Not secrets,
/// but kept out of the repository with the Firebase configs.
class FirebaseIos {
  const FirebaseIos({
    this.apiKey = '',
    this.appId = '',
    this.senderId = '',
    this.projectId = '',
  });
  final String apiKey;
  final String appId;
  final String senderId;
  final String projectId;

  bool get isSet =>
      apiKey.isNotEmpty &&
      appId.isNotEmpty &&
      senderId.isNotEmpty &&
      projectId.isNotEmpty;
}

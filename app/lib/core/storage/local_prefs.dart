import 'package:camstead/core/storage/secret_store.dart' show SecretStore;
import 'package:shared_preferences/shared_preferences.dart';

/// Device-local flags and small values: appearance, the active hub, demo
/// mode. Secrets (hub tokens, the device key) live in [SecretStore].
class LocalPrefs {
  LocalPrefs(this._prefs);

  static Future<LocalPrefs> open() async =>
      LocalPrefs(await SharedPreferences.getInstance());

  final SharedPreferences _prefs;

  /// Appearance JSON (theme, accent, font, text size, corners, motion…).
  static const kAppearance = 'appearance';

  /// Id of the hub the app shows.
  static const kActiveHub = 'hub.active';

  /// The app runs on the bundled demo hub.
  static const kDemoMode = 'demo.on';

  /// Id of the hub that runs inside this app ("Just this phone", ADR 0018).
  static const kPhoneHub = 'hub.phone';

  /// App lock was offered once, after setting Camstead up.
  static const kLockOffered = 'lock.offered';

  /// Signing in was offered once, when setting Camstead up (ADR 0126).
  static const kSignInOffered = 'account.offered';

  /// The terms version this device agreed to, and when (ISO, UTC): kept
  /// with no account and posted at the next sign-in
  /// (contracts/accounts.md "Accepting the terms").
  static const kTermsVersion = 'terms.version';
  static const kTermsAcceptedAt = 'terms.acceptedAt';

  /// The camera a wide window last showed beside the list, per hub
  /// (`cameras.last.<hub id>`): it opens again on the next start.
  static String lastCamera(String hubId) => 'cameras.last.$hubId';

  /// A camera just added here that hasn't played yet
  /// (`live.new.<hub>.<camera>`): its first picture says "Backyard is live".
  static String liveNew(String hubId, String cameraId) =>
      'live.new.$hubId.$cameraId';

  /// When a camera was last tuned from here, and when its busy row was put
  /// away (ADR 0123): ISO dates, per hub and camera.
  static String tunedAt(String hubId, String cameraId) =>
      'tune.at.$hubId.$cameraId';
  static String busyHidden(String hubId, String cameraId) =>
      'tune.busyHidden.$hubId.$cameraId';

  /// That hub is the hub of the home ("Make this the hub", Android).
  static const kPhoneHubHome = 'hub.phone.home';

  /// A computer as the hub (ADR 0109): it opens at login (on unless the
  /// owner turned it off).
  static const kHubOpenAtLogin = 'hub.desktop.openAtLogin';

  /// It keeps the computer awake while it's the hub (off unless turned on).
  static const kHubKeepAwake = 'hub.desktop.keepAwake';

  /// Windows let phones in through its firewall once (the hub's rules).
  static const kHubFirewall = 'hub.desktop.firewall';

  /// A computer's last read of the newest release (`AppUpdates`): when,
  /// and what it said.
  static const kUpdateCheckedAt = 'update.checkedAt';
  static const kUpdateLatest = 'update.latest';

  /// The rendezvous a helper last named (`RendezvousMemory`), by the
  /// helper's URL.
  static String rendezvous(String helperBase) => 'rendezvous.$helperBase';

  /// What each hub was last told of the account's plan (JSON, by hub id).
  static const kPlanTold = 'plan.told';

  String? getString(String key) => _prefs.getString(key);
  Future<void> setString(String key, String value) =>
      _prefs.setString(key, value);
  bool? getBool(String key) => _prefs.getBool(key);
  Future<void> setBool(String key, {required bool value}) =>
      _prefs.setBool(key, value);
  Future<void> remove(String key) => _prefs.remove(key);

  /// Dev menu "Reset app".
  Future<void> clearAll() => _prefs.clear();
}

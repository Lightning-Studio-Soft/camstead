/// The Wi-Fi this phone is on, so a new camera's network fills itself in.
///
/// Only the name: neither iOS nor Android lets an app read a saved Wi-Fi
/// password, so the owner still types that. Reading the name needs location
/// permission on both (and the Wi-Fi info entitlement on iOS).
enum PhoneWifiProblem {
  /// Location wasn't allowed; asking again may work.
  denied,

  /// Location is turned off for the app; only Settings can change it.
  blocked,

  /// Allowed, but no name came back (not on Wi-Fi, location services off,
  /// approximate location only).
  unknown,

  /// Not a phone (tests, desktop).
  unavailable,
}

class PhoneWifiReading {
  const PhoneWifiReading.found(String this.ssid) : problem = null;
  const PhoneWifiReading.failed(PhoneWifiProblem this.problem) : ssid = null;

  final String? ssid;
  final PhoneWifiProblem? problem;
}

abstract interface class PhoneWifi {
  /// The current network's name, asking for location first if needed.
  Future<PhoneWifiReading> current();

  /// The app's page in Settings, after a [PhoneWifiProblem.blocked].
  Future<void> openSettings();
}

/// What the platform said, as a name or null: Android quotes the name and
/// answers `<unknown ssid>` when it can't read it.
String? cleanSsid(String? raw) {
  if (raw == null) return null;
  var s = raw.trim();
  if (s.length >= 2 && s.startsWith('"') && s.endsWith('"')) {
    s = s.substring(1, s.length - 1);
  }
  if (s.isEmpty || s == '<unknown ssid>' || s == '0x') return null;
  return s;
}

/// Settings routes (root navigator, over the tab bar).
abstract final class SettingsPaths {
  static const appearance = '/settings/appearance';
  static const themes = '/settings/appearance/themes';
  static const hub = '/settings/hub';

  /// A computer as the hub: its QR for another phone (ADR 0109).
  static const pairPhone = '/settings/hub/pair-phone';

  /// Cameras still on this phone's own hub move to this one (ADR 0018).
  static const moveCameras = '/settings/hub/move-cameras';
  static const homeAway = '/settings/home-away';
  static const storage = '/settings/storage';
  static const activity = '/settings/activity';
  static const away = '/settings/away';
  static const cameras = '/settings/cameras';
  static const about = '/settings/about';
  static String cameraControls(String id) =>
      '$cameras/${Uri.encodeComponent(id)}/controls';
  static String cameraSection(String id, String section) =>
      '${cameraControls(id)}/${Uri.encodeComponent(section)}';
}

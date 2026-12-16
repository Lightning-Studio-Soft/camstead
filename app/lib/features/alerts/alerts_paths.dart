/// Alerts routes (root navigator, over the tab bar).
abstract final class AlertsPaths {
  static const alerts = '/settings/alerts';
  static String camera(String id) => '$alerts/${Uri.encodeComponent(id)}';
}

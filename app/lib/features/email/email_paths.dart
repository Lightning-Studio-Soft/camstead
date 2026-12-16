/// Email alerts (root navigator): a camera's, and the hub's own mail.
abstract final class EmailPaths {
  /// Camera settings → Email alerts (the camera's own, or the hub's for it).
  static String camera(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/email';

  /// The week editor for one trigger; opened with `WeekEditorArgs`.
  static String week(String cameraId, String trigger) =>
      '${camera(cameraId)}/week/${Uri.encodeComponent(trigger)}';

  /// Settings → Email: the hub's own mail server.
  static const hub = '/settings/email';
}

/// FTP upload (root navigator).
abstract final class FtpPaths {
  /// Camera settings → FTP upload: the camera's own uploads.
  static String camera(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/ftp';

  /// The week editor for one trigger; opened with `WeekEditorArgs`.
  static String week(String cameraId, String trigger) =>
      '${camera(cameraId)}/week/${Uri.encodeComponent(trigger)}';
}

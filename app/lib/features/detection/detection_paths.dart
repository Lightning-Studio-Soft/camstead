/// Detection settings and privacy masks (root navigator).
abstract final class DetectionPaths {
  static String detection(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/detection';

  /// The zone editor for one kind; opened with `ZoneEditorArgs` as extra.
  static String zone(String cameraId, String kind) =>
      '${detection(cameraId)}/zone/${Uri.encodeComponent(kind)}';

  /// "Tune this camera": the short guide (ADR 0123).
  static String tune(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/tune';

  static String masks(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/privacy-masks';

  /// The hub's own motion zone and privacy zones (ADR 0112), for a camera
  /// without its own.
  static String hubMotion(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/hub-motion';

  static String hubPrivacy(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/hub-privacy';
}

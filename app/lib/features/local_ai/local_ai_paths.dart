/// The hub's free local AI (ADR 0113), root navigator.
abstract final class LocalAiPaths {
  /// Settings → AI on this hub.
  static const settings = '/settings/ai';

  /// Camera settings → Hub AI: whether the hub's AI looks at this camera.
  static String camera(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/hub-ai';
}

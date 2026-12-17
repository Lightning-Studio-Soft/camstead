/// Route paths. Features own their `GoRoute`s; these are the shared
/// vocabulary for navigating between features.
abstract final class AppRoutes {
  // Before a hub is paired (or demo mode).
  static const welcome = '/welcome';
  static const pair = '/pair';

  /// Linux without a keyring (ADR 0109).
  static const keyring = '/keyring';

  /// The pair screen showing [link] and waiting for Pair (a camstead://pair
  /// link opened from the browser on a computer, ADR 0109, or from a
  /// phone's camera app or any other app: `PairScreen.link`).
  static String pairWith(String link) =>
      '/pair?link=${Uri.encodeQueryComponent(link)}';

  // Tabs (StatefulShellRoute branches, in order).
  static const cameras = '/cameras';
  static const history = '/history';

  /// History showing one camera (a camera's "See all").
  static String historyOf(String cameraId) =>
      '$history?camera=${Uri.encodeQueryComponent(cameraId)}';
  static const settings = '/settings';

  /// Settings → Plus (a `camstead://plans` link opens it, ADR 0110).
  static const plus = '/settings/plus';

  // Full screen (root navigator).
  static const addCamera = '/add-camera';

  /// The first camera right after "Phone only": back, before anything is
  /// added, returns to Welcome.
  static const addCameraFirstRun = '/add-camera?first=1';

  /// A camera not on the Wi-Fi yet: its QR code (ADR 0030).
  static const newCamera = '/add-camera/new';

  /// After pairing a hub as its owner: how it's reached away from home.
  static const awaySetup = '/setup/away';

  /// Several cameras live at once (ADR 0047).
  static const liveGrid = '/live-grid';

  /// A camera's live view; [answer]: answering a doorbell ring, talk starts
  /// with the video (ADR 0023); [ring]: a ring's alert was tapped, the video
  /// with Talk and Dismiss, the microphone off.
  static String camera(String id, {bool answer = false, bool ring = false}) =>
      '/camera/${Uri.encodeComponent(id)}'
      '${answer ? '?answer=1' : (ring ? '?ring=1' : '')}';

  /// A camera's settings: name, groups, its own settings, cloud recording.
  static String cameraSettings(String id) =>
      '/camera/${Uri.encodeComponent(id)}/settings';
  static String recordings(String cameraId) =>
      '/camera/${Uri.encodeComponent(cameraId)}/recordings';
  static String event(String id) => '/event/${Uri.encodeComponent(id)}';
  static String clip(String id) => '/clip/${Uri.encodeComponent(id)}';

  // Debug only.
  static const devMenu = '/dev';
  static const devGallery = '/dev/gallery';
  static const devThemes = '/dev/themes';
}

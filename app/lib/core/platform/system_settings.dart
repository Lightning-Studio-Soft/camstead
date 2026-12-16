import 'package:camstead/core/links/links.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:permission_handler/permission_handler.dart'
    show openAppSettings;

/// The system page where a refused permission is given back (ADR 0109).
enum SettingsPage {
  /// The app's own page (phones).
  app,
  camera,
  microphone,
}

/// Where [page] opens here: the app's page on phones (permission_handler,
/// which has nothing on macOS and only a stub on Windows); the privacy
/// pane on macOS and Windows; nothing on Linux.
Uri? systemSettingsUri(PlatformCaps caps, SettingsPage page) => switch ((
  caps.os,
  page,
)) {
  (AppOs.macos, SettingsPage.camera) => Uri.parse(
    'x-apple.systempreferences:com.apple.preference.security?Privacy_Camera',
  ),
  (AppOs.macos, SettingsPage.microphone) => Uri.parse(
    'x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone',
  ),
  (AppOs.windows, SettingsPage.camera) => Uri.parse(
    'ms-settings:privacy-webcam',
  ),
  (AppOs.windows, SettingsPage.microphone) => Uri.parse(
    'ms-settings:privacy-microphone',
  ),
  _ => null,
};

/// Whether a "Settings" button for [page] has somewhere to go.
bool canOpenSystemSettings(SettingsPage page) {
  final caps = PlatformCaps.current;
  return caps.mobile || systemSettingsUri(caps, page) != null;
}

/// Opens [page] (see [systemSettingsUri]); nothing where there's none.
Future<void> openSystemSettings(SettingsPage page) async {
  final caps = PlatformCaps.current;
  if (caps.mobile) {
    await openAppSettings();
    return;
  }
  final uri = systemSettingsUri(caps, page);
  if (uri != null) await Links.openExternal(uri);
}

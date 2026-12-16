import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/push_service.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:permission_handler/permission_handler.dart' as ph;

/// May this device show alerts?
enum AlertAccess {
  /// The system lets the app alert.
  on,

  /// Not allowed (never asked, or refused).
  off,

  /// Nothing to allow here (Windows, Linux: alerts show while the app runs).
  notNeeded,
}

/// The system's "Allow notifications": read without asking, and asked only
/// after the app said why (the setup guide's alerts sheet, Settings →
/// Notifications). Nothing asks at start any more.
abstract interface class AlertPermission {
  Future<AlertAccess> status();

  /// Shows the system's prompt (once: after a refusal it shows nothing and
  /// the answer stays [AlertAccess.off]).
  Future<AlertAccess> request();

  /// The app's page in the system settings, to turn alerts on by hand.
  Future<void> openSettings();
}

/// The real one: push's own permission where push runs ([PushService]
/// carries on setting up once allowed), flutter_local_notifications
/// otherwise.
class PlatformAlertPermission implements AlertPermission {
  PlatformAlertPermission({this.push, PlatformCaps? caps})
    : _caps = caps ?? PlatformCaps.current;

  final PushService? push;
  final PlatformCaps _caps;
  final _plugin = FlutterLocalNotificationsPlugin();

  @override
  Future<AlertAccess> status() async {
    try {
      if (_caps.isAndroid) {
        final on = await _plugin
            .resolvePlatformSpecificImplementation<
              AndroidFlutterLocalNotificationsPlugin
            >()
            ?.areNotificationsEnabled();
        return on ?? false ? AlertAccess.on : AlertAccess.off;
      }
      if (_caps.isIOS) {
        final p = await _plugin
            .resolvePlatformSpecificImplementation<
              IOSFlutterLocalNotificationsPlugin
            >()
            ?.checkPermissions();
        return p?.isEnabled ?? false ? AlertAccess.on : AlertAccess.off;
      }
      if (_caps.isMacOS) {
        final p = await _plugin
            .resolvePlatformSpecificImplementation<
              MacOSFlutterLocalNotificationsPlugin
            >()
            ?.checkPermissions();
        return p?.isEnabled ?? false ? AlertAccess.on : AlertAccess.off;
      }
    } on Object catch (e) {
      Log.w('alerts', 'permission unknown', e);
      return AlertAccess.off;
    }
    return AlertAccess.notNeeded;
  }

  @override
  Future<AlertAccess> request() async {
    try {
      if (push case final push?) {
        await push.askPermission();
      } else if (_caps.isAndroid) {
        await _plugin
            .resolvePlatformSpecificImplementation<
              AndroidFlutterLocalNotificationsPlugin
            >()
            ?.requestNotificationsPermission();
      } else if (_caps.isIOS) {
        await _plugin
            .resolvePlatformSpecificImplementation<
              IOSFlutterLocalNotificationsPlugin
            >()
            ?.requestPermissions(alert: true, sound: true, badge: true);
      } else if (_caps.isMacOS) {
        await _plugin
            .resolvePlatformSpecificImplementation<
              MacOSFlutterLocalNotificationsPlugin
            >()
            ?.requestPermissions(alert: true, sound: true);
      }
    } on Object catch (e) {
      Log.w('alerts', 'permission not asked', e);
    }
    final now = await status();
    return now;
  }

  @override
  Future<void> openSettings() async {
    try {
      await ph.openAppSettings();
    } on Object catch (e) {
      Log.w('alerts', 'settings not opened', e);
    }
  }
}

/// Tests and the gallery: answers [access], and [grant] is what a request
/// turns it into.
class FakeAlertPermission implements AlertPermission {
  FakeAlertPermission({this.access = AlertAccess.off, this.grant = true});

  AlertAccess access;

  /// The person taps Allow.
  bool grant;
  int asked = 0;
  int settingsOpened = 0;

  @override
  Future<AlertAccess> status() async => access;

  @override
  Future<AlertAccess> request() async {
    asked++;
    if (grant) access = AlertAccess.on;
    return access;
  }

  @override
  Future<void> openSettings() async => settingsOpened++;
}

import 'dart:async';
import 'dart:convert';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';

/// One alert to show.
class LocalAlert {
  const LocalAlert({
    required this.id,
    required this.title,
    required this.body,
    this.payload,
    this.quiet = false,
    this.ring = false,
  });

  final int id;
  final String title;
  final String body;

  /// What a tap opens ([PushOpen.parse]).
  final String? payload;

  /// No sound (the device's quiet hours, for a ring).
  final bool quiet;

  /// A doorbell: urgent where the system has that.
  final bool ring;
}

/// Where alerts are shown: the system's notifications on a computer.
abstract interface class AlertSink {
  /// Reports taps.
  Future<void> start(void Function(PushOpen open) onTap);

  /// Asks to show alerts where the system asks (macOS). Not called at
  /// start: the app asks after saying why (AlertPermission).
  Future<void> askPermission();
  Future<void> show(LocalAlert alert);
}

/// Alerts on a computer while the app runs (ADR 0109): there's no push,
/// so they come from the active hub's live updates. The hub decides which
/// ones alert this device (`notify` on `event` and `ring`, the rules pushes
/// use: Away mode, mutes, quiet hours, the cameras it sees); this only
/// shows them. Someone asking to join (sent to owners and admins only)
/// alerts too, as its push notice does on a phone.
///
/// Only the active hub is followed: another paired hub's alerts wait for
/// the app to switch to it, or for its phones.
class SocketAlerts {
  SocketAlerts({
    required this.sessions,
    required this.sink,
    required this.onTap,
    AppLocalizations? l10n,
  }) : _l = l10n ?? AppLocalizationsEn();

  final HubSessions sessions;
  final AlertSink sink;
  final void Function(PushOpen open) onTap;
  final AppLocalizations _l;

  HubRepository? _hub;
  StreamSubscription<HubUpdate>? _sub;
  int? _generation;
  bool _started = false;

  /// Camera names by id, per hub, read when an alert needs one.
  final Map<String, String> _names = {};

  Future<void> start() async {
    if (_started) return;
    _started = true;
    try {
      await sink.start(onTap);
    } on Object catch (e) {
      Log.w('alerts', 'notifications unavailable', e);
    }
    sessions.addListener(_follow);
    _follow();
  }

  void _follow() {
    if (_generation == sessions.generation) return;
    _generation = sessions.generation;
    unawaited(_sub?.cancel());
    _names.clear();
    _hub = sessions.active;
    _sub = _hub?.updates.listen((u) => unawaited(_onUpdate(u)));
  }

  Future<void> _onUpdate(HubUpdate u) async {
    final hub = _hub;
    if (hub == null) return;
    final alert = switch (u) {
      EventArrived(:final event, notify: true) => LocalAlert(
        id: PushDelivery.notificationId(hub.hubId, event.id),
        // "Front Door saw someone" (2026-12-05).
        // An alert stays in the list after the event ends: "saw", never
        // "sees now".
        title: kindSentence(
          _l,
          event.aiLabel,
          event.kind,
          await _cameraName(hub, event.cameraId),
        ),
        body: event.ai?.caption ?? '',
        payload: jsonEncode({'hubId': hub.hubId, 'event': event.toJson()}),
      ),
      RingArrived(
        :final event,
        :final cameraName,
        :final quiet,
        notify: true,
      ) =>
        LocalAlert(
          id: PushDelivery.notificationId(hub.hubId, event.id),
          title: kindSentence(_l, null, Detection.visitor, cameraName),
          body: '',
          payload: jsonEncode({
            'hubId': hub.hubId,
            'event': event.toJson(),
            'ring': true,
          }),
          quiet: quiet,
          ring: true,
        ),
      PairRequestArrived(:final request) => LocalAlert(
        id: PushDelivery.notificationId(hub.hubId, 'request:${request.id}'),
        title: _l.pairRequestsNotice,
        body: request.deviceName,
        payload: jsonEncode({
          'hubId': hub.hubId,
          'open': PushDelivery.openPairRequests,
        }),
      ),
      CameraUpdated(:final camera) => _remember(camera),
      _ => null,
    };
    if (alert == null || hub != _hub) return;
    try {
      await sink.show(alert);
    } on Object catch (e) {
      Log.w('alerts', 'alert not shown', e);
    }
  }

  LocalAlert? _remember(Camera camera) {
    _names[camera.id] = camera.name;
    return null;
  }

  Future<String> _cameraName(HubRepository hub, String id) async {
    if (_names[id] case final name?) return name;
    final cameras = (await hub.cameras()).valueOrNull ?? const <Camera>[];
    for (final c in cameras) {
      _names[c.id] = c.name;
    }
    return _names[id] ?? '';
  }

  Future<void> dispose() async {
    sessions.removeListener(_follow);
    await _sub?.cancel();
  }
}

/// The system's notifications on macOS, Windows and Linux
/// (flutter_local_notifications).
class DesktopAlertSink implements AlertSink {
  DesktopAlertSink([FlutterLocalNotificationsPlugin? plugin])
    : _plugin = plugin ?? FlutterLocalNotificationsPlugin();

  final FlutterLocalNotificationsPlugin _plugin;

  /// Windows: who sends them (the app id of the installer's Start menu
  /// shortcut and of the app's process: app/release/camstead.iss,
  /// windows/runner/main.cpp) and the toast activator's class id (the
  /// shortcut's too). Keep the three the same.
  static const windowsAppId = 'LightningStudio.Camstead';
  static const windowsGuid = 'd9f30b07-5a72-4c4c-9904-8b7774912d41';

  @override
  Future<void> start(void Function(PushOpen open) onTap) async {
    void open(NotificationResponse response) {
      final payload = response.payload;
      if (payload == null) return;
      final what = PushOpen.parse(payload, action: response.actionId);
      if (what != null) onTap(what);
    }

    final l = AppLocalizationsEn();
    await _plugin.initialize(
      settings: InitializationSettings(
        // Asked once a real hub is open ([askPermission]).
        macOS: const DarwinInitializationSettings(
          requestAlertPermission: false,
          requestBadgePermission: false,
          requestSoundPermission: false,
        ),
        linux: LinuxInitializationSettings(defaultActionName: l.desktopOpen),
        windows: const WindowsInitializationSettings(
          appName: 'Camstead',
          appUserModelId: windowsAppId,
          guid: windowsGuid,
        ),
      ),
      onDidReceiveNotificationResponse: open,
    );
  }

  @override
  Future<void> askPermission() async {
    await _plugin
        .resolvePlatformSpecificImplementation<
          MacOSFlutterLocalNotificationsPlugin
        >()
        ?.requestPermissions(alert: true, sound: true);
  }

  @override
  Future<void> show(LocalAlert alert) => _plugin.show(
    id: alert.id,
    title: alert.title,
    body: alert.body,
    payload: alert.payload,
    notificationDetails: NotificationDetails(
      macOS: DarwinNotificationDetails(
        presentSound: !alert.quiet,
        interruptionLevel: alert.ring && !alert.quiet
            ? InterruptionLevel.timeSensitive
            : InterruptionLevel.active,
      ),
      linux: LinuxNotificationDetails(
        urgency: alert.ring && !alert.quiet
            ? LinuxNotificationUrgency.critical
            : LinuxNotificationUrgency.normal,
        suppressSound: alert.quiet,
      ),
      windows: WindowsNotificationDetails(
        audio: alert.quiet ? WindowsNotificationAudio.silent() : null,
      ),
    ),
  );
}

/// Tests: keeps what was shown.
class RecordingAlertSink implements AlertSink {
  final List<LocalAlert> shown = [];
  void Function(PushOpen open)? tap;
  int asked = 0;

  @override
  Future<void> start(void Function(PushOpen open) onTap) async => tap = onTap;

  @override
  Future<void> askPermission() async => asked++;

  @override
  Future<void> show(LocalAlert alert) async => shown.add(alert);
}

import 'dart:async';

import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/remote/remote_session.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:clock/clock.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:intl/intl.dart';

/// The buttons under a camera's alert: "Snooze 1 hour" works without opening
/// the app, "Alert settings" opens that camera's alerts. A ring has its own
/// ([RingAlerts]); a snooze never holds a ring.
abstract final class EventAlerts {
  static const snooze = 'event.snooze';
  static const settings = 'event.settings';

  /// How long the button holds a camera's alerts.
  static const snoozeMinutes = 60;

  /// The iOS categories the notification extension gives an alert
  /// (`PushAlert.swift`): with both buttons, or "Alert settings" alone where
  /// a snooze can't hold ([snoozes]).
  static const category = 'camstead.event';
  static const settingsCategory = 'camstead.event.settings';

  /// Whether a snooze holds on [hub]. Not where the hub is inside this phone:
  /// with the app closed nothing runs to keep or end it.
  static bool snoozes(PairedHub hub) => !hub.addresses.any((a) => a.isLoopback);

  static List<AndroidNotificationAction> android(
    AppLocalizations l, {
    required bool snooze,
  }) => [
    if (snooze)
      AndroidNotificationAction(EventAlerts.snooze, l.alertsActionSnooze),
    AndroidNotificationAction(settings, l.alertsOpen, showsUserInterface: true),
  ];

  static List<DarwinNotificationCategory> ios(AppLocalizations l) {
    final open = DarwinNotificationAction.plain(
      settings,
      l.alertsOpen,
      options: {DarwinNotificationActionOption.foreground},
    );
    return [
      DarwinNotificationCategory(
        category,
        actions: [
          DarwinNotificationAction.plain(snooze, l.alertsActionSnooze),
          open,
        ],
      ),
      DarwinNotificationCategory(settingsCategory, actions: [open]),
    ];
  }
}

/// What a snooze from an alert's button did, in words for the notification
/// that says so.
class SnoozeAnswer {
  const SnoozeAnswer({
    required this.ok,
    required this.title,
    required this.body,
  });

  factory SnoozeAnswer.of(
    AppLocalizations l,
    Result<DateTime> result, {
    required String cameraName,
  }) => switch (result) {
    Ok(:final value) => SnoozeAnswer(
      ok: true,
      title: l.alertsSnoozedUntil(
        DateFormat.jm(l.localeName).format(value.toLocal()),
      ),
      body: cameraName,
    ),
    Err() => SnoozeAnswer(
      ok: false,
      title: l.alertsActionFailed,
      body: l.alertsActionFailedHelper,
    ),
  };

  final bool ok;
  final String title;
  final String body;
}

/// Tells a camera's hub to hold its alerts for an hour: at home, over the
/// VPN or through the rendezvous, with the app open or not.
class AlertSnoozer {
  const AlertSnoozer({
    required this.store,
    required this.openHub,
    this.timeout = const Duration(seconds: 20),
  });

  final HubStore store;
  final HubRepository Function(PairedHub hub, String token) openHub;

  /// iOS gives a button about 30 s in the background.
  final Duration timeout;

  /// When the snooze ends.
  Future<Result<DateTime>> snooze(String hubId, String cameraId) async {
    final hub = (await store.all()).where((h) => h.id == hubId).firstOrNull;
    final token = hub == null ? null : await store.token(hubId);
    if (hub == null || token == null) {
      return const Err(AppFailure(FailureKind.unauthorized));
    }
    final repo = openHub(hub, token);
    try {
      return await _ask(repo, cameraId).timeout(
        timeout,
        onTimeout: () => const Err(AppFailure(FailureKind.offline)),
      );
    } on Object {
      return const Err(AppFailure(FailureKind.offline));
    } finally {
      await repo.dispose();
    }
  }

  Future<Result<DateTime>> _ask(HubRepository repo, String cameraId) async {
    // A read first: it finds the way to the hub, and is safe to repeat.
    final reached = await repo.hub();
    if (reached.failureOrNull case final f?) return Err(f);
    final answer = await repo.snoozeAlerts(
      cameraId,
      minutes: EventAlerts.snoozeMinutes,
    );
    return switch (answer) {
      Err(:final failure) => Err(failure),
      Ok(:final value) => switch (value.cameras?[cameraId]?.snoozedUntil) {
        final until? => Ok(until),
        null => const Err(AppFailure(FailureKind.unknown)),
      },
    };
  }
}

/// Android: an alert's button that doesn't open the app, in an engine of its
/// own. A ring's Dismiss has nothing left to do (the plugin cleared the
/// alert). It must be a top-level entry point.
@pragma('vm:entry-point')
Future<void> alertActionInBackground(
  NotificationResponse response, {
  @visibleForTesting Future<void> Function() listen = listenForUnifiedPushHere,
}) async {
  WidgetsFlutterBinding.ensureInitialized();
  // This engine stays in the process, and its UnifiedPush plugin is then the
  // one the service sends messages to: unless Dart listens here, every alert
  // that comes before the process dies is dropped (2026-12-13, Android QA).
  await listen();
  final payload = response.payload;
  if (response.actionId != EventAlerts.snooze || payload == null) return;
  await _withStore((store, delivery) async {
    await delivery.initialize();
    final answer = await snoozeFromAlert(store, payload);
    if (answer == null) return;
    await delivery.showSnooze(answer, id: response.id ?? 0, payload: payload);
  });
}

/// iOS: the channel to `ios/Runner/AlertActions.swift`.
const alertActionsChannel = MethodChannel('camstead/alert_actions');

/// iOS, the app closed: `AlertActions.swift` runs this in an engine without a
/// screen, hands over the alert's data and shows the answer.
@pragma('vm:entry-point')
Future<void> alertActionsHeadless() async {
  WidgetsFlutterBinding.ensureInitialized();
  SnoozeAnswer? answer;
  try {
    final data = await alertActionsChannel.invokeMapMethod<String, dynamic>(
      'pending',
    );
    if (data != null) {
      await _withStore((store, delivery) async {
        final payload = await delivery.opened(data);
        if (payload != null) answer = await snoozeFromAlert(store, payload);
      });
    }
  } on Object {
    Log.w('push', 'snooze from an alert unavailable');
  }
  await alertActionsChannel.invokeMethod<void>('done', answerForIos(answer));
}

/// What `AlertActions.swift` shows; null: it says the snooze failed.
Map<String, Object> answerForIos(SnoozeAnswer? answer) {
  final a =
      answer ??
      SnoozeAnswer.of(
        AppLocalizationsEn(),
        const Err(AppFailure(FailureKind.unknown)),
        cameraName: '',
      );
  return {'ok': a.ok, 'title': a.title, 'body': a.body};
}

/// Snoozes the camera of the alert with [payload] ([PushDelivery.payloadOf]);
/// null when it names none.
Future<SnoozeAnswer?> snoozeFromAlert(
  HubStore store,
  String payload, {
  HubRepository Function(PairedHub hub, String token)? openHub,
}) async {
  final open = PushOpen.parse(payload, action: EventAlerts.settings);
  if (open is! OpenCameraAlerts) return null;
  final result = await AlertSnoozer(
    store: store,
    openHub: openHub ?? _openHub,
  ).snooze(open.hubId, open.cameraId);
  Log.i(
    'push',
    'snooze from an alert: ${result.isOk ? 'on' : result.failureOrNull?.kind}',
  );
  // An engine without the app has no dates to write "5:30 PM" with.
  await initializeDateFormatting('en');
  return SnoozeAnswer.of(
    AppLocalizationsEn(),
    result,
    cameraName: open.cameraName,
  );
}

/// A hub reached with nothing of the running app: the paired addresses, then
/// a session through its helper.
HubRepository _openHub(PairedHub hub, String token) {
  const clock = Clock();
  final identity = DeviceIdentity(secrets: SecureSecretStore());
  return RealHubRepository(
    hub: hub,
    token: token,
    openRemote: (to) => RemoteSession.open(
      hub: to.hub,
      identity: identity,
      clock: clock,
      rendezvous: to.rendezvous,
      iceServers: to.iceServers,
    ),
    defaultHelperUrl: Env.fromDefines().rendezvousUrl,
    resolveRendezvous: discoverRendezvous,
    clock: clock,
  );
}

/// The paired hubs and the push key, for an engine without the app.
Future<void> _withStore(
  Future<void> Function(HubStore store, PushDelivery delivery) run,
) async {
  final db = AppDatabase.open();
  try {
    final secrets = SecureSecretStore();
    final store = HubStore(dao: db.hubsDao, secrets: secrets);
    await run(
      store,
      PushDelivery(
        cipher: PushCipher(secrets, clock: const Clock()),
        hubIds: () async => (await store.all()).map((h) => h.id).toList(),
      ),
    );
  } on Object {
    // Never print payloads or platform exceptions.
    Log.w('push', 'snooze from an alert failed');
  } finally {
    await db.close();
  }
}

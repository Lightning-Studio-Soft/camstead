import 'package:camstead/bootstrap.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/di/core_module.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/push/push_service.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:integration_test/integration_test.dart';

/// Uses a dedicated QA hub and actual FCM. The host waits for the READY
/// marker then invokes the Rust push_probe example. Tokens never enter logs.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets('FCM encrypted event decrypts and displays on Android', (
    tester,
  ) async {
    await GetIt.I.reset();
    final app = await prepareApp(
      const Env(
        name: 'push-qa',
        devMenu: true,
        demoLiveEvents: false,
        pushEnabled: true,
      ),
      overrides: CoreOverrides(
        deviceIdentity: DeviceIdentity(
          secrets: SecureSecretStore(),
          deviceName: () async => 'Push QA',
        ),
      ),
    );
    await tester.pumpWidget(app);
    final paired = await GetIt.I<PairingRepository>().pair(
      PairLink.parse(const String.fromEnvironment('PAIR_URI')),
    );
    expect(paired.isOk, isTrue, reason: '${paired.failureOrNull}');
    final hub = GetIt.I<HubSessions>().require;
    final identity = paired.valueOrNull!;
    addTearDown(() async {
      await hub.registerPush(const PushRegistration());
      await hub.removeDevice(identity.deviceId);
      await GetIt.I<HubSessions>().forget(identity.id);
    });
    final push = GetIt.I<PushService>();
    var foregroundCount = 0;
    final subscription = push.received.listen((shown) {
      if (shown) foregroundCount++;
    });
    addTearDown(subscription.cancel);
    final received = push.received
        .firstWhere((shown) => shown)
        .timeout(const Duration(seconds: 90));
    debugPrint('CAMSTEAD_RESULT PUSH_QA_READY');
    expect(await received, isTrue);
    final active = await push.delivery.notifications.getActiveNotifications();
    expect(
      active.any(
        (n) => n.title == 'Test camera saw someone' && (n.body ?? '').isEmpty,
      ),
      isTrue,
    );
    debugPrint('CAMSTEAD_RESULT real FCM: decrypted synthetic event displayed');
    for (final n in active.where((n) => n.body == 'Test camera')) {
      if (n.id != null) await push.delivery.notifications.cancel(id: n.id!);
    }
    debugPrint('CAMSTEAD_RESULT PUSH_QA_BACKGROUND');
    final wait = Stopwatch()..start();
    var backgroundShown = false;
    while (wait.elapsed < const Duration(seconds: 60)) {
      await Future<void>.delayed(const Duration(milliseconds: 500));
      final notifications = await push.delivery.notifications
          .getActiveNotifications();
      if (notifications.any((n) => n.body == 'Test camera')) {
        backgroundShown = true;
        for (final n in notifications.where((n) => n.body == 'Test camera')) {
          if (n.id != null) await push.delivery.notifications.cancel(id: n.id!);
        }
        break;
      }
    }
    expect(backgroundShown, isTrue);
    expect(
      foregroundCount,
      1,
      reason: 'The second event must use the background isolate',
    );
    debugPrint(
      'CAMSTEAD_RESULT real FCM: background isolate decrypted and displayed',
    );
  });
}

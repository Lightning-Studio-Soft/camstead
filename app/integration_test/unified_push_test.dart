import 'package:camstead/bootstrap.dart';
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

import 'support.dart';

/// Alerts with no Google and no Camstead server: the app registers through
/// the UnifiedPush distributor installed on the device (ntfy, pointed at a
/// ntfy server on the host), and the hub (an isolated QA hub with no helper)
/// sends Web Push straight to it. Driven by
/// `docs/qa/2026-10-09-away-access/unifiedpush_qa.sh`, which runs the hub's
/// push_probe at `UP_READY`. The device stays registered after the test so
/// the script can check delivery with the app closed; it unpairs it after.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets(
    'UnifiedPush: the hub alerts the phone through its distributor',
    timeout: const Timeout(Duration(minutes: 5)),
    (tester) async {
      await GetIt.I.reset();
      final app = await prepareApp(
        // pushEnabled is FCM: off, so only UnifiedPush can deliver.
        const Env(name: 'push-qa', devMenu: true, demoLiveEvents: false),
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
      expect(GetIt.I<HubSessions>().hasHub, isTrue);

      final push = GetIt.I<PushService>();
      final start = DateTime.now();
      while (push.registeredWith != 'unifiedpush') {
        if (DateTime.now().difference(start) > const Duration(seconds: 60)) {
          fail('never registered through UnifiedPush');
        }
        await pumpFor(tester, const Duration(milliseconds: 500));
      }
      debugPrint(
        'CAMSTEAD_RESULT registered through UnifiedPush in '
        '${DateTime.now().difference(start).inMilliseconds} ms',
      );
      final received = push.received
          .firstWhere((shown) => shown)
          .timeout(const Duration(seconds: 60));
      final asked = DateTime.now();
      debugPrint('CAMSTEAD_RESULT UP_READY');
      expect(await received, isTrue);
      debugPrint(
        'CAMSTEAD_RESULT foreground alert shown '
        '${DateTime.now().difference(asked).inMilliseconds} ms after UP_READY',
      );
    },
  );
}

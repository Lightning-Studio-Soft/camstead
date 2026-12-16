import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub_key.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// The README's desktop picture, in demo mode only (rule 11): the cameras
/// beside the Living Room's live view. Run on a computer through
/// docs/qa/2026-10-26-desktop-clients/linux/shots.sh (Linux, headless),
/// which saves the screen at `CAMSTEAD_SHOT desktop`.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('readme desktop picture', (tester) async {
    await launchApp(
      tester,
      env: const Env(name: 'e2e', devMenu: false, demoLiveEvents: false),
      // Demo mode keeps nothing secret: no keyring needed headless.
      secrets: MemorySecretStore(),
      hubKeyVault: MemoryHubKeyVault(),
    );
    final sessions = GetIt.I<HubSessions>();
    await GetIt.I<ThemeCubit>().reset();
    await GetIt.I<ThemeCubit>().selectTheme('lagoon');
    await enterDemo(tester);
    await sessions.active!.setMode(HubMode.home);
    GetIt.I<GoRouter>().go(AppRoutes.cameras);
    final living = find.byKey(const Key('camera.${DemoHub.livingId}'));
    await waitFor(tester, living);
    await pumpFor(tester, const Duration(seconds: 2));
    await tester.tap(living);
    await waitFor(tester, find.text('Live · Standard'));
    // Long enough for the test's tap marker to fade.
    await pumpFor(tester, const Duration(seconds: 4));
    await shot(tester, 'desktop');
  });
}

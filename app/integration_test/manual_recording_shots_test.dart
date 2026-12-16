import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets('manual recording screenshots use demo imagery', (tester) async {
    await launchApp(tester);
    final sessions = GetIt.I<HubSessions>();
    await sessions.startDemo();
    final router = GetIt.I<GoRouter>();
    final themes = GetIt.I<ThemeCubit>();
    for (final theme in ['lagoon', 'lagoon_night', 'sunrise']) {
      await themes.reset();
      await themes.selectTheme(theme);
      router.go(AppRoutes.camera(DemoHub.livingId));
      await waitFor(tester, find.text('Live · Standard'));
      final cubit = tester.element(find.byType(CameraView)).read<LiveCubit>();
      await shot(tester, '${theme}_01_record_ready');
      await tester.ensureVisible(find.byKey(const Key('live.record')));
      await tester.tap(find.byKey(const Key('live.record')));
      await pumpFor(tester, const Duration(seconds: 2));
      expect(cubit.state.recording.active, isTrue);
      tester
          .state<ScrollableState>(
            find
                .descendant(
                  of: find.byType(CameraView),
                  matching: find.byType(Scrollable),
                )
                .first,
          )
          .position
          .jumpTo(0);
      await shot(tester, '${theme}_02_recording');
      await tester.tap(find.byKey(const Key('live.record')));
      await waitFor(
        tester,
        find.byKey(const Key('live.openRecording')).hitTestable(),
      );
      await shot(tester, '${theme}_03_saved');
      router.go(AppRoutes.cameras);
      await pumpFor(tester, const Duration(seconds: 1));
    }
  });
}

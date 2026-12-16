import 'package:camstead/features/cloud_ai/data/fake_ai_cloud.dart';
import 'package:camstead/features/cloud_ai/presentation/cubit/cloud_ai_cubit.dart';
import 'package:camstead/features/cloud_ai/presentation/screens/cloud_ai_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

const _hub = 'hub-1';

/// App Store guideline 5.1.2(i): turning Cloud AI on shows the sheet that
/// names Anthropic, and nothing reaches the cloud before Turn on.
void main() {
  testWidgets('Not now sends nothing; Turn on switches it on', (tester) async {
    tester.view
      ..physicalSize = const Size(1170, 2532)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final cloud = FakeAiCloud()..seed(_hub, enabled: false);
    final cubit = CloudAiCubit(
      hubId: _hub,
      cloud: cloud,
      clock: testClock,
      owner: true,
    );
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(BlocProvider.value(value: cubit, child: const CloudAiView())),
    );
    await tester.pump(const Duration(seconds: 1));
    expect(
      find.text('Alert pictures go to Anthropic to be described'),
      findsOneWidget,
    );

    Future<void> openSheet() async {
      await tester.tap(find.byKey(const Key('cloudAi.switch')));
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      expect(find.text("Use Anthropic's AI?"), findsOneWidget);
      expect(
        find.text('Pictures go to Anthropic, never kept by us'),
        findsOneWidget,
      );
    }

    await openSheet();
    await tester.tap(find.text('Not now'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(find.text("Use Anthropic's AI?"), findsNothing);
    expect(cloud.homes[_hub], isFalse);
    expect(cubit.state.enabled, isFalse);

    await openSheet();
    await tester.tap(find.byKey(const Key('cloudAi.consent.turnOn')));
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(cloud.homes[_hub], isTrue);
    expect(cubit.state.enabled, isTrue);

    // Off asks nothing.
    await tester.tap(find.byKey(const Key('cloudAi.switch')));
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(find.text("Use Anthropic's AI?"), findsNothing);
    expect(cloud.homes[_hub], isFalse);
  });
}

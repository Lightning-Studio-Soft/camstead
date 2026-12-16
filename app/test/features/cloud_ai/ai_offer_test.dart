import 'dart:async';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/cloud_ai/cloud_ai_module.dart';
import 'package:camstead/features/cloud_ai/data/fake_ai_cloud.dart';
import 'package:camstead/features/cloud_ai/domain/ai_cloud.dart';
import 'package:camstead/features/cloud_ai/domain/ai_offer.dart';
import 'package:camstead/features/cloud_ai/presentation/cubit/cloud_ai_cubit.dart';
import 'package:camstead/features/cloud_ai/presentation/screens/cloud_ai_screen.dart';
import 'package:camstead/features/cloud_ai/presentation/widgets/today_card.dart';
import 'package:clock/clock.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/themed.dart';

const _hub = 'hub-1';
final _clock = Clock.fixed(DateTime.utc(2026, 12, 5, 12));

/// Cloud AI is offered only when the cloud has the Claude key and the
/// owner's `ai/enabled` (ADR 0116): `GET /v1/ai` `available`.
void main() {
  group('AiOffer', () {
    test('not offered until the cloud says available', () async {
      final cloud = FakeAiCloud(available: false);
      final offer = AiOffer(cloud);
      expect(offer.offered, isFalse);
      await offer.refresh();
      expect(offer.offered, isFalse);
      cloud.available = true;
      var told = 0;
      offer.addListener(() => told++);
      await offer.refresh();
      expect((offer.offered, told), (true, 1));
      offer.dispose();
    });

    test('a failed read keeps it; signing out forgets it', () async {
      final cloud = FakeAiCloud();
      final offer = AiOffer(cloud);
      await offer.refresh();
      expect(offer.offered, isTrue);
      cloud.failNext = const AppFailure(FailureKind.offline);
      await offer.refresh();
      expect(offer.offered, isTrue);
      cloud.failNext = const AppFailure(
        FailureKind.unauthorized,
        code: AiErrors.signedOut,
      );
      await offer.refresh();
      expect(offer.offered, isFalse);
      offer.dispose();
    });

    test('asked again when the app comes back', () async {
      final cloud = FakeAiCloud(available: false);
      final resumes = StreamController<void>();
      final offer = AiOffer(cloud, resumes: resumes.stream);
      await offer.refresh();
      expect(offer.offered, isFalse);
      // The owner switched Cloud AI on while the app was in the background.
      cloud.available = true;
      resumes.add(null);
      await pumpEventQueue();
      expect(offer.offered, isTrue);
      cloud.available = false;
      resumes.add(null);
      await pumpEventQueue();
      expect(offer.offered, isFalse);
      offer.dispose();
      await resumes.close();
    });

    test('nothing offered without a cloud', () async {
      final offer = AiOffer(const _NoCloud());
      await offer.refresh();
      expect(offer.offered, isFalse);
      offer.dispose();
    });
  });

  group('the settings page', () {
    Future<CloudAiCubit> pump(WidgetTester tester, FakeAiCloud cloud) async {
      final cubit = CloudAiCubit(
        hubId: _hub,
        cloud: cloud,
        clock: _clock,
        owner: true,
      );
      await tester.runAsync(cubit.load);
      await tester.pumpWidget(
        themedApp(
          const Column(
            children: [
              TodayCard(),
              Expanded(child: CloudAiView()),
            ],
          ),
          providers: [BlocProvider<CloudAiCubit>.value(value: cubit)],
        ),
      );
      await tester.pumpAndSettle();
      return cubit;
    }

    testWidgets('AI off on the cloud: no upsell, no switch, no Today', (
      tester,
    ) async {
      final cubit = await pump(
        tester,
        FakeAiCloud(entitled: false, available: false),
      );
      expect(find.byType(CloudAiUpsell), findsNothing);
      // Calm, not the offline line (2026-12-05).
      expect(find.byKey(const Key('cloudAi.notAvailable')), findsOneWidget);
      expect(find.text('Not available'), findsOneWidget);
      expect(find.byKey(const Key('cloudAi.offline')), findsNothing);
      expect(find.byKey(const Key('cloudAi.switch')), findsNothing);
      expect(find.byKey(const Key('cloudAi.today')), findsNothing);
      await cubit.close();
    });

    testWidgets('AI off even with the plan: no switch, no Today', (
      tester,
    ) async {
      final cubit = await pump(
        tester,
        FakeAiCloud(available: false)..seed(_hub, enabled: true),
      );
      expect(find.byKey(const Key('cloudAi.switch')), findsNothing);
      expect(find.byKey(const Key('cloudAi.today')), findsNothing);
      await cubit.close();
    });

    testWidgets('the cloud unreachable: the offline line', (tester) async {
      final cubit = await pump(
        tester,
        FakeAiCloud()..failNext = const AppFailure(FailureKind.offline),
      );
      expect(find.byKey(const Key('cloudAi.offline')), findsOneWidget);
      expect(find.byKey(const Key('cloudAi.notAvailable')), findsNothing);
      await cubit.close();
    });

    testWidgets('AI on, no plan: the upsell', (tester) async {
      final cubit = await pump(tester, FakeAiCloud(entitled: false));
      expect(find.byType(CloudAiUpsell), findsOneWidget);
      expect(find.byKey(const Key('cloudAi.switch')), findsNothing);
      await cubit.close();
    });

    testWidgets('AI on, with the plan: the switch and Today', (tester) async {
      final cubit = await pump(
        tester,
        FakeAiCloud()..seed(_hub, enabled: true),
      );
      expect(find.byType(CloudAiUpsell), findsNothing);
      expect(find.byKey(const Key('cloudAi.switch')), findsOneWidget);
      expect(find.byKey(const Key('cloudAi.today')), findsOneWidget);
      await cubit.close();
    });
  });
}

class _NoCloud extends UnavailableAiCloud {
  const _NoCloud();
}

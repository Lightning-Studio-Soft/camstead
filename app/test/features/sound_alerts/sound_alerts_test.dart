import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/sound_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/events/domain/event_filter.dart';
import 'package:camstead/features/sound_alerts/presentation/cubit/sound_alerts_cubit.dart';
import 'package:camstead/features/sound_alerts/presentation/screens/sound_alerts_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// A hub from before sound alerts: the route isn't there.
class _OldHub extends FakeHubRepository {
  _OldHub() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<SoundDetection>> soundDetection(String cameraId) async =>
      const Err(AppFailure(FailureKind.notFound));
}

void main() {
  const off = SoundDetection(loud: false, cry: false, sensitivity: 50);

  blocTest<SoundAlertsCubit, SoundAlertsState>(
    'loads off, then turns crying on and saves',
    build: () => SoundAlertsCubit(fakeHub(), DemoHub.livingId),
    act: (c) async {
      await c.load();
      await c.setCry(on: true);
      await c.setCry(on: true); // no change: no write
      await c.setSensitivity(80);
    },
    skip: 1,
    expect: () => [
      isA<SoundAlertsState>()
          .having((s) => s.saving, 'saving', true)
          .having((s) => s.view?.cry, 'shows the change', true),
      isA<SoundAlertsState>()
          .having((s) => s.settings?.cry, 'saved', true)
          .having((s) => s.effect, 'effect', SoundAlertsEffect.saved),
      isA<SoundAlertsState>().having((s) => s.saving, 'saving', true),
      isA<SoundAlertsState>()
          .having((s) => s.settings?.sensitivity, 'sensitivity', 80)
          .having((s) => s.settings?.cry, 'kept', true),
    ],
  );

  blocTest<SoundAlertsCubit, SoundAlertsState>(
    'a member can read nothing and change nothing',
    build: () =>
        SoundAlertsCubit(fakeHub(role: HubRole.member), DemoHub.livingId),
    act: (c) async {
      await c.load();
      await c.setLoud(on: true);
    },
    expect: () => [
      isA<SoundAlertsState>().having((s) => s.settings, 'settings', isNull),
    ],
  );

  test('a sensitivity out of range is refused and reloaded', () async {
    final hub = fakeHub();
    final c = SoundAlertsCubit(hub, DemoHub.livingId);
    addTearDown(c.close);
    await c.load();
    await c.setSensitivity(0);
    expect(c.state.effect, SoundAlertsEffect.failed);
    expect(c.state.settings, off);
  });

  test('an older hub says so', () async {
    final c = SoundAlertsCubit(_OldHub(), DemoHub.livingId);
    addTearDown(c.close);
    await c.load();
    expect(c.state.oldHub, isTrue);
  });

  test('the history filters and labels know the new kinds', () {
    expect(EventFilter.sounds.kind, Detection.sound);
    expect(EventFilter.crying.kind, Detection.cry);
  });

  testWidgets('switches are off where the hub can not listen', (tester) async {
    final hub = fakeHub();
    hub.sounds[DemoHub.livingId] = const SoundDetection(
      loud: false,
      cry: false,
      sensitivity: 50,
      unavailable: 'on_demand',
    );
    final cubit = SoundAlertsCubit(hub, DemoHub.livingId);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(value: cubit, child: const SoundAlertsView()),
      ),
    );
    await tester.pump();
    final loud = tester.widget<Switch>(
      find.descendant(
        of: find.byKey(const Key('soundAlerts.loud')),
        matching: find.byType(Switch),
      ),
    );
    expect(loud.onChanged, isNull);
    expect(find.byKey(const Key('soundAlerts.sensitivity')), findsNothing);
  });

  testWidgets('turning loud sounds on shows the sensitivity', (tester) async {
    final hub = fakeHub();
    final cubit = SoundAlertsCubit(hub, DemoHub.livingId);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(value: cubit, child: const SoundAlertsView()),
      ),
    );
    await tester.pump();
    expect(find.byKey(const Key('soundAlerts.sensitivity')), findsNothing);
    await tester.tap(find.byKey(const Key('soundAlerts.loud')));
    await tester.pumpAndSettle();
    expect(hub.sounds[DemoHub.livingId]?.loud, isTrue);
    expect(find.byKey(const Key('soundAlerts.sensitivity')), findsOneWidget);
  });
}

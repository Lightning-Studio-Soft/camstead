import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/clip_export_dto.dart';
import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/sd_card/presentation/cubit/sd_schedule_cubit.dart';
import 'package:camstead/features/sd_card/presentation/screens/sd_schedule_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// A hub whose write answers are lost: the write reached the camera.
class _LostWriteHub extends FakeHubRepository {
  _LostWriteHub() : super(clock: testClock, bundle: DiskBundle());
  int writes = 0;

  @override
  Future<Result<SdSchedule>> setSdSchedule(
    String cameraId,
    SdSchedulePatch patch,
  ) async {
    writes++;
    await super.setSdSchedule(cameraId, patch);
    return const Err(AppFailure(FailureKind.offline));
  }
}

/// A hub that changed the schedule meanwhile (Reolink's app, say).
class _StaleHub extends FakeHubRepository {
  _StaleHub() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<SdSchedule>> setSdSchedule(
    String cameraId,
    SdSchedulePatch patch,
  ) => super.setSdSchedule(
    cameraId,
    SdSchedulePatch(revision: 'old', schedule: patch.schedule),
  );
}

void main() {
  final timerOff = AlarmWeek.never(Trigger.timer);
  final nights = [
    for (var d = 0; d < 7; d++)
      for (var h = 0; h < 24; h++)
        if (h >= 22 || h < 6) '1' else '0',
  ].join();

  group('SdScheduleCubit', () {
    blocTest<SdScheduleCubit, SdScheduleState>(
      "reads the card's weeks, one per trigger",
      build: () => SdScheduleCubit(fakeHub(), DemoHub.livingId),
      act: (c) => c.load(),
      verify: (c) {
        final s = c.state;
        expect(s.loading, isFalse);
        expect(s.weeks.map((w) => w.trigger), [
          Trigger.motion,
          Trigger.person,
          Trigger.pet,
          Trigger.timer,
        ]);
        expect(s.schedule!.weekOf(Trigger.timer)!.hours, nights);
        expect(s.dirty, isFalse);
      },
    );

    blocTest<SdScheduleCubit, SdScheduleState>(
      'a camera without a card says so',
      build: () => SdScheduleCubit(fakeHub(), DemoHub.doorId),
      act: (c) => c.load(),
      verify: (c) => expect(c.state.unsupported, isTrue),
    );

    final hub = fakeHub();
    blocTest<SdScheduleCubit, SdScheduleState>(
      'changes wait for Save, which sends only them',
      build: () => SdScheduleCubit(hub, DemoHub.livingId),
      act: (c) async {
        await c.load();
        c.setWeek(timerOff);
        expect(c.state.dirty, isTrue);
        expect(c.state.weeks.last, timerOff);
        expect(hub.sdScheduleWrites, isEmpty);
        await c.save();
      },
      verify: (c) {
        expect(hub.sdScheduleWrites.single.$2.schedule, [timerOff]);
        expect(c.state.dirty, isFalse);
        expect(c.state.effect, SdScheduleEffect.saved);
        expect(c.state.schedule!.weekOf(Trigger.timer)!.never, isTrue);
      },
    );

    blocTest<SdScheduleCubit, SdScheduleState>(
      'putting a week back as it was is no edit',
      build: () => SdScheduleCubit(fakeHub(), DemoHub.livingId),
      act: (c) async {
        await c.load();
        c
          ..setWeek(timerOff)
          ..setWeek(AlarmWeek(trigger: Trigger.timer, hours: nights));
      },
      verify: (c) => expect(c.state.dirty, isFalse),
    );

    final lost = _LostWriteHub();
    blocTest<SdScheduleCubit, SdScheduleState>(
      'a lost answer reloads, never writes again, and keeps what did not land',
      build: () => SdScheduleCubit(lost, DemoHub.livingId),
      act: (c) async {
        await c.load();
        c.setWeek(timerOff);
        await c.save();
      },
      verify: (c) {
        expect(lost.writes, 1);
        expect(c.state.effect, SdScheduleEffect.failed);
        // It landed: the reload shows it, and nothing is left to save.
        expect(c.state.schedule!.weekOf(Trigger.timer)!.never, isTrue);
        expect(c.state.dirty, isFalse);
      },
    );

    blocTest<SdScheduleCubit, SdScheduleState>(
      'a stale save says the settings changed and keeps the edit',
      build: () => SdScheduleCubit(_StaleHub(), DemoHub.livingId),
      act: (c) async {
        await c.load();
        c.setWeek(timerOff);
        await c.save();
      },
      verify: (c) {
        expect(c.state.effect, SdScheduleEffect.changed);
        expect(c.state.edits, [timerOff]);
      },
    );

    blocTest<SdScheduleCubit, SdScheduleState>(
      'members change nothing',
      build: () =>
          SdScheduleCubit(fakeHub(role: HubRole.member), DemoHub.livingId),
      act: (c) async {
        await c.load();
        c.setWeek(timerOff);
      },
      verify: (c) {
        expect(c.state.schedule, isNull);
        expect(c.state.dirty, isFalse);
      },
    );
  });

  testWidgets('the screen lists the weeks and saves', (tester) async {
    tester.view.physicalSize = const Size(390, 900) * 3;
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final hub = fakeHub();
    final cubit = SdScheduleCubit(hub, DemoHub.livingId);
    addTearDown(cubit.close);
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(value: cubit, child: const SdScheduleView()),
      ),
    );
    await cubit.load();
    await tester.pumpAndSettle();
    for (final trigger in [Trigger.motion, Trigger.person, Trigger.timer]) {
      expect(find.byKey(Key('sdSchedule.$trigger')), findsOneWidget);
    }
    expect(find.byKey(const Key('sdSchedule.streams')), findsOneWidget);
    final save = find.byKey(const Key('sdSchedule.save'));
    await tester.tap(save);
    await tester.pumpAndSettle();
    expect(hub.sdScheduleWrites, isEmpty, reason: 'nothing to save yet');
    cubit.setWeek(timerOff);
    await tester.pumpAndSettle();
    await tester.tap(save);
    await tester.pumpAndSettle();
    expect(hub.sdScheduleWrites, hasLength(1));
  });
}

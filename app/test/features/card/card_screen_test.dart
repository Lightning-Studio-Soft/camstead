import 'package:camstead/core/api/dto/camera_settings_dto.dart';
import 'package:camstead/core/api/dto/clip_export_dto.dart';
import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/media_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/demo_media.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/card/presentation/cubit/card_cubit.dart';
import 'package:camstead/features/card/presentation/screens/card_screen.dart';
import 'package:camstead/features/sd_card/presentation/cubit/sd_schedule_cubit.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// Tall enough for the whole page: its list builds lazily.
void phoneSized(WidgetTester tester) {
  tester.view
    ..physicalSize = const Size(1170, 7200)
    ..devicePixelRatio = 3;
  addTearDown(tester.view.reset);
}

/// The demo hub, counting what the page reads, and whose camera's
/// recording settings don't answer while [settingsFail].
class _CountingHub extends FakeHubRepository {
  _CountingHub() : super(clock: testClock, bundle: DiskBundle());
  int settingsReads = 0;
  int scheduleReads = 0;
  int cardReads = 0;
  bool settingsFail = false;

  @override
  Future<Result<CameraSettings>> cameraSettings(
    String id,
    String section,
  ) async {
    if (section == 'recording') settingsReads++;
    if (settingsFail && section == 'recording') {
      return const Err(AppFailure(FailureKind.cameraOffline));
    }
    return await super.cameraSettings(id, section);
  }

  @override
  Future<Result<SdSchedule>> sdSchedule(String cameraId) async {
    scheduleReads++;
    return await super.sdSchedule(cameraId);
  }

  @override
  Future<Result<CameraCard>> cameraCard(String cameraId) async {
    cardReads++;
    return await super.cameraCard(cameraId);
  }
}

/// Camera settings → SD card: one page for the camera's card. Its state
/// and space, what the camera records to it, its week, the overwrite
/// switch, and a format that needs both steps (the owner's only).
void main() {
  const living = DemoHub.livingId;

  Future<CardCubit> show(
    WidgetTester tester,
    FakeHubRepository hub, [
    String camera = living,
  ]) async {
    phoneSized(tester);
    await tester.pumpWidget(themedApp(CardPage(hub: hub, cameraId: camera)));
    await tester.pumpAndSettle();
    return tester.element(find.byType(CardView)).read<CardCubit>();
  }

  double top(WidgetTester tester, String key) =>
      tester.getTopLeft(find.byKey(Key(key))).dy;

  testWidgets('one page, in order: the card, recording, week, when full, '
      'format', (tester) async {
    final hub = _CountingHub();
    await show(tester, hub);
    final order = [
      'card.status',
      'card.recording',
      'card.week',
      'card.overwrite',
      'card.format',
    ];
    for (final k in order) {
      expect(find.byKey(Key(k)), findsOneWidget, reason: k);
    }
    for (var i = 1; i < order.length; i++) {
      expect(
        top(tester, order[i]),
        greaterThan(top(tester, order[i - 1])),
        reason: '${order[i]} under ${order[i - 1]}',
      );
    }
    // The camera's own recording settings, with their units.
    for (final f in [
      'recordingEnabled',
      'recordAlways',
      'preRecording',
      'postRecording',
    ]) {
      expect(find.byKey(Key('controls.$f')), findsOneWidget, reason: f);
    }
    expect(find.text('Record around the clock'), findsOneWidget);
    // When full is said once, under Storage (the card's own switch).
    expect(find.byKey(const Key('controls.overwrite')), findsNothing);
    expect(find.text('Overwrite when full'), findsOneWidget);
    // Its week, one row per trigger; nothing to save yet.
    expect(find.byKey(const Key('sdSchedule.timer')), findsOneWidget);
    expect(find.byKey(const Key('sdSchedule.save')), findsNothing);
    expect(find.byKey(const Key('card.missing')), findsNothing);
    // One read each, the card first.
    expect((hub.cardReads, hub.settingsReads, hub.scheduleReads), (1, 1, 1));
  });

  testWidgets('around the clock: saved at once, and the week read again', (
    tester,
  ) async {
    final hub = _CountingHub();
    await show(tester, hub);
    await tester.tap(find.byKey(const Key('controls.recordAlways')));
    await tester.pumpAndSettle();
    expect(hub.commands.last.$2, isA<SettingPatch>());
    expect(
      (hub.commands.last.$2 as SettingPatch).field,
      'recordAlways',
      reason: 'the camera recording section, field by field',
    );
    expect(find.text('Camera updated'), findsOneWidget);
    expect(hub.scheduleReads, 2, reason: 'the week holds around the clock');
  });

  testWidgets('a week edit waits for Save; Save reads the switches again', (
    tester,
  ) async {
    final hub = _CountingHub();
    await show(tester, hub);
    tester
        .element(find.byType(CardView))
        .read<SdScheduleCubit>()
        .setWeek(AlarmWeek.always(Trigger.timer));
    await tester.pumpAndSettle();
    final save = find.byKey(const Key('sdSchedule.save'));
    expect(save, findsOneWidget);
    await tester.tap(save);
    await tester.pumpAndSettle();
    expect(find.text('Card schedule saved'), findsOneWidget);
    expect(find.byKey(const Key('sdSchedule.save')), findsNothing);
    expect(hub.settingsReads, 2);
  });

  testWidgets('recording settings that failed to load: why, and Retry', (
    tester,
  ) async {
    final hub = _CountingHub()..settingsFail = true;
    await show(tester, hub);
    expect(find.byKey(const Key('card.recording.failed')), findsOneWidget);
    // Not "not on this camera": it failed.
    expect(find.byKey(const Key('card.missing')), findsNothing);
    // The rest of the page is there.
    expect(find.byKey(const Key('card.week')), findsOneWidget);
    hub.settingsFail = false;
    await tester.tap(
      find.descendant(
        of: find.byKey(const Key('card.recording.failed')),
        matching: find.text('Retry'),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('controls.recordAlways')), findsOneWidget);
  });

  Iterable<FormatRequest> formats(FakeHubRepository hub) =>
      hub.mediaWrites.map((w) => w.$2).whereType<FormatRequest>();

  /// Holds the second step's button for [held].
  Future<void> hold(WidgetTester tester, Duration held) async {
    final g = await tester.startGesture(
      tester.getCenter(find.byKey(const Key('card.format.hold'))),
    );
    await tester.pump(const Duration(milliseconds: 150));
    await tester.pump(held);
    await g.up();
    await tester.pumpAndSettle();
  }

  testWidgets('shows the state, the space and what it records', (tester) async {
    await show(tester, fakeHub());
    expect(find.text('Ready'), findsOneWidget);
    // 488095 MiB, 304570 free: GiB with one decimal.
    expect(find.text('179.2 of 476.7 GiB used'), findsOneWidget);
    expect(find.text('297.4 GiB free'), findsOneWidget);
    expect(find.byKey(const Key('card.space')), findsOneWidget);
    expect(find.text('HD and Standard'), findsOneWidget);
    expect(
      tester
          .widget<Switch>(
            find.descendant(
              of: find.byKey(const Key('card.overwrite')),
              matching: find.byType(Switch),
            ),
          )
          .value,
      isTrue,
    );
  });

  testWidgets('the overwrite switch is saved at once', (tester) async {
    final hub = fakeHub();
    final cubit = await show(tester, hub);
    await tester.tap(find.byKey(const Key('card.overwrite')));
    await tester.pumpAndSettle();
    expect(
      hub.mediaWrites.single.$2,
      const CardPatch(revision: 'demo-card', overwrite: false),
    );
    expect(cubit.state.card!.overwrite, isFalse);
    expect(find.text('Stops recording when full'), findsOneWidget);
  });

  testWidgets('a format needs both steps: the confirm, then a full hold', (
    tester,
  ) async {
    final hub = fakeHub();
    await show(tester, hub);
    await tester.ensureVisible(find.byKey(const Key('card.format')));
    await tester.pumpAndSettle();

    // Cancel at the first step: nothing.
    await tester.tap(find.byKey(const Key('card.format')));
    await tester.pumpAndSettle();
    expect(find.text('Format this card?'), findsOneWidget);
    expect(find.text('Every recording on it is erased.'), findsOneWidget);
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(formats(hub), isEmpty);

    // Continue, then a tap or a short hold: still nothing.
    await tester.tap(find.byKey(const Key('card.format')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('card.format.continue')));
    await tester.pumpAndSettle();
    expect(find.text('Erase all recordings?'), findsOneWidget);
    expect(find.text('Hold to format'), findsOneWidget);
    await tester.tap(find.byKey(const Key('card.format.hold')));
    await tester.pumpAndSettle();
    await hold(tester, const Duration(milliseconds: 500));
    expect(find.text('Erase all recordings?'), findsOneWidget);
    expect(formats(hub), isEmpty);

    // A full hold formats the card the owner saw, once.
    await hold(tester, const Duration(milliseconds: 1500));
    expect(find.text('Erase all recordings?'), findsNothing);
    expect(formats(hub).single, const FormatRequest(revision: 'demo-card'));
    expect(find.text('Card formatted'), findsOneWidget);
    expect(find.text('0.0 of 476.7 GiB used'), findsOneWidget);
  });

  testWidgets('cancel at the second step formats nothing', (tester) async {
    final hub = fakeHub();
    await show(tester, hub);
    await tester.ensureVisible(find.byKey(const Key('card.format')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('card.format')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('card.format.continue')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('card.format.cancel')));
    await tester.pumpAndSettle();
    expect(formats(hub), isEmpty);
    expect(find.text('Ready'), findsOneWidget);
  });

  testWidgets("an admin changes the settings; formatting is the owner's", (
    tester,
  ) async {
    final hub = fakeHub(role: HubRole.admin);
    await show(tester, hub);
    expect(find.byKey(const Key('card.format')), findsNothing);
    expect(find.text('Only the owner formats the card'), findsOneWidget);
    await tester.tap(find.byKey(const Key('card.overwrite')));
    await tester.pumpAndSettle();
    expect(hub.mediaWrites.single.$2, isA<CardPatch>());
  });

  testWidgets('a new card: Format comes first, as the main action', (
    tester,
  ) async {
    final hub = fakeHub()..putCard(living, demoCardUnformatted);
    await show(tester, hub);
    expect(find.text('Needs formatting'), findsOneWidget);
    final format = find.byKey(const Key('card.format'));
    expect(
      tester.getTopLeft(format).dy,
      lessThan(tester.getTopLeft(find.byKey(const Key('card.overwrite'))).dy),
    );
    expect(tester.widget<CsButton>(format).variant, CsButtonVariant.primary);
    // It can't record yet: no recording settings or week, nor read.
    expect(find.byKey(const Key('card.recording')), findsNothing);
    expect(find.byKey(const Key('card.week')), findsNothing);
  });

  testWidgets('a new card, formatted: its recording settings come', (
    tester,
  ) async {
    final hub = _CountingHub()..putCard(living, demoCardUnformatted);
    await show(tester, hub);
    expect((hub.settingsReads, hub.scheduleReads), (0, 0));
    await tester.tap(find.byKey(const Key('card.format')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('card.format.continue')));
    await tester.pumpAndSettle();
    await hold(tester, const Duration(milliseconds: 1500));
    expect(find.text('Ready'), findsOneWidget);
    expect((hub.settingsReads, hub.scheduleReads), (1, 1));
    expect(find.byKey(const Key('card.recording')), findsOneWidget);
    expect(find.byKey(const Key('card.week')), findsOneWidget);
  });

  testWidgets('no card: what it is, nothing to change or format', (
    tester,
  ) async {
    final hub = _CountingHub()
      ..putCard(
        living,
        const CameraCard(revision: 'none', state: CardState.none),
      );
    await show(tester, hub);
    expect(find.text('No card'), findsOneWidget);
    expect(find.text('Put a card in to record on the camera'), findsOneWidget);
    expect(find.byKey(const Key('card.format')), findsNothing);
    expect(find.byKey(const Key('card.overwrite')), findsNothing);
    expect(find.byKey(const Key('card.space')), findsNothing);
    expect(find.byKey(const Key('card.recording')), findsNothing);
    expect((hub.settingsReads, hub.scheduleReads), (0, 0));
  });

  testWidgets('a camera without a card slot says so', (tester) async {
    final hub = _CountingHub();
    await show(tester, hub, DemoHub.doorId);
    expect(find.byKey(const Key('card.unsupported')), findsOneWidget);
    // Its week said it has no card: its recording settings aren't read.
    expect(hub.settingsReads, 0);
  });
}

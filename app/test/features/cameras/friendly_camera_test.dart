import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_summary_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/camera_settings_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_offline_sheet.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_tile.dart';
import 'package:camstead/features/cameras/presentation/widgets/room_chips.dart';
import 'package:camstead/features/cloud_ai/data/fake_ai_cloud.dart';
import 'package:camstead/features/cloud_ai/presentation/cubit/cloud_ai_cubit.dart';
import 'package:camstead/features/events/presentation/cubit/event_detail_cubit.dart';
import 'package:camstead/features/events/presentation/screens/event_detail_screen.dart';
import 'package:camstead/features/events/presentation/widgets/event_tile.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

Future<void> frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

/// The friendlier camera pages (2026-12-04): Camera settings'
/// top and values, the offline sheet, room chips, events as sentences.
void main() {
  late FakeHubRepository hub;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
    hub = fakeHub();
  });
  tearDown(GetIt.I.reset);

  Camera camera(String id) =>
      DemoHub.cameras(testNow).firstWhere((c) => c.id == id);

  Future<void> settings(WidgetTester tester, Size size) async {
    tester.view
      ..physicalSize = size
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final living = camera(DemoHub.livingId);
    await tester.pumpWidget(
      themedApp(
        MultiBlocProvider(
          providers: [
            BlocProvider(
              create: (_) {
                final c = CameraSettingsCubit(hub, living.id, initial: living);
                unawaited(c.load().then((_) => c.loadPicture()));
                return c;
              },
            ),
            BlocProvider(
              create: (_) {
                final summary = CameraSummaryCubit(hub);
                unawaited(summary.load(living));
                return summary;
              },
            ),
          ],
          child: const CameraSettingsView(),
        ),
      ),
    );
    await frames(tester, 20);
  }

  testWidgets('Camera settings opens on the camera, with values', (
    tester,
  ) async {
    await settings(tester, const Size(390, 3000));
    expect(find.byKey(const Key('cameraSettings.hero')), findsOneWidget);
    String text(String key) => tester.widget<Text>(find.byKey(Key(key))).data!;
    expect(text('cameraSettings.heroName'), 'Living Room');
    expect(text('cameraSettings.heroRoom'), 'Indoors');
    // Rows say how they're set (finding 17).
    expect(
      find.descendant(
        of: find.byKey(const Key('cameraSettings.hubRecording')),
        matching: find.text('24/7'),
      ),
      findsOneWidget,
    );
    expect(
      find.descendant(
        of: find.byKey(const Key('cameraSettings.siren')),
        matching: find.text('Off'),
      ),
      findsOneWidget,
    );
    expect(find.byKey(const Key('cameraSettings.wide')), findsNothing);
  });

  testWidgets('a wide window gets two columns', (tester) async {
    await settings(tester, const Size(1280, 2400));
    expect(find.byKey(const Key('cameraSettings.wide')), findsOneWidget);
    final hero = tester.getRect(find.byKey(const Key('cameraSettings.hero')));
    final recording = tester.getRect(
      find.byKey(const Key('cameraSettings.hubRecording')),
    );
    // Recording sits beside the camera, not under it.
    expect(recording.left, greaterThan(hero.right));
    expect(recording.top, lessThan(hero.bottom));
  });

  testWidgets("an offline camera's sheet checks it again", (tester) async {
    final garage = DemoHub.cameras(testNow)
        .firstWhere((c) => c.status == CameraStatus.offline);
    Camera? back;
    await tester.pumpWidget(
      themedApp(
        Builder(
          builder: (context) => TextButton(
            onPressed: () async => back = await showCameraOfflineSheet(
              context,
              hub: hub,
              camera: garage,
            ),
            child: const Text('open'),
          ),
        ),
      ),
    );
    await tester.tap(find.text('open'));
    await frames(tester);
    expect(find.text('Camera offline'), findsOneWidget);
    expect(find.text("The hub can't reach it"), findsOneWidget);
    await tester.tap(find.byKey(const Key('offline.check')));
    await frames(tester, 20);
    // The demo's garage stays off.
    expect(find.byKey(const Key('offline.still')), findsOneWidget);
    expect(back, isNull);
  });

  testWidgets('a room chip names the camera', (tester) async {
    final name = TextEditingController();
    addTearDown(name.dispose);
    await tester.pumpWidget(
      themedApp(
        Material(
          child: Column(
            children: [
              TextField(controller: name),
              RoomChips(controller: name),
            ],
          ),
        ),
      ),
    );
    await tester.tap(find.byKey(const Key('add.room.backyard')));
    await tester.pump();
    expect(name.text, 'Backyard');
    await tester.tap(find.byKey(const Key('add.room.baby')));
    await tester.pump();
    expect(name.text, "Baby's room");
  });

  testWidgets('tile names take two lines at large text', (tester) async {
    late int one;
    late int two;
    await tester.pumpWidget(
      themedApp(
        Builder(
          builder: (context) {
            one = nameLines(context);
            return MediaQuery(
              data: MediaQuery.of(context)
                  .copyWith(textScaler: const TextScaler.linear(2)),
              child: Builder(
                builder: (context) {
                  two = nameLines(context);
                  return const SizedBox();
                },
              ),
            );
          },
        ),
      ),
    );
    expect(one, 1);
    expect(two, 2);
  });

  testWidgets('an event reads as a sentence; its caption is the line under', (
    tester,
  ) async {
    final event = DemoHub.events(testNow)
        .firstWhere((e) => e.kind == Detection.person && !e.ongoing);
    await tester.pumpWidget(
      themedApp(
        EventTile(
          hub: hub,
          event: event,
          cameraName: 'Front Door',
          caption: 'A courier leaves a box.',
          onTap: () {},
        ),
      ),
    );
    await frames(tester, 3);
    expect(find.text('Front Door saw someone'), findsOneWidget);
    expect(find.text('A courier leaves a box.'), findsOneWidget);
  });

  testWidgets('an ongoing event says "now" once, in its chip', (tester) async {
    final event = HubEvent(
      id: 'live1',
      cameraId: DemoHub.livingId,
      kind: Detection.pet,
      startedAt: testNow.subtract(const Duration(seconds: 20)),
      hasSnapshot: false,
    );
    expect(event.ongoing, isTrue);
    await tester.pumpWidget(
      themedApp(
        EventTile(hub: hub, event: event, cameraName: 'Backyard', onTap: () {}),
      ),
    );
    await frames(tester, 3);
    expect(find.text('Backyard sees a pet'), findsOneWidget);
    expect(find.text('Now'), findsOneWidget);
    final texts = tester
        .widgetList<Text>(find.byType(Text))
        .map((t) => t.data ?? '')
        .where((s) => RegExp(r'\bnow\b', caseSensitive: false).hasMatch(s));
    expect(texts, ['Now']);
  });

  for (final (layout, width) in [
    (GridLayout.grid, 130.0),
    (GridLayout.large, 240.0),
  ]) {
    testWidgets('at 2x text, $layout tile badges stay above the name', (
      tester,
    ) async {
      final camera = DemoHub.cameras(testNow)
          .firstWhere((c) => c.id == DemoHub.livingId)
          .copyWith(
            status: CameraStatus.online,
            activity: const {
              Detection.person: true,
              Detection.pet: true,
              Detection.vehicle: true,
              Detection.motion: true,
            },
          );
      await tester.pumpWidget(
        themedApp(
          Builder(
            builder: (context) => MediaQuery(
              data: MediaQuery.of(context)
                  .copyWith(textScaler: const TextScaler.linear(2)),
              child: Center(
                child: SizedBox(
                  width: width,
                  child: CameraTile(
                    camera: camera,
                    bytes: null,
                    snapshotAt: testNow,
                    layout: layout,
                    overlays: const TileOverlays(),
                    now: testNow,
                  ),
                ),
              ),
            ),
          ),
        ),
      );
      await frames(tester, 3);
      expect(tester.takeException(), isNull);
      final badges = tester.getRect(find.byKey(const Key('camera.badges')));
      final name = tester.getRect(find.byKey(const Key('camera.name')));
      final tile = tester.getRect(find.byType(CameraTile));
      expect(
        name.top,
        greaterThanOrEqualTo(badges.bottom),
        reason: 'name $name overlaps badges $badges',
      );
      expect(name.bottom, lessThanOrEqualTo(tile.bottom));
    });
  }

  testWidgets("the event page shows Cloud AI's caption", (tester) async {
    tester.view
      ..physicalSize = const Size(390, 1600)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final event = DemoHub.events(testNow).first;
    final cloud = FakeAiCloud()
      ..seed(hub.hubId, captions: {event.id: 'A cat crosses the yard.'});
    await tester.pumpWidget(
      themedApp(
        MultiBlocProvider(
          providers: [
            BlocProvider(
              create: (_) =>
                  EventDetailCubit(hub: hub, thumbs: GetIt.I(), event: event),
            ),
            BlocProvider(
              create: (_) {
                final ai = CloudAiCubit(
                  hubId: hub.hubId,
                  cloud: cloud,
                  clock: testClock,
                );
                unawaited(ai.load());
                return ai;
              },
            ),
          ],
          child: EventDetailView(hub: hub, heroScope: 'test'),
        ),
      ),
    );
    await frames(tester, 10);
    expect(find.text('A cat crosses the yard.'), findsOneWidget);
    expect(find.byKey(const Key('event.title')), findsOneWidget);
  });
}

import 'dart:typed_data';

import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_detection.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/detection/presentation/cubit/detection_cubit.dart';
import 'package:camstead/features/detection/presentation/cubit/privacy_masks_cubit.dart';
import 'package:camstead/features/detection/presentation/screens/detection_screen.dart';
import 'package:camstead/features/detection/presentation/screens/privacy_masks_screen.dart';
import 'package:camstead/features/detection/presentation/screens/zone_editor_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

void phoneSized(WidgetTester tester) {
  tester.view
    ..physicalSize = const Size(1170, 2832)
    ..devicePixelRatio = 3;
  addTearDown(tester.view.reset);
}

/// The camera's picture as it is now: the bare yard until a save, then the
/// yard with the mask the camera drew (another picture, so a test can tell).
class _CameraPictureHub extends FakeHubRepository {
  _CameraPictureHub() : super(clock: testClock, bundle: DiskBundle());
  static final Uint8List before = assetBytes('assets/demo/yard.png');
  static final Uint8List after = assetBytes('assets/demo/yard_person.png');
  int snapshots = 0;

  @override
  Future<Result<Uint8List>> snapshot(
    String cameraId, {
    String stream = 'sub',
  }) async {
    snapshots++;
    return Ok(maskWrites.isEmpty ? before : after);
  }
}

void main() {
  testWidgets('the owner switches a kind; the camera answers', (tester) async {
    phoneSized(tester);
    final hub = fakeHub();
    final cubit = DetectionCubit(hub, DemoHub.livingId);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(BlocProvider.value(value: cubit, child: const DetectionView())),
    );
    await tester.pump();
    expect(find.byKey(const Key('detection.motion.always')), findsOneWidget);
    expect(find.byKey(const Key('detection.ownerOnly')), findsNothing);
    // Pets are on in the demo: switching them off hides their details.
    expect(find.byKey(const Key('detection.pet.zone')), findsOneWidget);
    final pet = find.byKey(const Key('detection.pet.enabled'));
    await tester.ensureVisible(pet);
    await tester.pumpAndSettle();
    await tester.tap(pet);
    await tester.pumpAndSettle();
    expect(hub.detectionWrites.single.$2.enabled, isFalse);
    expect(cubit.state.settings!.type(Detection.pet)!.enabled, isFalse);
    expect(find.byKey(const Key('detection.pet.zone')), findsNothing);
  });

  testWidgets('an admin sees the settings, changes nothing', (tester) async {
    phoneSized(tester);
    final hub = fakeHub(role: HubRole.admin);
    final cubit = DetectionCubit(hub, DemoHub.livingId);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(BlocProvider.value(value: cubit, child: const DetectionView())),
    );
    await tester.pump();
    expect(find.byKey(const Key('detection.ownerOnly')), findsOneWidget);
    await tester.pumpAndSettle();
    // A switch that can't change: the tap reaches nothing that answers.
    await tester.tap(
      find.byKey(const Key('detection.person.enabled')),
      warnIfMissed: false,
    );
    await tester.pumpAndSettle();
    expect(hub.detectionWrites, isEmpty);
    final slider = tester.widget<Slider>(
      find.descendant(
        of: find.byKey(const Key('detection.person.sensitivity')),
        matching: find.byType(Slider),
      ),
    );
    expect(slider.onChanged, isNull);
  });

  testWidgets('a camera without detection settings says so', (tester) async {
    phoneSized(tester);
    final cubit = DetectionCubit(fakeHub(), DemoHub.doorId);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(BlocProvider.value(value: cubit, child: const DetectionView())),
    );
    await tester.pump();
    expect(find.byKey(const Key('detection.unsupported')), findsOneWidget);
  });

  testWidgets('painting a zone and saving hands the cells back', (
    tester,
  ) async {
    phoneSized(tester);
    final empty = DetectionZone.filled(demoZoneCols, demoZoneRows, on: false);
    String? result;
    final router = GoRouter(
      routes: [
        GoRoute(
          path: '/',
          builder: (context, _) => Scaffold(
            body: TextButton(
              key: const Key('open'),
              onPressed: () async => result = await context.push<String>(
                '/zone',
                extra: ZoneEditorArgs(
                  kind: Detection.person,
                  zone: empty,
                  aspect: 896 / 512,
                  editable: true,
                ),
              ),
              child: const Text('open'),
            ),
          ),
        ),
        GoRoute(
          path: '/zone',
          builder: (_, state) =>
              ZoneEditorScreen(args: state.extra! as ZoneEditorArgs),
        ),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(themedRouterApp(router));
    await tester.tap(find.byKey(const Key('open')));
    await tester.pumpAndSettle();
    final canvas = find.byKey(const Key('zone.canvas'));
    final box = tester.getRect(canvas);
    // A stroke across the middle of the picture.
    await tester.dragFrom(
      box.centerLeft + const Offset(10, 0),
      Offset(box.width - 20, 0),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('zone.save')));
    await tester.pumpAndSettle();
    final zone = empty.withCells(result!);
    expect(zone.on(demoZoneCols ~/ 2, demoZoneRows ~/ 2), isTrue);
    expect(zone.on(demoZoneCols ~/ 2, 0), isFalse);
    expect(zone.count, greaterThan(demoZoneCols));

    // All, then back: leaving with changes asks first.
    await tester.tap(find.byKey(const Key('open')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('zone.all')));
    await tester.pump();
    await tester.pageBack();
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('zone.discard')), findsOneWidget);
    await tester.tap(find.byKey(const Key('zone.discard')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('zone.canvas')), findsNothing);
  });

  testWidgets('a mask is added, dragged and saved', (tester) async {
    phoneSized(tester);
    final hub = fakeHub();
    final cubit = PrivacyMasksCubit(hub, DemoHub.yardId);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(value: cubit, child: const PrivacyMasksView()),
      ),
    );
    await tester.pump();
    expect(find.byKey(const Key('masks.area.0')), findsNothing);
    await tester.tap(find.byKey(const Key('masks.add')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('masks.area.0')), findsOneWidget);
    final picture = tester.getRect(find.byKey(const Key('masks.canvas')));
    final before = tester.getRect(find.byKey(const Key('masks.area.0')));
    await tester.drag(
      find.byKey(const Key('masks.area.0')),
      Offset(-picture.width * 0.2, 0),
    );
    await tester.pumpAndSettle();
    final after = tester.getRect(find.byKey(const Key('masks.area.0')));
    expect(after.left, lessThan(before.left - picture.width * 0.1));
    expect(after.width, closeTo(before.width, 1));
    // A corner resizes.
    await tester.dragFrom(after.bottomRight, const Offset(30, 30));
    await tester.pumpAndSettle();
    final resized = tester.getRect(find.byKey(const Key('masks.area.0')));
    expect(resized.width, greaterThan(after.width + 10));
    expect(resized.topLeft, after.topLeft);
    await tester.tap(find.byKey(const Key('masks.save')));
    await tester.pumpAndSettle();
    final saved = hub.maskWrites.single.$2;
    expect(saved.enabled, isTrue);
    expect(saved.areas.single.x, closeTo(0.15, 0.03));
    expect(cubit.state.dirty, isFalse);
  });

  testWidgets("after a save, and after a removal, the camera's own picture", (
    tester,
  ) async {
    phoneSized(tester);
    final hub = _CameraPictureHub();
    final cubit = PrivacyMasksCubit(
      hub,
      DemoHub.yardId,
      pictureAfterSave: const [Duration(seconds: 1), Duration(seconds: 2)],
    );
    addTearDown(cubit.close);
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(value: cubit, child: const PrivacyMasksView()),
      ),
    );
    await cubit.load();
    await tester.pump();
    Uint8List shown() =>
        (tester
                    .widget<Image>(
                      find.descendant(
                        of: find.byKey(const Key('masks.picture')),
                        matching: find.byType(Image),
                      ),
                    )
                    .image
                as MemoryImage)
            .bytes;
    final updating = find.byKey(const Key('masks.updating'));
    expect(hub.snapshots, 1);
    expect(shown(), _CameraPictureHub.before);
    expect(updating, findsNothing);

    // Saved: the old picture stays, marked, until the camera's new one.
    await tester.tap(find.byKey(const Key('masks.add')));
    await tester.pump();
    await tester.tap(find.byKey(const Key('masks.save')));
    await tester.pump();
    expect(hub.maskWrites, hasLength(1));
    expect(shown(), _CameraPictureHub.before);
    expect(updating, findsOneWidget);
    expect(
      find.bySemanticsLabel('Updating the picture'),
      findsOneWidget,
      reason: 'screen readers hear it',
    );
    await tester.pump(const Duration(seconds: 1));
    expect(hub.snapshots, 2);
    expect(shown(), _CameraPictureHub.after);
    // Once more for a slow camera, then done.
    await tester.pump(const Duration(seconds: 2));
    expect(hub.snapshots, 3);
    await tester.pump();
    expect(updating, findsNothing);

    // Removed and saved: taken again too.
    await tester.tap(find.byKey(const Key('masks.area.0')));
    await tester.pump();
    await tester.tap(find.byKey(const Key('masks.remove')));
    await tester.pump();
    await tester.tap(find.byKey(const Key('masks.save')));
    await tester.pump();
    expect(hub.maskWrites.last.$2.areas, isEmpty);
    expect(updating, findsOneWidget);
    await tester.pump(const Duration(seconds: 3));
    expect(hub.snapshots, 5);
    await tester.pumpAndSettle();
    expect(updating, findsNothing);
  });

  testWidgets('leaving while the picture is taken again: nothing after', (
    tester,
  ) async {
    phoneSized(tester);
    final hub = _CameraPictureHub();
    final cubit = PrivacyMasksCubit(
      hub,
      DemoHub.yardId,
      pictureAfterSave: const [Duration(seconds: 1)],
    );
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(value: cubit, child: const PrivacyMasksView()),
      ),
    );
    await cubit.load();
    await tester.pump();
    await tester.tap(find.byKey(const Key('masks.add')));
    await tester.pump();
    await tester.tap(find.byKey(const Key('masks.save')));
    await tester.pump();
    await cubit.close();
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 2));
    expect(hub.snapshots, 1, reason: 'no picture for a closed page');
  });

  // ADR 0112: an older hub has no hub-zones route (404); both pages say to
  // update it rather than "not found".
  testWidgets('an older hub: both zone pages ask for an update', (
    tester,
  ) async {
    phoneSized(tester);
    final hub = fakeHub()..hubZonesRoute = false;
    final motion = DetectionCubit(hub, DemoHub.livingId, onHub: true);
    final masks = PrivacyMasksCubit(hub, DemoHub.livingId, onHub: true);
    addTearDown(motion.close);
    addTearDown(masks.close);
    await motion.load();
    await masks.load();
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(value: motion, child: const DetectionView()),
      ),
    );
    await tester.pump();
    expect(find.byKey(const Key('detection.hubUpdate')), findsOneWidget);
    expect(find.text('Update your hub'), findsOneWidget);
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(value: masks, child: const PrivacyMasksView()),
      ),
    );
    await tester.pump();
    expect(find.byKey(const Key('masks.hubUpdate')), findsOneWidget);
  });
}

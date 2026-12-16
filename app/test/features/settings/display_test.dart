import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/camera_settings_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/settings/presentation/cubit/camera_controls_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/camera_controls_screen.dart';
import 'package:camstead/features/settings/presentation/widgets/display_groups.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// The E1 Pro's picture and video settings (the contract's fixture).
CameraSettings displayFixture() => CameraSettings.fromJson(
  asJson(
    jsonDecode(
      File('../contracts/fixtures/media/camera_settings_display.json')
          .readAsStringSync(),
    ),
  ),
);

/// The demo hub with the fixture's `display` section. A new HD resolution
/// brings that resolution's frame rate and bit rate, as the camera does.
class DisplayHub extends FakeHubRepository {
  DisplayHub() : super(clock: testClock, bundle: DiskBundle());
  CameraSettings display = displayFixture();
  final patches = <SettingPatch>[];

  @override
  Future<Result<CameraSettings>> cameraSettings(
    String id,
    String section,
  ) async => section == 'display'
      ? Ok(display)
      : await super.cameraSettings(id, section);

  @override
  Future<Result<CameraSettings>> setCameraSetting(
    String id,
    String section,
    SettingPatch patch,
  ) async {
    patches.add(patch);
    final field = display.fields.firstWhere((f) => f.id == patch.field);
    if (!field.accepts(patch.value) || field.value != patch.expected) {
      return const Err(
        AppFailure(FailureKind.invalidRequest, code: 'setting_changed'),
      );
    }
    final resized = patch.field == 'hdResolution';
    display = CameraSettings(
      section: 'display',
      fields: [
        for (final f in display.fields)
          if (f.id == patch.field)
            f.withValue(patch.value)
          else if (resized && f.id == 'hdFps')
            f.withValue(16)
          else if (resized && f.id == 'hdBitrate')
            f.withValue(2048)
          else
            f,
      ],
    );
    return Ok(display);
  }
}

void main() {
  test('every display field has its group, in the page order', () {
    final groups = displayGroups(displayFixture().fields);
    expect(groups.map((g) => g.$1), DisplayGroup.values);
    String ids(DisplayGroup g) =>
        groups.firstWhere((x) => x.$1 == g).$2.map((f) => f.id).join(' ');
    expect(ids(DisplayGroup.hd), 'hdResolution hdFps hdBitrate hdKeyframe');
    expect(ids(DisplayGroup.sd), 'sdResolution sdFps sdBitrate sdKeyframe');
    expect(
      ids(DisplayGroup.picture),
      'brightness contrast saturation sharpness',
    );
    expect(ids(DisplayGroup.image).split(' ').first, 'dayNight');
    expect(ids(DisplayGroup.image).split(' ').last, 'constantFrameRate');
    expect(
      ids(DisplayGroup.overlay),
      'showName overlayName namePosition showTime timePosition watermark',
    );
    // HDR is the image processor's, not the HD stream's.
    expect(displayGroupOf('hdr'), DisplayGroup.image);
    expect(displayGroupOf('hue'), DisplayGroup.picture);
  });

  Future<CameraControlsCubit> show(
    WidgetTester tester,
    FakeHubRepository hub, {
    String section = 'display',
  }) async {
    tester.view
      ..physicalSize = const Size(1170, 9000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final cubit = CameraControlsCubit(hub, DemoHub.livingId, section);
    addTearDown(cubit.close);
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(
          value: cubit,
          child: CameraControlsView(section: section),
        ),
      ),
    );
    await cubit.load();
    await tester.pumpAndSettle();
    return cubit;
  }

  testWidgets('grouped under headers; resolutions and keyframes read well', (
    tester,
  ) async {
    await show(tester, DisplayHub());
    final headers = [
      for (final g in DisplayGroup.values)
        find.byKey(Key('display.group.${g.name}')),
    ];
    for (final h in headers) {
      expect(h, findsOneWidget);
    }
    final ys = [for (final h in headers) tester.getTopLeft(h).dy];
    expect(ys, [...ys]..sort());
    // Each field under its own header.
    double y(String id) =>
        tester.getTopLeft(find.byKey(Key('controls.$id'))).dy;
    expect(y('hdKeyframe'), lessThan(ys[1]));
    expect(y('sdFps'), inExclusiveRange(ys[1], ys[2]));
    expect(y('brightness'), inExclusiveRange(ys[2], ys[3]));
    expect(y('watermark'), greaterThan(ys[4]));
    expect(find.text('HD stream'), findsOneWidget);
    expect(find.text('2880 × 1616'), findsOneWidget);
    expect(find.text('896 × 512'), findsOneWidget);
    expect(find.text('2 seconds'), findsOneWidget);
    expect(find.text('Standard keyframes'), findsOneWidget);
    expect(find.text('Steady frame rate'), findsOneWidget);
    expect(find.text('Setting'), findsNothing);
  });

  testWidgets('a new resolution asks first; Cancel sends nothing', (
    tester,
  ) async {
    final hub = DisplayHub();
    await show(tester, hub);
    await tester.tap(find.byKey(const Key('controls.hdResolution')));
    await tester.pumpAndSettle();
    expect(find.text('2560 × 1440'), findsOneWidget);
    await tester.tap(find.byKey(const Key('controls.option.2560*1440')));
    await tester.pumpAndSettle();
    expect(find.text('Change resolution?'), findsOneWidget);
    expect(find.text('Live video and recordings restart.'), findsOneWidget);
    expect(hub.patches, isEmpty);
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(hub.patches, isEmpty);
    expect(find.text('2880 × 1616'), findsOneWidget);
  });

  testWidgets('after Change, the page shows what the hub read back', (
    tester,
  ) async {
    final hub = DisplayHub();
    final cubit = await show(tester, hub);
    expect(find.text('20 fps'), findsOneWidget);
    await tester.tap(find.byKey(const Key('controls.hdResolution')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('controls.option.2560*1440')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('display.resolution.confirm')));
    await tester.pumpAndSettle();
    expect(hub.patches.single.toJson(), {
      'field': 'hdResolution',
      'value': '2560*1440',
      'expected': '2880*1616',
    });
    // The new resolution's own frame rate and bit rate.
    expect(find.text('2560 × 1440'), findsOneWidget);
    expect(find.text('16 fps'), findsOneWidget);
    expect(find.text('2048 kbps'), findsOneWidget);
    expect(cubit.state.failure, isNull);
  });

  testWidgets('the same resolution, or another field, asks nothing', (
    tester,
  ) async {
    final hub = DisplayHub();
    await show(tester, hub);
    await tester.tap(find.byKey(const Key('controls.hdFps')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('controls.option.15')));
    await tester.pumpAndSettle();
    expect(find.text('Change resolution?'), findsNothing);
    expect(hub.patches.single.field, 'hdFps');
  });

  testWidgets('other sections stay one group, without headers', (tester) async {
    await show(tester, fakeHub(), section: 'lights');
    expect(find.byKey(const Key('display.group.hd')), findsNothing);
    expect(find.byKey(const Key('controls.statusLight')), findsOneWidget);
  });
}

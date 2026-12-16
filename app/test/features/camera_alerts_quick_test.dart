import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/features/alerts/presentation/cubit/alerts_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../helpers/fakes.dart';
import 'alerts_test.dart' show NotifyHub, cubitOf, living, yard;

/// A camera's alerts on or off in one go, for the camera page's sheet.
void main() {
  late NotifyHub hub;
  late AlertsCubit cubit;

  setUp(() async {
    hub = NotifyHub();
    cubit = cubitOf(hub);
  });
  tearDown(() => cubit.close());

  Camera camera(String id) =>
      DemoHub.cameras(testNow).firstWhere((c) => c.id == id);

  test('nothing is known before the hub answers', () async {
    expect(cubit.state.known, isFalse);
    await cubit.load(pictures: false);
    expect(cubit.state.known, isTrue);
  });

  test('a hub that does not answer leaves it unknown', () async {
    final failing = cubitOf(_Silent());
    await failing.load(pictures: false);
    expect(failing.state.loading, isFalse);
    expect(failing.state.known, isFalse);
    await failing.close();
  });

  test('the tile reads without fetching pictures', () async {
    await cubit.load(pictures: false);
    expect(cubit.state.pictures, isEmpty);
    await cubit.load();
    expect(cubit.state.pictures, isNotEmpty);
  });

  test('off turns every kind off in both modes and keeps the snooze', () async {
    await cubit.load(pictures: false);
    await cubit.snooze(living, SnoozeFor.hour);
    await cubit.setCamera(living, on: false);
    final mine = cubit.state.of(cubit.state.camera(living)!);
    expect(mine.anyOn, isFalse);
    expect(mine.kinds, isNotEmpty);
    expect(mine.snoozedUntil, isNotNull);
    // Only this camera is sent.
    expect(hub.saved.last.cameras!.keys, [living]);
  });

  test("on brings the hub's own defaults, and other cameras stay", () async {
    await cubit.load(pictures: false);
    final others = cubit.state.of(cubit.state.camera(yard)!);
    await cubit.setCamera(living, on: false);
    await cubit.setCamera(living, on: true);
    final cam = cubit.state.camera(living)!;
    final mine = cubit.state.of(cam);
    expect(mine.anyOn, isTrue);
    expect(
      mine.on(HubMode.away),
      AlertKinds.defaults(mine.kinds).on(HubMode.away),
    );
    expect(cubit.state.of(cubit.state.camera(yard)!), others);
  });

  test('a refusal puts back what the hub really has', () async {
    await cubit.load(pictures: false);
    final before = cubit.state.of(cubit.state.camera(living)!).anyOn;
    hub.refuse = const AppFailure(FailureKind.offline);
    await cubit.setCamera(living, on: !before);
    expect(cubit.state.of(cubit.state.camera(living)!).anyOn, before);
    expect(cubit.state.effect, AlertsEffect.failed);
  });

  test('on a hub that only has lists: off mutes the camera', () {
    final c = camera(living);
    const old = NotificationSettings();
    final off = old.withCamera(c, on: false);
    expect(off.mutedCameras, [living]);
    expect(off.alertsFor(c).anyOn, isFalse);
    final on = off.withCamera(c, on: true);
    expect(on.mutedCameras, isEmpty);
    expect(on.alertsFor(c).anyOn, isTrue);
  });
}

/// A hub whose notification settings never come.
class _Silent extends NotifyHub {
  @override
  Future<Result<NotificationSettings>> notificationSettings() async =>
      const Err(AppFailure(FailureKind.offline));
}

import 'dart:async';

import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/alerts/kept_alerts.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart' hide CloudStatus;
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/alerts/presentation/cubit/alerts_cubit.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_module.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/camera_cloud_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_recording_cubit.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fakes.dart';
import 'alerts_test.dart' show NotifyHub, living, yard;
import 'cloud_recording/bundle_and_link_test.dart' show covers, storage;

/// The hub asks the cloud again as slowly as the test says.
class _SlowRefresh extends FakeHubRepository {
  _SlowRefresh() : super(clock: testClock, bundle: DiskBundle());
  final holds = <Completer<void>>[];
  @override
  Future<Result<CloudRecording>> refreshCloudRecording() async {
    final h = Completer<void>();
    holds.add(h);
    await h.future;
    return await super.refreshCloudRecording();
  }
}

/// Every snooze fails, when the test says.
class _SnoozeFails extends NotifyHub {
  Completer<void>? holdSnooze;
  @override
  Future<Result<NotificationSettings>> snoozeAlerts(
    String id, {
    required int minutes,
  }) async {
    await holdSnooze?.future;
    return const Err(AppFailure(FailureKind.offline));
  }
}

/// Answers that come late, under the camera page's quick settings: an old one
/// never replaces what was chosen or read after it.
void main() {
  late LocalPrefs prefs;
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
  });
  AlertsCubit cubit(NotifyHub hub) => AlertsCubit(
    hub,
    timeZone: const LocalTimeZone('Europe/Paris'),
    clock: testClock,
    kept: KeptAlerts(prefs),
  );
  Camera cam(String id) =>
      DemoHub.cameras(testNow).firstWhere((c) => c.id == id);

  test(
    'cloud recording put back elsewhere stays, whatever the hub says late',
    () async {
      final demo = DemoRecording(testClock);
      demo.cloud
        ..bundle = storage
        ..covered = [covers(DemoHub.yardId)];
      final hub = _SlowRefresh();
      final c = CameraCloudCubit(
        hub: hub,
        cloud: demo.cloud,
        cameraId: DemoHub.yardId,
        checksHub: false,
      );
      await c.load(cam(DemoHub.yardId));
      unawaited(c.cover(on: false));
      await pumpEventQueue();
      expect(c.state.status, CloudStatus.leftOut);
      // The other page (or a second tap) puts it back; the page reads again.
      await demo.cloud.setCovered(DemoHub.hubId, DemoHub.yardId, off: false);
      await c.load(cam(DemoHub.yardId));
      hub.holds.first.complete();
      await pumpEventQueue();
      expect(c.state.status, CloudStatus.included);
      await c.close();
    },
  );

  test(
    'two taps on the cloud switch: the second one shows throughout',
    () async {
      final demo = DemoRecording(testClock);
      demo.cloud
        ..bundle = storage
        ..covered = [covers(DemoHub.yardId)];
      final hub = _SlowRefresh();
      final c = CameraCloudCubit(
        hub: hub,
        cloud: demo.cloud,
        cameraId: DemoHub.yardId,
        checksHub: false,
      );
      await c.load(cam(DemoHub.yardId));
      unawaited(c.cover(on: false));
      await pumpEventQueue();
      unawaited(c.cover(on: true));
      await pumpEventQueue();
      expect(c.state.status, CloudStatus.included);
      hub.holds.first.complete();
      await pumpEventQueue();
      final between = c.state.status;
      hub.holds.last.complete();
      await pumpEventQueue();
      expect(between, CloudStatus.included);
      await c.close();
    },
  );

  test('a snooze that fails leaves the choices made meanwhile', () async {
    final hub = _SnoozeFails()..holdSnooze = Completer<void>();
    final c = cubit(hub);
    await c.load(pictures: false);
    final sn = c.snooze(living, SnoozeFor.hour);
    await pumpEventQueue();
    final hold = hub.hold = Completer<void>();
    final a = c.setCamera(living, on: false);
    await pumpEventQueue();
    final b = c.setKind(yard, Detection.person, HubMode.home, on: true);
    await pumpEventQueue();
    hub.holdSnooze!.complete();
    await pumpEventQueue();
    hold.complete();
    await Future.wait([sn, a, b]);
    await pumpEventQueue();
    final there = (await hub.notificationSettings()).valueOrNull!;
    expect(there.cameras![yard]!.home[Detection.person], isTrue);
    // What the page shows is what the hub has.
    expect(c.state.settings.cameras, there.cameras);
    await c.close();
  });

  test('a save unanswered for long, then refused, is not stuck', () async {
    final hub = NotifyHub();
    final c = cubit(hub);
    await c.load(pictures: false);
    final before = c.state.of(c.state.camera(living)!);
    final hold = hub.hold = Completer<void>();
    final off = c.setCamera(living, on: false);
    await pumpEventQueue();
    for (var i = 0; i < 5; i++) {
      await c.load(pictures: false);
    }
    hub.refuse = const AppFailure(FailureKind.offline);
    hold.complete();
    await off;
    expect(c.state.of(c.state.camera(living)!), before);
    hub.refuse = null;
    // Reads count again, and a new save goes.
    await hub.setNotificationSettings(
      NotificationSettings(
        cameras: {
          living: before.withKind(Detection.motion, HubMode.home, on: true),
        },
      ),
    );
    await c.load(pictures: false);
    expect(c.state.of(c.state.camera(living)!).home[Detection.motion], isTrue);
    await c.setCamera(living, on: false);
    expect(c.state.of(c.state.camera(living)!).anyOn, isFalse);
    await c.close();
  });
}

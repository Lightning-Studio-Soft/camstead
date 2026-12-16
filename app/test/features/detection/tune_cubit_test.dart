import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_zones_dto.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/detection/data/tune_log.dart';
import 'package:camstead/features/detection/domain/zone_area.dart';
import 'package:camstead/features/detection/presentation/cubit/busy_camera_cubit.dart';
import 'package:camstead/features/detection/presentation/cubit/tune_cubit.dart';
import 'package:camstead/features/detection/presentation/cubit/tune_result_cubit.dart';
import 'package:clock/clock.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';

/// Loaded; the picture comes after the settings.
Future<TuneCubit> _tune(
  FakeHubRepository hub,
  String cameraId, {
  TuneLog? log,
}) async {
  final cubit = TuneCubit(hub, cameraId, log: log);
  addTearDown(cubit.close);
  await cubit.load();
  await Future<void>.delayed(const Duration(milliseconds: 20));
  return cubit;
}

/// A hub that refuses the [failAt]th detection write.
class _FailingHub extends FakeHubRepository {
  _FailingHub(this.failAt, this.failure)
    : super(clock: testClock, bundle: DiskBundle());
  final int failAt;
  final AppFailure failure;
  int writes = 0;

  @override
  Future<Result<DetectionSettings>> setDetection(
    String cameraId,
    DetectionPatch patch,
  ) async => ++writes == failAt
      ? Err(failure)
      : await super.setDetection(cameraId, patch);
}

DetectionZone _zoneOf(TuneState s, String kind) =>
    s.settings!.type(kind)!.zone!;

Future<TuneLog> _log(FakeHubRepository hub, {Clock? clock}) async {
  SharedPreferences.setMockInitialValues({});
  return TuneLog(
    hubId: hub.hubId,
    clock: clock ?? testClock,
    prefs: await LocalPrefs.open(),
  );
}

void main() {
  group('ZoneArea', () {
    DetectionZone zone(int cols, int rows, String cells) =>
        DetectionZone(cols: cols, rows: rows, cells: cells);

    test('a finer grid keeps the shape, a coarser one loses nothing', () {
      expect(zone(2, 1, '10').onGrid(4, 2).cells, '11001100');
      expect(zone(4, 2, '00000001').onGrid(2, 1).cells, '01');
      expect(zone(3, 1, '010').onGrid(2, 1).cells, '11');
    });

    test('the union is where any kind looks', () {
      final union = unionOf([zone(2, 1, '10'), zone(4, 1, '0001')]);
      expect(union, zone(2, 1, '11'));
      expect(unionOf(const []), isNull);
    });
  });

  group('TuneCubit, the camera has its own settings', () {
    /// The living room with every kind looking at the same place.
    Future<FakeHubRepository> sameZones({bool whole = false}) async {
      final hub = fakeHub();
      final types = (await hub.detection(DemoHub.livingId)).valueOrNull!.types;
      for (final t in types.where((t) => t.zone != null)) {
        final z = t.zone!;
        final cells = whole
            ? DetectionZone.filled(z.cols, z.rows, on: true).cells
            : types.first.zone!.cells;
        final now = (await hub.detection(DemoHub.livingId)).valueOrNull!
            .type(t.kind)!;
        (await hub.setDetection(
          DemoHub.livingId,
          DetectionPatch(kind: t.kind, revision: now.revision, zone: cells),
        )).valueOrNull!;
      }
      hub.detectionWrites.clear();
      return hub;
    }

    test('every kind is picked; nothing painted writes nothing', () async {
      // The living room's zones differ: nothing is evened out.
      final hub = fakeHub();
      final log = await _log(hub);
      final cubit = await _tune(hub, DemoHub.livingId, log: log);
      cubit.skip();
      final s = cubit.state;
      expect(s.picked, s.withZone);
      expect(s.picked, hasLength(3));
      expect(s.shownArea, unionOf([for (final t in s.withZone) t.zone!]));
      expect(s.dirty, isFalse);
      // Looking at each kind's isn't a change either.
      cubit
        ..pick(Detection.motion, on: false)
        ..pick(Detection.pet, on: false);
      expect(cubit.state.shownArea, _zoneOf(s, Detection.person));
      await cubit.confirm();
      expect(hub.detectionWrites, isEmpty);
      expect(cubit.state.step, TuneStep.sensitivity);
      expect(cubit.state.saved, isFalse);
      expect(log.tunedAt(DemoHub.livingId), isNull);
    });

    test('people one area and pets another, in one step', () async {
      final hub = fakeHub();
      final cubit = await _tune(hub, DemoHub.livingId);
      cubit.skip();
      final before = cubit.state;
      cubit
        ..pick(Detection.motion, on: false)
        ..pick(Detection.pet, on: false)
        ..fill(on: false)
        ..stroke(10, 10, 20, 10, 2, 2);
      final people = cubit.state.shownArea!;
      expect(people.on(15, 10), isTrue);
      cubit
        ..pick(Detection.pet, on: true)
        ..pick(Detection.person, on: false);
      expect(cubit.state.shownArea, _zoneOf(before, Detection.pet));
      cubit
        ..fill(on: false)
        ..stroke(60, 40, 70, 40, 2, 2);
      final pets = cubit.state.shownArea!;
      expect(pets.on(15, 10), isFalse);
      // Both, while the two are picked; people's alone again after.
      cubit.pick(Detection.person, on: true);
      expect(cubit.state.shownArea, people.union(pets));
      cubit.pick(Detection.pet, on: false);
      expect(cubit.state.shownArea, people);
      expect(hub.detectionWrites, isEmpty);
      await cubit.confirm();
      expect(
        {for (final w in hub.detectionWrites) w.$2.kind: w.$2.zone},
        {Detection.person: people.cells, Detection.pet: pets.cells},
      );
      expect(hub.detectionWrites, hasLength(2));
      // Only the zone: nothing else on the camera changes.
      expect(hub.detectionWrites.every((w) => w.$2.enabled == null), isTrue);
      expect(
        _zoneOf(cubit.state, Detection.motion),
        _zoneOf(before, Detection.motion),
      );
      expect(cubit.state.step, TuneStep.sensitivity);
    });

    test("a stroke for several kinds leaves the rest of each one's", () async {
      final hub = fakeHub();
      final cubit = await _tune(hub, DemoHub.livingId);
      cubit.skip();
      final before = cubit.state;
      // The people zone alone leaves out the right edge, and still does.
      cubit.stroke(30, 30, 30, 30, 3, 3, erase: true);
      for (final t in before.withZone) {
        final after = cubit.state.areaOf(t);
        expect(after.on(30, 30), isFalse, reason: t.kind);
        expect(after.on(80, 30), t.kind != Detection.person, reason: t.kind);
      }
      await cubit.confirm();
      expect(hub.detectionWrites, hasLength(3));
    });

    test(
      'a kind with a grid of its own is painted at the same place',
      () async {
        final hub = fakeHub();
        final own = (await hub.detection(DemoHub.livingId)).valueOrNull!;
        final coarse = DetectionType(
          kind: Detection.vehicle,
          revision: 'r',
          enabled: true,
          zone: DetectionZone.filled(9, 5, on: false),
        );
        final cubit = await _tune(hub, DemoHub.livingId);
        cubit
          ..skip()
          ..emit(
            cubit.state.copyWith(
              settings: DetectionSettings(types: [...own.types, coarse]),
            ),
          )
          ..fill(on: false)
          ..stroke(45, 25, 45, 25, 1, 1);
        final painted = cubit.state.areaOf(coarse);
        expect((painted.cols, painted.rows), (9, 5));
        expect(painted.on(4, 2), isTrue);
        expect(painted.count, 1);
      },
    );

    test('one kind stays picked', () async {
      final cubit = await _tune(fakeHub(), DemoHub.livingId);
      cubit
        ..skip()
        ..pick(Detection.motion, on: false)
        ..pick(Detection.pet, on: false)
        ..pick(Detection.person, on: false);
      expect([for (final t in cubit.state.picked) t.kind], [Detection.person]);
    });

    test('back and a kind switched off: the others are picked', () async {
      final hub = fakeHub();
      final cubit = await _tune(hub, DemoHub.livingId);
      cubit
        ..skip()
        ..pick(Detection.motion, on: false)
        ..pick(Detection.person, on: false)
        ..back()
        ..setKind(Detection.pet, on: false);
      await cubit.confirm();
      expect(
        [for (final t in cubit.state.picked) t.kind],
        [Detection.motion, Detection.person],
      );
    });

    test('zones the same, or whole: shown as they are', () async {
      for (final whole in [false, true]) {
        final hub = await sameZones(whole: whole);
        final cubit = await _tune(hub, DemoHub.livingId);
        cubit.skip();
        expect(cubit.state.shownArea!.whole, whole);
        await cubit.confirm();
        expect(hub.detectionWrites, isEmpty);
        expect(cubit.state.step, TuneStep.sensitivity);
      }
    });

    test('four steps; next without a change writes nothing', () async {
      final hub = await sameZones();
      final cubit = await _tune(hub, DemoHub.livingId);
      expect(cubit.state.steps, TuneStep.values);
      expect(cubit.state.picture, isNotNull);
      for (final step in TuneStep.values) {
        expect(cubit.state.step, step);
        expect(cubit.state.dirty, isFalse);
        if (step != TuneStep.done) await cubit.confirm();
      }
      expect(hub.detectionWrites, isEmpty);
      expect(cubit.state.saved, isFalse);
    });

    test('nothing is saved before its step is confirmed', () async {
      final hub = fakeHub();
      final cubit = await _tune(hub, DemoHub.livingId);
      cubit.setKind(Detection.pet, on: false);
      expect(cubit.state.dirty, isTrue);
      expect(hub.detectionWrites, isEmpty);
      cubit.skip();
      expect(cubit.state.step, TuneStep.area);
      expect(hub.detectionWrites, isEmpty);
      // Back: the skipped answer is gone, the camera's is shown.
      expect(cubit.back(), isTrue);
      expect(cubit.state.dirty, isFalse);
      expect(cubit.back(), isFalse);
    });

    test('a kind switched off has no area or sensitivity after', () async {
      final hub = fakeHub();
      final log = await _log(hub);
      final cubit = await _tune(hub, DemoHub.livingId, log: log);
      cubit.setKind(Detection.pet, on: false);
      await cubit.confirm();
      expect(hub.detectionWrites.single.$2.kind, Detection.pet);
      expect(hub.detectionWrites.single.$2.enabled, isFalse);
      expect(cubit.state.step, TuneStep.area);
      expect(cubit.state.withSensitivity.map((t) => t.kind), [
        Detection.motion,
        Detection.person,
      ]);
      expect(cubit.state.saved, isTrue);
      expect(log.tunedAt(DemoHub.livingId), testNow);
    });

    test("a kind left without any area can't be confirmed", () async {
      final hub = fakeHub();
      final cubit = await _tune(hub, DemoHub.livingId);
      cubit
        ..skip()
        ..fill(on: false);
      expect(cubit.state.canConfirm, isFalse);
      await cubit.confirm();
      expect(hub.detectionWrites, isEmpty);
      expect(cubit.state.step, TuneStep.area);
      // Painted again for the others only: people still have none.
      cubit
        ..pick(Detection.person, on: false)
        ..fill(on: true);
      expect([for (final t in cubit.state.emptied) t.kind], [Detection.person]);
      expect(cubit.state.canConfirm, isFalse);
    });

    test('only the sensitivity that moved is written', () async {
      final hub = fakeHub();
      final cubit = await _tune(hub, DemoHub.livingId);
      cubit
        ..skip()
        ..skip()
        ..setSensitivity(Detection.person, 40)
        ..setSensitivity(Detection.motion, 41);
      await cubit.confirm();
      expect(hub.detectionWrites.single.$2.kind, Detection.person);
      expect(hub.detectionWrites.single.$2.sensitivity, 40);
      expect(cubit.state.step, TuneStep.done);
    });

    test(
      "one kind's area refused: the rest are saved, only it is left",
      () async {
        final hub = _FailingHub(
          2,
          const AppFailure(FailureKind.invalidRequest),
        );
        final log = await _log(hub);
        final cubit = await _tune(hub, DemoHub.livingId, log: log);
        cubit
          ..skip()
          ..fill(on: true);
        await cubit.confirm();
        final s = cubit.state;
        expect(hub.writes, 3);
        expect((s.step, s.saving, s.saved), (TuneStep.area, false, true));
        expect(s.effect, TuneEffect.failed);
        expect(s.unsaved, [Detection.person]);
        expect(log.tunedAt(DemoHub.livingId), testNow);
        expect(_zoneOf(s, Detection.motion).whole, isTrue);
        expect(_zoneOf(s, Detection.person).whole, isFalse);
        expect(s.areas.keys, [Detection.person]);
        expect(s.areas[Detection.person]!.whole, isTrue);
        hub.detectionWrites.clear();
        await cubit.confirm();
        expect(hub.detectionWrites.single.$2.kind, Detection.person);
        expect(cubit.state.step, TuneStep.sensitivity);
      },
    );

    test('the hub gone half way: the rest wait, none is sent twice', () async {
      final hub = _FailingHub(2, const AppFailure(FailureKind.offline));
      final cubit = await _tune(hub, DemoHub.livingId);
      cubit
        ..skip()
        ..fill(on: true);
      await cubit.confirm();
      final s = cubit.state;
      expect(hub.writes, 2);
      expect(s.unsaved, [Detection.person, Detection.pet]);
      expect(s.areas.keys, unorderedEquals(s.unsaved));
      expect(s.shownArea!.whole, isTrue);
      hub.detectionWrites.clear();
      await cubit.confirm();
      expect(hub.detectionWrites.map((w) => w.$2.kind), s.unsaved);
    });

    test("one kind's zone changed elsewhere: its own shows", () async {
      final hub = _FailingHub(
        2,
        const AppFailure(FailureKind.unknown, code: 'setting_changed'),
      );
      final cubit = await _tune(hub, DemoHub.livingId);
      cubit
        ..skip()
        ..fill(on: true);
      await cubit.confirm();
      final s = cubit.state;
      expect(s.effect, TuneEffect.changed);
      expect((s.step, s.dirty), (TuneStep.area, false));
      expect(_zoneOf(s, Detection.person).whole, isFalse);
      expect(_zoneOf(s, Detection.pet).whole, isTrue);
    });

    test('changed elsewhere: the latest, without the old answer', () async {
      final hub = _FailingHub(
        1,
        const AppFailure(FailureKind.unknown, code: 'setting_changed'),
      );
      final cubit = await _tune(hub, DemoHub.livingId);
      cubit.setKind(Detection.person, on: false);
      await cubit.confirm();
      expect(cubit.state.effect, TuneEffect.changed);
      expect(cubit.state.step, TuneStep.kinds);
      expect(cubit.state.dirty, isFalse);
    });

    test("an admin can't save", () async {
      final hub = fakeHub(role: HubRole.admin);
      final cubit = await _tune(hub, DemoHub.livingId);
      cubit.setKind(Detection.person, on: false);
      await cubit.confirm();
      expect(hub.detectionWrites, isEmpty);
    });
  });

  group('TuneCubit, over the hub', () {
    test("the hub's zone has no kinds; a change turns it on", () async {
      final hub = fakeHub();
      final cubit = await _tune(hub, DemoHub.doorId);
      expect(cubit.state.onHub, isTrue);
      expect(cubit.state.steps, [
        TuneStep.area,
        TuneStep.sensitivity,
        TuneStep.done,
      ]);
      cubit.stroke(8, 8, 8, 8, 2, 2, erase: true);
      final painted = cubit.state.shownArea!;
      expect(painted.on(8, 8), isFalse);
      await cubit.confirm();
      final write = hub.hubZonesWrites.single.$2;
      expect(write.motion!.enabled, isTrue);
      expect(write.motion!.zone, painted);
      expect(write.privacy, isNull);
      expect(cubit.state.step, TuneStep.sensitivity);
    });

    test("a camera the hub can't watch leaves the steps out", () async {
      final hub = fakeHub()
        ..hubZonesStatus = const HubZonesStatus(
          motion: HubMotionBy.unavailable,
          reason: 'h265',
        );
      final cubit = await _tune(hub, DemoHub.doorId);
      cubit
        ..skip()
        ..setSensitivity(Detection.motion, 3);
      await cubit.confirm();
      expect(cubit.state.step, TuneStep.done);
      expect(cubit.state.hubStatus!.reason, 'h265');
      // Opened again: nothing to tune, and it says why.
      final again = await _tune(hub, DemoHub.doorId);
      expect(again.state.step, isNull);
      expect(again.state.hubStatus!.reason, 'h265');
    });

    test('an older hub without zones: nothing to tune', () async {
      final hub = fakeHub()..hubZonesRoute = false;
      final cubit = await _tune(hub, DemoHub.doorId);
      expect(cubit.state.step, isNull);
      expect(cubit.state.failure!.kind, FailureKind.notFound);
      expect(cubit.state.camera, isNotNull);
    });
  });

  group('what Cloud AI describes', () {
    test('asked only with Cloud AI on in the hub', () async {
      final hub = fakeHub();
      expect((await _tune(hub, DemoHub.doorId)).state.describes, isNull);
      hub.cloudAiOn = true;
      final cubit = await _tune(hub, DemoHub.doorId);
      expect(cubit.state.describes, AiDescribe.everything);
      expect(cubit.state.step, TuneStep.kinds);
      cubit.setDescribe(AiDescribe.people);
      expect(hub.cameraDescribes, isEmpty);
      await cubit.confirm();
      expect(hub.cameraDescribes[DemoHub.doorId], AiDescribe.people);
      expect(cubit.state.describes, AiDescribe.people);
      expect(cubit.state.step, TuneStep.area);
    });

    test('not asked: the hub is older, or its AI skips the camera', () async {
      final hub = fakeHub()
        ..cloudAiOn = true
        ..describeChoice = false;
      expect((await _tune(hub, DemoHub.livingId)).state.describes, isNull);
      hub
        ..describeChoice = true
        ..cameraAis[DemoHub.livingId] = false;
      expect((await _tune(hub, DemoHub.livingId)).state.describes, isNull);
    });

    test("the AI's choice isn't a change of the events", () async {
      final hub = fakeHub()..cloudAiOn = true;
      final log = await _log(hub);
      final cubit = await _tune(hub, DemoHub.livingId, log: log);
      cubit.setDescribe(AiDescribe.vehicles);
      await cubit.confirm();
      expect(cubit.state.saved, isTrue);
      expect(log.tunedAt(DemoHub.livingId), isNull);
    });
  });

  group('BusyCameraCubit', () {
    Future<BusyCamera?> busy(
      FakeHubRepository hub,
      TuneLog log, {
      String? cameraId,
    }) async {
      final cubit = BusyCameraCubit(hub, log, cameraId: cameraId);
      addTearDown(cubit.close);
      await cubit.load();
      return cubit.state;
    }

    test('the busiest with 300 events or more', () async {
      final hub = fakeHub()
        ..dayCounts = {
          DemoHub.yardId: {Detection.motion: 300},
          DemoHub.doorId: {Detection.motion: 290, Detection.person: 30},
          DemoHub.livingId: {Detection.motion: 299},
        };
      final log = await _log(hub);
      final b = await busy(hub, log);
      expect((b!.id, b.events), (DemoHub.doorId, 320));
      expect((await busy(hub, log, cameraId: DemoHub.yardId))!.events, 300);
      expect(await busy(hub, log, cameraId: DemoHub.livingId), isNull);
    });

    test('put away for 30 days', () async {
      final hub = fakeHub()
        ..dayCounts = {
          DemoHub.doorId: {Detection.motion: 900},
        };
      final log = await _log(hub);
      final cubit = BusyCameraCubit(hub, log);
      addTearDown(cubit.close);
      await cubit.load();
      await cubit.dismiss();
      expect(cubit.state, isNull);
      expect(await busy(hub, log), isNull);
      TuneLog at(int days) => TuneLog(
        hubId: hub.hubId,
        clock: Clock.fixed(testNow.add(Duration(days: days))),
        prefs: log.prefs,
      );
      expect(await busy(hub, at(29)), isNull);
      expect(await busy(hub, at(30)), isNotNull);
    });

    test('quiet for a day after tuning, for admins, on older hubs', () async {
      final days = {
        DemoHub.doorId: {Detection.motion: 900},
      };
      final hub = fakeHub()..dayCounts = days;
      final log = await _log(hub);
      await log.tuned(DemoHub.doorId);
      expect(await busy(hub, log), isNull);
      final fresh = await _log(hub);
      expect(await busy(hub, fresh), isNotNull);
      final admin = fakeHub(role: HubRole.admin)..dayCounts = days;
      expect(await busy(admin, fresh), isNull);
      hub.countsRoute = false;
      expect(await busy(hub, fresh), isNull);
    });
  });

  group('TuneResultCubit', () {
    test('a day after tuning, for two weeks', () async {
      final hub = fakeHub();
      final log = await _log(hub);
      await log.tuned(DemoHub.doorId);
      Future<TuneResult?> after(Duration age) async {
        final cubit = TuneResultCubit(
          hub,
          DemoHub.doorId,
          TuneLog(
            hubId: hub.hubId,
            clock: Clock.fixed(testNow.add(age)),
            prefs: log.prefs,
          ),
        );
        addTearDown(cubit.close);
        await cubit.load();
        return cubit.state;
      }

      expect(await after(const Duration(hours: 23)), isNull);
      expect(
        await after(const Duration(days: 1)),
        const TuneResult(before: 412, after: 412),
      );
      expect(await after(const Duration(days: 15)), isNull);
      hub.countsRoute = false;
      expect(await after(const Duration(days: 1)), isNull);
    });

    test("the demo's yard camera was tuned: fewer events now", () async {
      final hub = fakeHub();
      final cubit = TuneResultCubit(
        hub,
        DemoHub.yardId,
        TuneLog(hubId: hub.hubId, clock: testClock, demo: true),
      );
      addTearDown(cubit.close);
      await cubit.load();
      expect(cubit.state, const TuneResult(before: 285, after: 64));
    });
  });
}

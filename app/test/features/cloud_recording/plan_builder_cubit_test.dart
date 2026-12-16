import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/cloud_recording/data/fake_recording_cloud.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:camstead/features/cloud_recording/domain/recording_price.dart';
import 'package:camstead/features/cloud_recording/domain/recording_purchases.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/plan_builder_cubit.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

const StreamKind _sub = StreamKind.sub;
const StreamKind _main = StreamKind.main;

StreamPlan _plan(StreamKind s, RecordWhat w, int days) =>
    StreamPlan(stream: s, record: w, retentionDays: days);

void main() {
  late FakeHubRepository hub;
  late FakeRecordingCloud cloud;
  late FakeRecordingPurchases store;

  setUp(() {
    hub = fakeHub();
    cloud = FakeRecordingCloud(clock: testClock);
    store = FakeRecordingPurchases(onSwitched: cloud.subscribe);
  });

  PlanBuilderCubit build(String cameraId) => PlanBuilderCubit(
    hub: hub,
    cloud: cloud,
    purchases: store,
    cameraId: cameraId,
  );

  /// The yard camera already records [streams], paid at their tier.
  void seedYard(List<StreamPlan> streams) {
    final config = FakeRecordingCloud.config(
      streams,
      DemoHub.cloudUsage(DemoHub.yardId),
    );
    cloud
      ..seed(DemoHub.hubId, DemoHub.yardId, 'Back Yard', config)
      ..subscribe(recordingProductId(tierFor(config.priceCents)!));
  }

  test('a camera without a plan starts with a week of event clips', () async {
    final c = build(DemoHub.yardId);
    await c.load();
    final s = c.state;
    expect(s.loading, isFalse);
    expect(s.cameraName, isNotEmpty);
    expect(s.draft, [_plan(_sub, RecordWhat.events, 7)]);
    expect(s.usage, DemoHub.cloudUsage(DemoHub.yardId));
    expect(s.quote.priceCents, minCents);
    expect(s.change, PlanChange.subscribe);
    expect(s.hasPlan, isFalse);
    expect(s.canSave, isTrue);
    expect(s.estimated, isFalse, reason: 'the hub measured the yard');
    await c.close();
  });

  test('the price follows the draft as it changes', () async {
    final c = build(DemoHub.yardId);
    await c.load();
    final prices = <int>[c.state.quote.priceCents];
    c.setRecord(_sub, RecordWhat.continuous);
    prices.add(c.state.quote.priceCents);
    c.setRetention(_sub, 30);
    prices.add(c.state.quote.priceCents);
    c.setStream(_main, on: true);
    prices.add(c.state.quote.priceCents);
    for (var i = 1; i < prices.length; i++) {
      expect(prices[i] > prices[i - 1], isTrue, reason: '$prices');
    }
    expect(c.state.draft.map((s) => s.stream), [
      _main,
      _sub,
    ], reason: 'HD first');
    // The new stream starts like the other one.
    expect(c.state.stream(_main)!.record, RecordWhat.continuous);
    expect(c.state.allDayUploadBps, 3072000 + 1024000);
    // Each step is the same quote the cloud computes.
    expect(
      c.state.quote,
      recordingQuote(c.state.draft, DemoHub.cloudUsage(DemoHub.yardId)),
    );
    // Less keeps it cheaper again; an unknown retention is ignored.
    c
      ..setRetention(_sub, 1)
      ..setRetention(_sub, 5);
    expect(c.state.stream(_sub)!.retentionDays, 1);
    expect(c.state.quote.priceCents < prices.last, isTrue);
    await c.close();
  });

  test('the last stream stays; a single-stream camera swaps it', () async {
    final yard = build(DemoHub.yardId);
    await yard.load();
    yard.setStream(_sub, on: false);
    expect(yard.state.draft.single.stream, _sub);
    await yard.close();

    final living = build(DemoHub.livingId);
    await living.load();
    expect(living.state.singleStream, isTrue);
    living.setStream(_main, on: true);
    expect(living.state.draft.single.stream, _main);
    await living.close();
  });

  test('schedules: every night, then while Away', () async {
    final c = build(DemoHub.yardId);
    await c.load();
    c.setRecord(_sub, RecordWhat.schedule);
    expect(c.state.stream(_sub)!.schedule, PlanBuilderCubit.nights);
    // 22:00 to 06:00 every day is a third of the day.
    final nights = c.state.quote;
    c.setRecord(_sub, RecordWhat.continuous);
    expect(nights.uploadedBytes * 3, c.state.quote.uploadedBytes);
    expect(c.state.stream(_sub)!.schedule, isNull);
    c.setSchedule(_sub, const ModeSchedule(HubMode.away));
    expect(c.state.stream(_sub)!.record, RecordWhat.schedule);
    // The yard's hub was Away 41.2 % of the time.
    expect(
      c.state.quote.uploadedBytes,
      1024000 * (86400 * 412 ~/ 1000) ~/ 8 * 30,
    );
    // Weekends, all day.
    c.setSchedule(
      _sub,
      const HoursSchedule([
        ScheduleWindow(
          days: [Weekday.sat, Weekday.sun],
          start: '00:00',
          end: '00:00',
        ),
      ]),
    );
    expect(c.state.quote.uploadedBytes, 1024000 * (2 * 86400 ~/ 7) ~/ 8 * 30);
    await c.close();
  });

  blocTest<PlanBuilderCubit, PlanBuilderState>(
    'saving a first plan subscribes, then the hub asks the cloud',
    build: () => build(DemoHub.yardId),
    act: (c) async {
      await c.load();
      await c.save();
    },
    skip: 1,
    verify: (c) {
      expect(store.asked, ['recording.tier.129']);
      expect(hub.cloudRefreshes, 1);
      expect(c.state.plan!.state, CameraPlanState.active);
      expect(c.state.plan!.streams, [_plan(_sub, RecordWhat.events, 7)]);
      expect(c.state.effect, PlanBuilderEffect.saved);
      expect(c.state.change, PlanChange.none);
      expect(c.state.dirty, isFalse);
      expect(cloud.saved.single.usage, DemoHub.cloudUsage(DemoHub.yardId));
    },
  );

  test('an upgrade buys the bigger tier, then records it', () async {
    seedYard([_plan(_sub, RecordWhat.events, 7)]);
    final c = build(DemoHub.yardId);
    await c.load();
    expect(c.state.hasPlan, isTrue);
    expect(c.state.canSave, isFalse, reason: 'nothing changed');
    c.setRecord(_sub, RecordWhat.continuous);
    expect(c.state.change, PlanChange.upgrade);
    final tier = c.state.neededCents!;
    await c.save();
    expect(store.asked.last, recordingProductId(tier));
    expect(c.state.plan!.state, CameraPlanState.active);
    expect(c.state.plan!.streams.single.record, RecordWhat.continuous);
    expect(c.state.plan!.pending, isNull);
    expect(c.state.paidCents, tier);
    await c.close();
  });

  test('a cancelled purchase leaves the change waiting', () async {
    seedYard([_plan(_sub, RecordWhat.events, 7)]);
    store.completes = false;
    final c = build(DemoHub.yardId);
    await c.load();
    c.setRecord(_sub, RecordWhat.continuous);
    await c.save();
    expect(c.state.effect, PlanBuilderEffect.waitingPayment);
    final plan = c.state.plan!;
    expect(plan.state, CameraPlanState.active, reason: 'the old plan records');
    expect(plan.streams.single.record, RecordWhat.events);
    expect(plan.pending!.streams.single.record, RecordWhat.continuous);
    expect(c.state.draft, plan.pending!.streams);
    await c.close();
  });

  test('a downgrade applies at once and moves the tier down', () async {
    seedYard([
      _plan(_main, RecordWhat.continuous, 30),
      _plan(_sub, RecordWhat.events, 7),
    ]);
    final c = build(DemoHub.yardId);
    await c.load();
    final before = c.state.paidCents!;
    c.setStream(_main, on: false);
    expect(c.state.change, PlanChange.downgrade);
    await c.save();
    expect(c.state.plan!.state, CameraPlanState.active);
    expect(c.state.plan!.streams.single.stream, _sub, reason: 'at once');
    expect(c.state.paidCents! < before, isTrue);
    expect(store.asked.single, recordingProductId(c.state.paidCents!));
    await c.close();
  });

  test('a plan past the top tier is refused before it is sent', () async {
    final c = build(DemoHub.yardId);
    await c.load();
    c
      ..setStream(_main, on: true)
      ..setRecord(_main, RecordWhat.continuous)
      ..setRetention(_main, 90)
      ..setRecord(_sub, RecordWhat.continuous)
      ..setRetention(_sub, 90);
    expect(c.state.tooLarge, isTrue);
    expect(c.state.canSave, isFalse);
    await c.save();
    expect(c.state.effect, PlanBuilderEffect.tooLarge);
    expect(cloud.saved, isEmpty);
    await c.close();
  });

  test('another account’s hub, or no cloud recording', () async {
    cloud.notOwned.add(DemoHub.hubId);
    final c = build(DemoHub.yardId);
    await c.load();
    await c.save();
    expect(c.state.effect, PlanBuilderEffect.notOwner);
    cloud
      ..notOwned.clear()
      ..available = false;
    await c.save();
    expect(c.state.effect, PlanBuilderEffect.unavailable);
    expect(store.asked, isEmpty);
    await c.close();
  });

  test('signed out: the plans can’t load and saving asks to sign in', () async {
    cloud.signedIn = false;
    final c = build(DemoHub.yardId);
    await c.load();
    expect(c.state.cloudFailure?.code, 'signed_out');
    await c.save();
    expect(c.state.effect, PlanBuilderEffect.signedOut);
    await c.close();
  });

  test(
    'Phone only: the first plan links this phone, then asks again',
    () async {
      cloud.notOwned.add(DemoHub.hubId);
      var links = 0;
      final c = PlanBuilderCubit(
        hub: hub,
        cloud: cloud,
        purchases: store,
        cameraId: DemoHub.yardId,
        selfUpload: true,
        linkHub: () async {
          links++;
          cloud.notOwned.clear();
          return null;
        },
      );
      await c.load();
      expect(c.state.selfUpload, isTrue);
      await c.save();
      expect(links, 1);
      expect(c.state.effect, isNot(PlanBuilderEffect.notOwner));
      expect(c.state.hasPlan, isTrue);
      await c.close();

      // A link that fails says why, and nothing else is asked.
      cloud.notOwned.add(DemoHub.hubId);
      final failing = PlanBuilderCubit(
        hub: hub,
        cloud: cloud,
        purchases: store,
        cameraId: DemoHub.livingId,
        selfUpload: true,
        linkHub: () async => const AppFailure(FailureKind.offline),
      );
      await failing.load();
      await failing.save();
      expect(failing.state.effect, PlanBuilderEffect.failed);
      expect(failing.state.failure?.kind, FailureKind.offline);
      await failing.close();
    },
  );

  test('a lapsed subscription ends the plan for 30 days', () async {
    seedYard([_plan(_sub, RecordWhat.events, 7)]);
    cloud.setState(PlanState.expired);
    final c = build(DemoHub.yardId);
    await c.load();
    final plan = c.state.plan!;
    expect(plan.state, CameraPlanState.ended);
    expect(plan.deleteAt, testNow.add(const Duration(days: 30)));
    expect(c.state.hasPlan, isFalse);
    expect(c.state.paidCents, isNull);
    // Buying again brings it back.
    expect(c.state.canSave, isTrue);
    await c.save();
    expect(c.state.plan!.state, CameraPlanState.active);
    expect(c.state.plan!.deleteAt, isNull);
    await c.close();
  });

  test('removing ends the plan and the tier follows what is left', () async {
    seedYard([_plan(_sub, RecordWhat.continuous, 30)]);
    final living = FakeRecordingCloud.config(
      DemoHub.livingPlan,
      DemoHub.cloudUsage(DemoHub.livingId),
    );
    cloud.seed(DemoHub.hubId, DemoHub.livingId, 'Living Room', living);
    final c = build(DemoHub.yardId);
    await c.load();
    await c.remove();
    expect(c.state.effect, PlanBuilderEffect.removed);
    expect(c.state.plan!.state, CameraPlanState.ended);
    expect(store.asked.single, recordingProductId(tierFor(living.priceCents)!));
    await c.close();
  });
}

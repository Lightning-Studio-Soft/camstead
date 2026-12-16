import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/timelapse_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_automations.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/automations/domain/automation_templates.dart';
import 'package:camstead/features/automations/presentation/cubit/automation_edit_cubit.dart';
import 'package:camstead/features/automations/presentation/cubit/automations_cubit.dart';
import 'package:camstead/features/timelapse/presentation/cubit/timelapse_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

const _zone = LocalTimeZone('Europe/Paris');
const _refused = AppFailure(FailureKind.unknown, code: 'boom', status: 500);

/// A hub whose writes fail (the cubits keep the edits and say so).
class _FailingHub extends FakeHubRepository {
  _FailingHub() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<Automation>> setAutomationEnabled(
    String id, {
    required bool enabled,
  }) async => const Err(_refused);

  @override
  Future<Result<Automation>> createAutomation(
    AutomationRequest request,
  ) async => const Err(_refused);

  @override
  Future<Result<Timelapse>> setTimelapse(
    String cameraId,
    TimelapseSettings settings,
  ) async => const Err(_refused);
}

/// A running time lapse that gains 5 frames per read and ends at the
/// fourth (counting the first load).
class _GrowingHub extends FakeHubRepository {
  _GrowingHub() : super(clock: testClock, bundle: DiskBundle());

  int reads = 0;

  @override
  Future<Result<Timelapse>> timelapse(String cameraId) async {
    final t = (await super.timelapse(cameraId)).valueOrNull!;
    reads++;
    if (reads >= 4) return Ok(t.copyWith(clearRunning: true));
    return Ok(
      t.copyWith(
        running: t.running!.copyWith(frames: reads * 5, capturing: reads > 1),
      ),
    );
  }
}

void main() {
  late FakeHubRepository hub;
  setUp(() => hub = fakeHub());

  group('the list', () {
    blocTest<AutomationsCubit, AutomationsState>(
      'loads the rules, the cameras and the phone zone',
      build: () => AutomationsCubit(hub, timeZone: _zone),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.loading, isFalse);
        expect(c.state.automations.map((a) => a.name), [
          'Person at night',
          'Everyone left',
          'Doorbell',
        ]);
        expect(c.state.automations.last.enabled, isFalse);
        expect(c.state.cameras, isNotEmpty);
        expect(c.state.timeZone, 'Europe/Paris');
        expect(c.state.list!.email, isTrue, reason: 'the demo hub mails');
        expect(c.state.list!.mqtt, isFalse);
      },
    );

    blocTest<AutomationsCubit, AutomationsState>(
      'a switch is saved at once',
      build: () => AutomationsCubit(hub, timeZone: _zone),
      act: (c) async {
        await c.load();
        await c.setEnabled(DemoAutomations.doorbellId, enabled: true);
      },
      verify: (c) async {
        expect(c.state.automations.last.enabled, isTrue);
        expect(c.state.pending, isEmpty);
        final again = (await hub.automations()).valueOrNull!;
        expect(
          again.automations.last.enabled,
          isTrue,
          reason: 'the hub has it',
        );
      },
    );

    blocTest<AutomationsCubit, AutomationsState>(
      'a refused switch comes back as it was',
      build: () => AutomationsCubit(_FailingHub(), timeZone: _zone),
      act: (c) async {
        await c.load();
        await c.setEnabled(DemoAutomations.personId, enabled: false);
      },
      verify: (c) {
        expect(c.state.automations.first.enabled, isTrue);
        expect(c.state.effect, AutomationsEffect.failed);
        expect(c.state.failure, _refused);
      },
    );

    blocTest<AutomationsCubit, AutomationsState>(
      'members get nothing: rules are for owners and admins',
      build: () =>
          AutomationsCubit(fakeHub(role: HubRole.member), timeZone: _zone),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.list, isNull);
        expect(c.state.failure?.kind, FailureKind.forbidden);
      },
    );
  });

  group('the builder', () {
    AutomationEditCubit fresh(AutomationTemplate t, {FakeHubRepository? on}) =>
        AutomationEditCubit(
          on ?? hub,
          args: AutomationEditArgs(
            draft: templateRequest(
              t,
              name: 'My rule',
              timeZone: 'Europe/Paris',
            ),
            email: true,
          ),
          timeZone: _zone,
        );

    test('templates are rules the hub takes', () async {
      for (final t in AutomationTemplate.values) {
        final r = templateRequest(t, name: 'x', timeZone: 'UTC');
        if (t == AutomationTemplate.blank) {
          expect(draftProblem(r), DraftProblem.steps);
          continue;
        }
        expect(draftProblem(r), isNull, reason: '$t');
        expect((await hub.createAutomation(r)).isOk, isTrue, reason: '$t');
      }
      final night = templateRequest(
        AutomationTemplate.personAtNight,
        name: 'x',
        timeZone: 'Europe/Paris',
      );
      expect(night.conditions.hours, nightHours('Europe/Paris'));
      expect(
        night.actions.first.action,
        const LightAction(camera: triggerCamera),
      );
    });

    blocTest<AutomationEditCubit, AutomationEditState>(
      'a template becomes a saved rule',
      build: () => fresh(AutomationTemplate.personAtNight),
      act: (c) async {
        await c.load();
        c
          ..setName('  Porch at night ')
          ..toggleDetection(Detection.visitor)
          ..toggleCamera(DemoHub.doorId)
          ..setConditionMode(HubMode.away)
          ..toggleDay(Weekday.sun)
          ..setTimes(start: '21:30')
          ..setCooldown(300)
          ..addStep('webhook');
        final hook = c.state.draft.actions.length - 1;
        c.updateStep(
          hook,
          const AutomationStep(
            WebhookAction(url: 'https://example.com/hook', secret: 's3cret'),
            delaySeconds: 5,
          ),
        );
        expect(c.state.dirty, isTrue);
        await c.save();
      },
      verify: (c) {
        expect(c.state.effect, AutomationEditEffect.saved);
        expect(c.state.isNew, isFalse);
        expect(c.state.dirty, isFalse);
        final d = c.state.draft;
        expect(d.name, 'Porch at night');
        expect(
          d.trigger,
          const DetectionTrigger(
            detections: [Detection.person, Detection.visitor],
            cameras: [DemoHub.doorId],
          ),
        );
        expect(d.conditions.mode, HubMode.away);
        expect(d.conditions.hours!.days, isNot(contains(Weekday.sun)));
        expect(d.conditions.hours!.start, '21:30');
        expect(d.cooldownSeconds, 300);
        // The secret went to the hub and isn't kept in the draft.
        final hook = d.actions.last.action as WebhookAction;
        expect((hook.secret, hook.hasSecret), (null, true));
        expect(d.actions.last.delaySeconds, 5);
        expect(hub.automationWrites.last.$2, isA<AutomationRequest>());
      },
    );

    blocTest<AutomationEditCubit, AutomationEditState>(
      'steps are added, changed and removed',
      build: () => fresh(AutomationTemplate.blank),
      act: (c) async {
        await c.load();
        c
          ..addStep('siren')
          ..addStep('preset')
          ..addStep('privacyOff')
          ..setDelay(1, 20)
          ..removeStep(0);
      },
      verify: (c) {
        final steps = c.state.draft.actions;
        expect(steps.map((s) => s.action.kind), ['preset', 'privacy']);
        // A detection rule acts on the camera that saw it.
        expect(steps.first.action.camera, triggerCamera);
        expect(steps.first.delaySeconds, 20);
        expect(
          steps.last.action,
          const PrivacyAction(camera: triggerCamera, on: false),
        );
      },
    );

    blocTest<AutomationEditCubit, AutomationEditState>(
      'a mode rule has no camera that saw it, and switches the other way',
      build: () => fresh(AutomationTemplate.personAtNight),
      act: (c) async {
        await c.load();
        c
          ..setConditionMode(HubMode.home)
          ..setTriggerKind(detection: false)
          ..addStep('mode');
      },
      verify: (c) {
        final d = c.state.draft;
        expect(d.trigger, const ModeTrigger(HubMode.away));
        expect(d.conditions.mode, isNull);
        expect(d.actions.first.action.camera, allCameras);
        expect(d.actions.last.action, const ModeAction(HubMode.home));
      },
    );

    blocTest<AutomationEditCubit, AutomationEditState>(
      'nothing is sent while something is missing',
      build: () => fresh(AutomationTemplate.blank),
      act: (c) async {
        await c.save();
        c
          ..addStep('push')
          ..toggleDetection(Detection.person);
        await c.save();
        c.setName(' ');
        await c.save();
      },
      verify: (c) {
        expect(c.state.problem, DraftProblem.name);
        expect(c.state.isNew, isTrue);
        expect(hub.automationWrites, isEmpty);
      },
      expect: () => [
        isA<AutomationEditState>().having(
          (s) => s.problem,
          'problem',
          DraftProblem.steps,
        ),
        isA<AutomationEditState>().having((s) => s.problem, 'problem', isNull),
        isA<AutomationEditState>().having((s) => s.problem, 'problem', isNull),
        isA<AutomationEditState>().having(
          (s) => s.problem,
          'problem',
          DraftProblem.detection,
        ),
        isA<AutomationEditState>().having((s) => s.problem, 'problem', isNull),
        isA<AutomationEditState>().having(
          (s) => s.problem,
          'problem',
          DraftProblem.name,
        ),
      ],
    );

    blocTest<AutomationEditCubit, AutomationEditState>(
      'a failed save keeps the edits',
      build: () => fresh(AutomationTemplate.doorbell, on: _FailingHub()),
      act: (c) async {
        c.setName('Front door');
        await c.save();
      },
      verify: (c) {
        expect(c.state.effect, AutomationEditEffect.failed);
        expect(c.state.draft.name, 'Front door');
        expect(c.state.isNew, isTrue);
        expect(c.state.saving, isFalse);
      },
    );

    blocTest<AutomationEditCubit, AutomationEditState>(
      'test saves a new rule first, then runs it without the siren',
      build: () => fresh(AutomationTemplate.doorbell),
      act: (c) async {
        await c.load();
        c.addStep('siren');
        await c.test();
      },
      verify: (c) {
        expect(c.state.effect, AutomationEditEffect.tested);
        final run = c.state.lastRun!;
        expect(run.cause, const TestCause());
        final siren = run.results.firstWhere((r) => r.action == 'siren');
        expect(
          (siren.outcome, siren.reason),
          (StepOutcome.skipped, StepReason.test),
        );
        expect(hub.automationWrites.map((w) => w.$2).last, 'test');
      },
    );

    blocTest<AutomationEditCubit, AutomationEditState>(
      'a saved rule is deleted',
      build: () => AutomationEditCubit(
        hub,
        args: AutomationEditArgs.edit(DemoAutomations.rules(testNow).first),
        timeZone: _zone,
      ),
      act: (c) => c.delete(),
      verify: (c) async {
        expect(c.state.effect, AutomationEditEffect.deleted);
        final left = (await hub.automations()).valueOrNull!.automations;
        expect(
          left.map((a) => a.id),
          isNot(contains(DemoAutomations.personId)),
        );
      },
    );

    blocTest<AutomationEditCubit, AutomationEditState>(
      "a preset step reads the camera's presets",
      build: () => AutomationEditCubit(
        hub,
        args: AutomationEditArgs(
          draft: templateRequest(
            AutomationTemplate.everyoneLeft,
            name: 'x',
            timeZone: 'UTC',
          ),
        ),
        timeZone: _zone,
      ),
      act: (c) async {
        await c.load();
        c.addStep('preset');
        await c.presetsFor(DemoHub.livingId);
      },
      verify: (c) {
        expect(c.state.draft.actions.last.action.camera, DemoHub.livingId);
        expect(c.state.presets[DemoHub.livingId]?.map((p) => p.name), [
          'Front door',
          'Sofa',
          'Window',
        ]);
      },
    );
  });

  group('time lapse', () {
    TimelapseCubit cubit(String camera, {FakeHubRepository? on}) =>
        TimelapseCubit(on ?? hub, cameraId: camera, timeZone: _zone);

    blocTest<TimelapseCubit, TimelapseState>(
      'loads what the camera is taking',
      build: () => cubit(DemoHub.livingId),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.running, isTrue);
        expect(c.state.timelapse!.running!.frames, 120);
        expect(c.state.timelapse!.canHd, isFalse);
      },
    );

    blocTest<TimelapseCubit, TimelapseState>(
      'each change is saved at once; daily in the phone zone',
      build: () => cubit(DemoHub.doorId),
      act: (c) async {
        await c.load();
        await c.setInterval(30);
        await c.setSpan(4320);
        await c.setFps(60);
        await c.setStream(StreamKind.main);
        // A daily one lasts a day at most.
        await c.setDaily(on: true);
        await c.setDailyStart('07:15');
      },
      verify: (c) async {
        const want = TimelapseSettings(
          intervalSeconds: 30,
          spanMinutes: 1440,
          fps: 60,
          stream: StreamKind.main,
          daily: DailyStart(start: '07:15', timeZone: 'Europe/Paris'),
        );
        expect(c.state.settings, want);
        final again = (await hub.timelapse(DemoHub.doorId)).valueOrNull!;
        expect(again.settings, want, reason: 'the hub has it');
      },
    );

    blocTest<TimelapseCubit, TimelapseState>(
      'start and stop',
      build: () => cubit(DemoHub.doorId),
      act: (c) async {
        await c.load();
        await c.start();
        expect(c.state.running, isTrue);
        expect(
          c.state.timelapse!.running!.endsAt.difference(testNow),
          const Duration(hours: 1),
        );
        await c.stop();
      },
      verify: (c) {
        expect(c.state.running, isFalse);
        expect(hub.automationWrites.map((w) => w.$2), ['start', 'stop']);
      },
    );

    // 2026-10-17, the iOS Simulator on the test camera: 30 s into a time
    // lapse the page still said "Waiting for video · 0 frames" while the
    // hub had taken 6.
    final growing = _GrowingHub();
    blocTest<TimelapseCubit, TimelapseState>(
      'a running one is read again until it ends, then no more',
      build: () => TimelapseCubit(
        growing,
        cameraId: DemoHub.livingId,
        timeZone: _zone,
        refreshEvery: const Duration(milliseconds: 20),
      ),
      act: (c) async {
        await c.load();
        await Future<void>.delayed(const Duration(milliseconds: 300));
      },
      expect: () => [
        isA<TimelapseState>()
            .having((s) => s.timelapse!.running!.frames, 'frames', 5)
            .having((s) => s.timelapse!.running!.capturing, 'capturing', false),
        isA<TimelapseState>()
            .having((s) => s.timelapse!.running!.frames, 'frames', 10)
            .having((s) => s.timelapse!.running!.capturing, 'capturing', true),
        isA<TimelapseState>().having(
          (s) => s.timelapse!.running!.frames,
          'frames',
          15,
        ),
        isA<TimelapseState>().having((s) => s.running, 'running', false),
      ],
      verify: (_) => expect(growing.reads, 4, reason: 'none after it ended'),
    );

    blocTest<TimelapseCubit, TimelapseState>(
      'without refreshEvery it reads once',
      build: () => TimelapseCubit(
        _GrowingHub(),
        cameraId: DemoHub.livingId,
        timeZone: _zone,
      ),
      act: (c) async {
        await c.load();
        await Future<void>.delayed(const Duration(milliseconds: 100));
      },
      expect: () => [
        isA<TimelapseState>().having(
          (s) => s.timelapse!.running!.frames,
          'frames',
          5,
        ),
      ],
    );

    blocTest<TimelapseCubit, TimelapseState>(
      'HD is never picked on a single-stream camera',
      build: () => cubit(DemoHub.livingId),
      act: (c) async {
        await c.load();
        await c.setStream(StreamKind.main);
      },
      verify: (c) => expect(c.state.settings!.stream, StreamKind.sub),
    );

    blocTest<TimelapseCubit, TimelapseState>(
      'a refused change comes back as it was',
      build: () => cubit(DemoHub.doorId, on: _FailingHub()),
      act: (c) async {
        await c.load();
        await c.setInterval(300);
      },
      verify: (c) {
        expect(c.state.settings!.intervalSeconds, 10);
        expect(c.state.effect, TimelapseEffect.failed);
      },
    );
  });
}

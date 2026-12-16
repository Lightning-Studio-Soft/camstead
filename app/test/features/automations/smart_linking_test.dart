import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/automations/automations_module.dart';
import 'package:camstead/features/automations/domain/automation_templates.dart';
import 'package:camstead/features/automations/presentation/cubit/automation_edit_cubit.dart';
import 'package:camstead/features/automations/presentation/screens/automation_edit_screen.dart';
import 'package:camstead/features/automations/presentation/widgets/automation_labels.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

const _zone = LocalTimeZone('Europe/Paris');

Future<void> _frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

/// Automations v2 (ADR 0042): triggers combined with "any of" / "all of"
/// within a window, conditions on other cameras, and the templates that
/// use them.
void main() {
  late FakeHubRepository hub;
  final l = lookupAppLocalizations(const Locale('en'));
  final cameras = DemoHub.cameras(testNow);

  setUp(() => hub = fakeHub());

  AutomationEditCubit fresh(AutomationTemplate t) => AutomationEditCubit(
    hub,
    args: AutomationEditArgs(
      draft: templateRequest(
        t,
        name: 'My rule',
        timeZone: 'Europe/Paris',
        cameras: cameras,
      ),
    ),
    timeZone: _zone,
  );

  group('the templates', () {
    test('someone walks up: one camera then another, within 30 s', () {
      final r = templateRequest(
        AutomationTemplate.someoneWalksUp,
        name: 'Walks up',
        timeZone: 'UTC',
        cameras: cameras,
      );
      final c = r.trigger as CombinedTrigger;
      expect(
        (c.match, c.withinSeconds, c.inOrder),
        (TriggerMatch.all, 30, true),
      );
      expect(c.triggers, const [
        DetectionTrigger(
          detections: [Detection.person],
          cameras: [DemoHub.livingId],
        ),
        DetectionTrigger(
          detections: [Detection.person],
          cameras: [DemoHub.doorId],
        ),
      ]);
      expect(r.actions.last.action, const RecordAction(camera: triggerCamera));
      expect(r.cooldownSeconds, 120);
      expect(draftProblem(r), isNull);
    });

    test('cover a camera, and inside is private', () {
      final cover = templateRequest(
        AutomationTemplate.coverCamera,
        name: 'Cover',
        timeZone: 'UTC',
        cameras: cameras,
      );
      expect(cover.conditions.cameras.single.kind, CameraIs.offline);
      expect(cover.conditions.cameras.single.camera, DemoHub.livingId);
      final private = templateRequest(
        AutomationTemplate.insidePrivate,
        name: 'Private',
        timeZone: 'UTC',
        cameras: cameras,
      );
      // The living room has privacy mode: the others watch outside.
      expect(private.conditions.cameras.single.kind, CameraIs.privacyOn);
      expect(private.conditions.cameras.single.camera, DemoHub.livingId);
      expect((private.trigger as DetectionTrigger).cameras, [
        DemoHub.doorId,
        DemoHub.yardId,
      ]);
      // Without cameras they still read.
      for (final t in [
        AutomationTemplate.someoneWalksUp,
        AutomationTemplate.coverCamera,
        AutomationTemplate.insidePrivate,
      ]) {
        final r = templateRequest(t, name: 'x', timeZone: 'UTC');
        expect(draftProblem(r), isNull, reason: t.name);
      }
    });
  });

  group('the builder', () {
    blocTest<AutomationEditCubit, AutomationEditState>(
      'a second trigger makes "all of" two, within 30 s, in order',
      build: () => fresh(AutomationTemplate.personAtNight),
      act: (c) async {
        await c.load();
        c
          ..addTrigger()
          ..updateTrigger(
            1,
            const DetectionTrigger(
              detections: [Detection.person],
              cameras: [DemoHub.yardId],
            ),
          )
          ..setWithin(10);
      },
      verify: (c) {
        final t = c.state.combined!;
        expect(t.match, TriggerMatch.all);
        expect(t.withinSeconds, 10);
        expect(t.inOrder, isTrue);
        expect(t.triggers, hasLength(2));
        expect(c.state.detection, isTrue);
        expect(
          whenSummary(l, t, cameras),
          'In order within 10 s: Person · Any camera; Person · Backyard',
        );
      },
    );

    blocTest<AutomationEditCubit, AutomationEditState>(
      '"any of" has no window or order; one left is a trigger again',
      build: () => fresh(AutomationTemplate.personAtNight),
      act: (c) async {
        await c.load();
        c
          ..addTrigger()
          ..setMatch(TriggerMatch.any);
        final t = c.state.combined!;
        expect(
          (t.match, t.withinSeconds, t.inOrder),
          (TriggerMatch.any, null, false),
        );
        expect(t.toJson().containsKey('withinSeconds'), isFalse);
        expect(
          whenSummary(l, t, cameras),
          'Any of: Person · Any camera; Person · Any camera',
        );
        c.removeTrigger(0);
        expect(c.state.combined, isNull);
        expect(c.state.draft.trigger, isA<DetectionTrigger>());
        // Back to all: the window comes back.
        c
          ..addTrigger()
          ..setMatch(TriggerMatch.any)
          ..setMatch(TriggerMatch.all);
      },
      verify: (c) => expect(c.state.combined!.withinSeconds, 30),
    );

    blocTest<AutomationEditCubit, AutomationEditState>(
      'a mode trigger drops the mode condition and the switch to it',
      build: () => fresh(AutomationTemplate.personAtNight),
      act: (c) async {
        await c.load();
        c
          ..setConditionMode(HubMode.away)
          ..addStep('mode')
          ..addTrigger()
          ..updateTrigger(1, const ModeTrigger(HubMode.away));
      },
      verify: (c) {
        final d = c.state.draft;
        expect(d.conditions.mode, isNull);
        expect(d.actions.last.action, const ModeAction(HubMode.home));
        expect(d.trigger.modes, [HubMode.away]);
        // A combined trigger never holds another one.
        c.updateTrigger(0, const CombinedTrigger(triggers: []));
        expect(c.state.combined!.triggers.first, isA<DetectionTrigger>());
      },
    );

    blocTest<AutomationEditCubit, AutomationEditState>(
      'two modes and no detection: steps leave "the camera that saw it"',
      build: () => fresh(AutomationTemplate.doorbell),
      act: (c) async {
        await c.load();
        c
          ..addTrigger()
          ..updateTrigger(0, const ModeTrigger(HubMode.away))
          ..updateTrigger(1, const ModeTrigger(HubMode.home));
      },
      verify: (c) {
        expect(c.state.detection, isFalse);
        expect(
          c.state.draft.actions.first.action,
          const RecordAction(camera: DemoHub.livingId),
        );
      },
    );

    blocTest<AutomationEditCubit, AutomationEditState>(
      'at most 5 triggers and 5 camera conditions',
      build: () => fresh(AutomationTemplate.blank),
      act: (c) async {
        await c.load();
        for (var i = 0; i < 8; i++) {
          c
            ..addTrigger()
            ..addCameraCondition(
              const CameraCondition(camera: DemoHub.garageId, state: 'offline'),
            );
        }
      },
      verify: (c) {
        expect(c.state.combined!.triggers, hasLength(5));
        expect(c.state.draft.conditions.cameras, hasLength(5));
      },
    );

    blocTest<AutomationEditCubit, AutomationEditState>(
      'camera conditions are added, changed, removed and saved',
      build: () => fresh(AutomationTemplate.personAtNight),
      act: (c) async {
        await c.load();
        c
          ..addCameraCondition(
            const CameraCondition(camera: DemoHub.garageId, state: 'offline'),
          )
          ..addCameraCondition(
            const CameraCondition(camera: DemoHub.livingId, state: 'privacyOn'),
          )
          ..updateCameraCondition(
            0,
            const CameraCondition(
              camera: DemoHub.garageId,
              state: 'offline',
            ).copyWith(kind: CameraIs.notSeen),
          );
        // "Didn't see" needs what.
        await c.save();
        expect(c.state.problem, DraftProblem.condition);
        c.updateCameraCondition(
          0,
          c.state.draft.conditions.cameras.first.copyWith(
            detections: [Detection.person],
            withinSeconds: 300,
          ),
        );
        c.removeCameraCondition(1);
        await c.save();
      },
      verify: (c) {
        expect(c.state.effect, AutomationEditEffect.saved);
        final sent = hub.automationWrites.single.$2 as AutomationRequest;
        expect(sent.conditions.cameras, const [
          CameraCondition(
            camera: DemoHub.garageId,
            state: 'notSeen',
            detections: [Detection.person],
            withinSeconds: 300,
          ),
        ]);
        expect(
          conditionLabel(l, sent.conditions.cameras.single, cameras),
          'Garage saw no Person in the last 5 min',
        );
        expect(sent.toJson()['conditions'], {
          'hours': sent.conditions.hours!.toJson(),
          'cameras': [
            {
              'camera': DemoHub.garageId,
              'state': 'notSeen',
              'detections': ['person'],
              'withinSeconds': 300,
            },
          ],
        });
      },
    );

    test('a state from a newer hub survives a save', () {
      const c = CameraCondition(camera: DemoHub.yardId, state: 'charging');
      expect(c.kind, isNull);
      expect(c.toJson(), {'camera': DemoHub.yardId, 'state': 'charging'});
      expect(conditionLabel(l, c, cameras), 'Backyard: other state');
      // Changing to a state without detections drops them.
      final seen = c
          .copyWith(kind: CameraIs.seen)
          .copyWith(detections: [Detection.pet]);
      expect(seen.withinSeconds, 60);
      expect(seen.copyWith(kind: CameraIs.online).toJson(), {
        'camera': DemoHub.yardId,
        'state': 'online',
      });
    });
  });

  group('the screen', () {
    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      await registerScreenDeps(prefs: await LocalPrefs.open());
      GetIt.I.registerSingleton<LocalTimeZone>(_zone);
      registerAutomations(GetIt.I);
    });
    tearDown(() => GetIt.I.reset());

    testWidgets(
      'person on the porch, then the driveway, while the garage is offline',
      (tester) async {
        tester.view
          ..physicalSize = const Size(1170, 9000)
          ..devicePixelRatio = 3;
        addTearDown(tester.view.reset);
        final c = fresh(AutomationTemplate.personAtNight);
        addTearDown(c.close);
        await tester.pumpWidget(
          themedApp(
            BlocProvider.value(value: c, child: const AutomationEditView()),
          ),
        );
        await c.load();
        await _frames(tester);

        // When: the porch (the front door), then the backyard.
        await tester.tap(
          find.byKey(const Key('automations.camera.${DemoHub.doorId}')),
        );
        await tester.tap(find.byKey(const Key('automations.addTrigger')));
        await _frames(tester);
        expect(find.text('Trigger'), findsOneWidget, reason: 'its sheet');
        await tester.tap(
          find.byKey(const Key('triggerSheet.camera.${DemoHub.yardId}')),
        );
        await tester.tap(find.byKey(const Key('triggerSheet.done')));
        await _frames(tester);
        expect(find.byKey(const Key('automations.match')), findsOneWidget);
        expect(find.text('First'), findsOneWidget);
        expect(find.text('Then'), findsWidgets);
        await tester.tap(find.byKey(const Key('automations.within.10')));
        await _frames(tester);

        // If: the garage is offline.
        await tester.tap(find.byKey(const Key('automations.addCondition')));
        await _frames(tester);
        await tester.tap(
          find.byKey(const Key('conditionSheet.camera.${DemoHub.garageId}')),
        );
        await tester.tap(find.byKey(const Key('conditionSheet.state.offline')));
        await tester.tap(find.byKey(const Key('conditionSheet.done')));
        await _frames(tester);
        expect(find.text('Garage offline'), findsOneWidget);

        await tester.tap(find.byKey(const Key('automations.save')));
        await _frames(tester, 20);
        final sent = hub.automationWrites.single.$2 as AutomationRequest;
        expect(
          sent.trigger,
          const CombinedTrigger(
            withinSeconds: 10,
            inOrder: true,
            triggers: [
              DetectionTrigger(
                detections: [Detection.person],
                cameras: [DemoHub.doorId],
              ),
              DetectionTrigger(
                detections: [Detection.person],
                cameras: [DemoHub.yardId],
              ),
            ],
          ),
        );
        expect(sent.conditions.cameras, const [
          CameraCondition(camera: DemoHub.garageId, state: 'offline'),
        ]);

        // Removing one trigger leaves a plain one.
        await tester.tap(find.byKey(const Key('automations.removeTrigger.0')));
        await _frames(tester);
        expect(find.byKey(const Key('automations.match')), findsNothing);
        expect(
          find.byKey(const Key('automations.triggerKind')),
          findsOneWidget,
        );
      },
    );

    testWidgets('a camera condition sheet: Saw needs what it saw', (
      tester,
    ) async {
      tester.view
        ..physicalSize = const Size(1170, 9000)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      final c = fresh(AutomationTemplate.personAtNight);
      addTearDown(c.close);
      await tester.pumpWidget(
        themedApp(
          BlocProvider.value(value: c, child: const AutomationEditView()),
        ),
      );
      await c.load();
      await _frames(tester);
      await tester.tap(find.byKey(const Key('automations.addCondition')));
      await _frames(tester);
      await tester.tap(find.byKey(const Key('conditionSheet.state.seen')));
      await _frames(tester);
      final done = find.byKey(const Key('conditionSheet.done'));
      await tester.tap(done);
      await _frames(tester);
      expect(c.state.draft.conditions.cameras, isEmpty, reason: 'not yet');
      await tester.tap(find.byKey(const Key('conditionSheet.kind.vehicle')));
      await tester.pump();
      await tester.tap(find.byKey(const Key('conditionSheet.within.300')));
      await tester.pump();
      await tester.tap(done);
      await _frames(tester);
      expect(c.state.draft.conditions.cameras, const [
        CameraCondition(
          camera: DemoHub.livingId,
          state: 'seen',
          detections: [Detection.vehicle],
          withinSeconds: 300,
        ),
      ]);
      expect(
        find.text('Living Room saw Vehicle in the last 5 min'),
        findsOneWidget,
      );
      await tester.tap(find.byKey(const Key('automations.removeCondition.0')));
      await _frames(tester);
      expect(c.state.draft.conditions.cameras, isEmpty);
    });
  });
}

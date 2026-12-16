import 'dart:async';

import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/hub/demo_automations.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/automations/automations_module.dart';
import 'package:camstead/features/automations/automations_routes.dart';
import 'package:camstead/features/automations/domain/automation_templates.dart';
import 'package:camstead/features/automations/presentation/cubit/automation_edit_cubit.dart';
import 'package:camstead/features/automations/presentation/cubit/automations_cubit.dart';
import 'package:camstead/features/automations/presentation/screens/automation_edit_screen.dart';
import 'package:camstead/features/automations/presentation/screens/automations_screen.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/camera_settings_screen.dart';
import 'package:camstead/features/history/presentation/widgets/clip_card.dart';
import 'package:camstead/features/timelapse/presentation/cubit/timelapse_cubit.dart';
import 'package:camstead/features/timelapse/presentation/screens/timelapse_screen.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

const _zone = LocalTimeZone('Europe/Paris');

Future<void> frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

void main() {
  late FakeHubRepository hub;
  final l = lookupAppLocalizations(const Locale('en'));

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    GetIt.I.registerSingleton<LocalTimeZone>(_zone);
    registerAutomations(GetIt.I);
    hub = fakeHub();
  });
  tearDown(() => GetIt.I.reset());

  void phoneView(WidgetTester tester, {double height = 4200}) {
    tester.view
      ..physicalSize = Size(1170, height)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
  }

  Widget list(AutomationsCubit c, {bool phone = false}) => themedApp(
    BlocProvider.value(
      value: c,
      child: AutomationsView(phone: phone),
    ),
  );

  Widget editor(AutomationEditCubit c) => themedApp(
    BlocProvider.value(value: c, child: const AutomationEditView()),
  );

  testWidgets('each rule says what sets it off, when it ran, and switches', (
    tester,
  ) async {
    phoneView(tester);
    final c = AutomationsCubit(hub, timeZone: _zone);
    addTearDown(c.close);
    await tester.pumpWidget(list(c));
    await c.load();
    await frames(tester);
    expect(find.text('Person at night'), findsOneWidget);
    expect(find.text('Person · Any camera'), findsOneWidget);
    expect(find.text('Everyone left'), findsWidgets);
    expect(find.text('Doorbell · Front Door'), findsOneWidget);
    // The doorbell's webhook timed out last time.
    final ran = tester.widget<Text>(
      find.byKey(const Key('automations.ran.${DemoAutomations.doorbellId}')),
    );
    expect(ran.data, startsWith('Failed'));
    expect(find.byKey(const Key('automations.phoneNote')), findsNothing);
    await tester.tap(
      find.byKey(const Key('automations.switch.${DemoAutomations.doorbellId}')),
    );
    await frames(tester);
    expect(c.state.automations.last.enabled, isTrue);
  });

  testWidgets('Phone only says it runs while the app is open', (tester) async {
    phoneView(tester);
    final c = AutomationsCubit(hub, timeZone: _zone);
    addTearDown(c.close);
    await tester.pumpWidget(list(c, phone: true));
    await c.load();
    await frames(tester);
    expect(find.text('Runs only while Camstead is open'), findsOneWidget);
    // Its info: a hub runs the rules all the time.
    await tester.tap(find.byKey(const Key('automations.phoneNote.info')));
    await frames(tester);
    expect(
      find.text('A hub runs your rules with the app closed.'),
      findsOneWidget,
    );
    expect(find.byKey(const Key('needsHub.card')), findsNothing);
    expect(find.byKey(const Key('needsHub.pair')), findsOneWidget);
  });

  testWidgets('no rules yet: three templates, one tap from the builder', (
    tester,
  ) async {
    phoneView(tester);
    for (final a in (await hub.automations()).valueOrNull!.automations) {
      await hub.deleteAutomation(a.id);
    }
    AutomationEditArgs? opened;
    final router = GoRouter(
      initialLocation: AutomationsPaths.list,
      routes: [
        GoRoute(
          path: AutomationsPaths.list,
          builder: (context, state) => BlocProvider(
            create: (_) {
              final c = AutomationsCubit(hub, timeZone: _zone);
              unawaited(c.load());
              return c;
            },
            child: const AutomationsView(),
          ),
        ),
        GoRoute(
          path: AutomationsPaths.edit,
          builder: (context, state) {
            opened = state.extra! as AutomationEditArgs;
            return const SizedBox();
          },
        ),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(themedRouterApp(router));
    await frames(tester);
    expect(find.byKey(const Key('automations.empty')), findsOneWidget);
    for (final tpl in quickTemplates) {
      expect(find.byKey(Key('automations.quick.${tpl.name}')), findsOneWidget);
    }
    expect(
      find.byKey(const Key('automations.quick.blank')),
      findsNothing,
      reason: 'three, not the whole sheet',
    );
    await tester.tap(find.byKey(const Key('automations.quick.everyoneLeft')));
    await frames(tester);
    expect(opened?.draft.name, 'Everyone left');
    // Add still has them all.
    router.pop();
    await frames(tester);
    await tester.tap(find.byKey(const Key('automations.addEmpty')));
    await frames(tester);
    expect(find.byKey(const Key('automations.template.blank')), findsOneWidget);
  });

  testWidgets('Add starts from a template and opens the builder', (
    tester,
  ) async {
    phoneView(tester);
    final router = GoRouter(
      initialLocation: AutomationsPaths.list,
      routes: [
        GoRoute(
          path: AutomationsPaths.list,
          builder: (context, state) => BlocProvider(
            create: (_) {
              final c = AutomationsCubit(hub, timeZone: _zone);
              unawaited(c.load());
              return c;
            },
            child: const AutomationsView(),
          ),
        ),
        GoRoute(
          path: AutomationsPaths.edit,
          builder: (context, state) => BlocProvider(
            create: (_) {
              final c = AutomationEditCubit(
                hub,
                args: state.extra! as AutomationEditArgs,
                timeZone: _zone,
              );
              unawaited(c.load());
              return c;
            },
            child: const AutomationEditView(),
          ),
        ),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(themedRouterApp(router));
    await frames(tester);
    await tester.tap(find.byKey(const Key('automations.add')));
    await frames(tester);
    expect(find.text('Start from'), findsOneWidget);
    await tester.tap(
      find.byKey(const Key('automations.template.everyoneLeft')),
    );
    await frames(tester);
    expect(find.text('New automation'), findsOneWidget);
    expect(find.text('Privacy off'), findsOneWidget);
    expect(find.text('Every camera'), findsOneWidget);
    // Saved and back: the list has it.
    await tester.tap(find.byKey(const Key('automations.save')));
    await frames(tester);
    expect(hub.automationWrites, hasLength(1));
    router.pop();
    await frames(tester);
    expect(find.byKey(const Key('automations.list')), findsOneWidget);
    expect(find.text('Everyone left'), findsWidgets);
    final rules = (await hub.automations()).valueOrNull!.automations;
    expect(rules, hasLength(4));
  });

  testWidgets('the builder: When, If, Then, Save and Test', (tester) async {
    phoneView(tester, height: 9000);
    final c = AutomationEditCubit(
      hub,
      args: AutomationEditArgs(
        draft: templateRequest(
          AutomationTemplate.personAtNight,
          name: 'Person at night',
          timeZone: 'Europe/Paris',
        ),
      ),
      timeZone: _zone,
    );
    addTearDown(c.close);
    await tester.pumpWidget(editor(c));
    await c.load();
    await frames(tester);
    expect(find.text('When'), findsOneWidget);
    expect(find.text('If'), findsOneWidget);
    expect(find.text('Then'), findsOneWidget);
    await tester.tap(find.byKey(const Key('automations.kind.visitor')));
    await tester.tap(
      find.byKey(const Key('automations.camera.${DemoHub.doorId}')),
    );
    await tester.tap(find.byKey(const Key('automations.ifMode.away')));
    await frames(tester);
    final t = c.state.draft.trigger as DetectionTrigger;
    expect(t.detections, [Detection.person, Detection.visitor]);
    expect(t.cameras, [DemoHub.doorId]);
    expect(c.state.draft.conditions.mode, HubMode.away);
    // The hours: every night, from the template.
    expect(find.byKey(const Key('automations.days')), findsOneWidget);

    // Add step: email and MQTT say why they can't.
    await tester.tap(find.byKey(const Key('automations.addStep')));
    await frames(tester);
    expect(find.text('Set up Settings → Email first'), findsOneWidget);
    expect(find.text('The hub has no MQTT bridge'), findsOneWidget);
    await tester.tap(find.byKey(const Key('automations.addStep.email')));
    await frames(tester);
    expect(find.text('Add a step'), findsOneWidget, reason: 'still open');
    // The siren is marked loud, and opens its options.
    await tester.tap(find.byKey(const Key('automations.addStep.siren')));
    await frames(tester);
    expect(find.byKey(const Key('automations.stepHint.siren')), findsOneWidget);
    await tester.tap(find.byKey(const Key('automations.stepSeconds.5')));
    await tester.tap(find.byKey(const Key('automations.stepDone')));
    await frames(tester);
    expect(
      c.state.draft.actions.last.action,
      const SirenAction(camera: triggerCamera, seconds: 5),
    );
    expect(find.textContaining('Loud'), findsWidgets);

    await tester.tap(find.byKey(const Key('automations.test')));
    await frames(tester, 20);
    expect(find.text('Test results'), findsOneWidget);
    expect(find.text('Never in a test'), findsOneWidget);
    expect(find.text('Skipped'), findsOneWidget);
    expect(c.state.isNew, isFalse, reason: 'saved before the test');
    await tester.tap(find.byKey(const Key('automations.resultsDone')));
    await frames(tester);
    // Remove the siren again.
    await tester.tap(find.byKey(const Key('automations.removeStep.2')));
    await frames(tester);
    expect(c.state.draft.actions.map((s) => s.action.kind), ['light', 'push']);
    expect(c.state.dirty, isTrue);
  });

  testWidgets('a webhook keeps its secret write-only', (tester) async {
    phoneView(tester, height: 9000);
    final rule = DemoAutomations.rules(testNow).last;
    final c = AutomationEditCubit(
      hub,
      args: AutomationEditArgs.edit(rule),
      timeZone: _zone,
    );
    addTearDown(c.close);
    await tester.pumpWidget(editor(c));
    await c.load();
    await frames(tester);
    expect(find.text('Edit automation'), findsOneWidget);
    await tester.tap(find.byKey(const Key('automations.step.1')));
    await frames(tester);
    expect(find.text('Saved'), findsOneWidget);
    await tester.tap(find.byKey(const Key('automations.webhookSecret')));
    await frames(tester);
    await tester.enterText(
      find.byKey(const Key('automations.webhookSecretField')),
      'new-secret',
    );
    await tester.tap(find.byKey(const Key('automations.textDone')));
    await frames(tester);
    await tester.tap(find.byKey(const Key('automations.stepDone')));
    await frames(tester);
    final hook = c.state.draft.actions[1].action as WebhookAction;
    expect(hook.secret, 'new-secret');
    await tester.tap(find.byKey(const Key('automations.save')));
    await frames(tester);
    final saved = c.state.draft.actions[1].action as WebhookAction;
    expect((saved.secret, saved.hasSecret), (null, true));
    // Delete asks first.
    await tester.tap(find.byKey(const Key('automations.delete')));
    await frames(tester);
    expect(find.text('Delete automation?'), findsOneWidget);
  });

  group('time lapse', () {
    Widget view(TimelapseCubit c, {bool phone = false}) => themedApp(
      BlocProvider.value(
        value: c,
        child: TimelapseView(cameraName: 'Front Door', phone: phone),
      ),
    );

    testWidgets('start, the settings, and stop', (tester) async {
      phoneView(tester);
      final c = TimelapseCubit(hub, cameraId: DemoHub.doorId, timeZone: _zone);
      addTearDown(c.close);
      await tester.pumpWidget(view(c));
      await c.load();
      await frames(tester);
      expect(find.text('Not running'), findsOneWidget);
      expect(find.text('360 frames · plays 12 s'), findsOneWidget);
      await tester.tap(find.byKey(const Key('timelapse.interval.60')));
      await tester.tap(find.byKey(const Key('timelapse.span.480')));
      await tester.tap(find.byKey(const Key('timelapse.fps.24')));
      await tester.tap(find.byKey(const Key('timelapse.stream.main')));
      await frames(tester);
      expect(c.state.settings!.intervalSeconds, 60);
      expect(c.state.settings!.spanMinutes, 480);
      expect(c.state.settings!.stream, StreamKind.main);
      expect(find.text('480 frames · plays 20 s'), findsOneWidget);
      await tester.tap(find.byKey(const Key('timelapse.daily')));
      await frames(tester);
      expect(c.state.settings!.daily?.timeZone, 'Europe/Paris');
      expect(find.byKey(const Key('timelapse.dailyStart')), findsOneWidget);
      await tester.tap(find.byKey(const Key('timelapse.start')));
      await frames(tester);
      expect(c.state.running, isTrue);
      expect(
        find.text('Taking a time lapse'),
        findsNothing,
        reason: 'no frame yet',
      );
      expect(find.text('Waiting for video'), findsOneWidget);
      await tester.tap(find.byKey(const Key('timelapse.stop')));
      await frames(tester);
      expect(c.state.running, isFalse);
      expect(find.byKey(const Key('timelapse.phoneNote')), findsNothing);
    });

    testWidgets('a single-stream camera keeps Standard; Phone only says so', (
      tester,
    ) async {
      phoneView(tester);
      final c = TimelapseCubit(
        hub,
        cameraId: DemoHub.livingId,
        timeZone: _zone,
      );
      addTearDown(c.close);
      await tester.pumpWidget(view(c, phone: true));
      await c.load();
      await frames(tester);
      expect(find.text('Taking a time lapse'), findsOneWidget);
      expect(find.byKey(const Key('timelapse.stream.main')), findsNothing);
      expect(find.text('Pauses while someone watches HD'), findsOneWidget);
      expect(find.text('Runs only while Camstead is open'), findsOneWidget);
      await tester.tap(find.byKey(const Key('timelapse.phoneNote.info')));
      await frames(tester);
      expect(
        find.text('A hub keeps it going with the app closed.'),
        findsOneWidget,
      );
    });
  });

  testWidgets('Camera settings has a Time lapse row for owners', (
    tester,
  ) async {
    phoneView(tester, height: 9000);
    final c = CameraSettingsCubit(hub, DemoHub.doorId);
    addTearDown(c.close);
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(value: c, child: const CameraSettingsView()),
      ),
    );
    await c.load();
    await frames(tester);
    expect(find.byKey(const Key('cameraSettings.timelapse')), findsOneWidget);
    expect(find.text('Hours in a few seconds'), findsOneWidget);
  });

  test('History calls a time lapse a time lapse', () {
    final clip = HubClip(
      id: 'tl',
      cameraId: DemoHub.livingId,
      startedAt: testNow,
      durationMs: 12000,
      sizeBytes: 1,
      kept: true,
      timelapse: true,
    );
    expect(clipKindsLabel(l, clip), 'Time lapse');
  });

  test("an automation's notice is titled with its name", () {
    final notice = PushNotice(
      hubId: DemoHub.hubId,
      notice: PushNotice.automation,
      deviceName: 'Everyone left',
      at: testNow,
    );
    expect(PushDelivery.noticeTitle(l, notice), 'Everyone left');
    expect(PushDelivery.noticeBody(l, notice, 'Home'), 'Home');
    final rejoin = PushNotice(
      hubId: DemoHub.hubId,
      notice: PushNotice.rejoined,
      deviceName: 'Pixel 9',
      at: testNow,
    );
    expect(PushDelivery.noticeBody(l, rejoin, 'Home'), 'Pixel 9 · Home');
  });
}

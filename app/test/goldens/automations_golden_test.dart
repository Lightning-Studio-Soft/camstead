import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_automations.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/demo_ptz.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/automations/presentation/cubit/automation_edit_cubit.dart';
import 'package:camstead/features/automations/presentation/cubit/automations_cubit.dart';
import 'package:camstead/features/automations/presentation/screens/automation_edit_screen.dart';
import 'package:camstead/features/automations/presentation/screens/automations_screen.dart';
import 'package:camstead/features/automations/presentation/widgets/step_sheets.dart';
import 'package:camstead/features/timelapse/presentation/cubit/timelapse_cubit.dart';
import 'package:camstead/features/timelapse/presentation/screens/timelapse_screen.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

const _zone = LocalTimeZone('Europe/Lisbon');

class _SeededList extends AutomationsCubit {
  _SeededList(super.hub, AutomationsState s) : super(timeZone: _zone) {
    emit(s);
  }
}

class _SeededEdit extends AutomationEditCubit {
  _SeededEdit(super.hub, AutomationEditState s)
    : super(
        args: AutomationEditArgs(draft: s.draft),
        timeZone: _zone,
      ) {
    emit(s);
  }
}

class _SeededTimelapse extends TimelapseCubit {
  _SeededTimelapse(super.hub, TimelapseState s)
    : super(cameraId: DemoHub.livingId, timeZone: _zone) {
    emit(s);
  }
}

/// A sheet as it sits over a screen.
Widget _sheet(String title, Widget child) => Builder(
  builder: (context) {
    final t = context.cs;
    return Scaffold(
      body: Container(
        color: t.colors.scrim.withValues(alpha: 0.45),
        alignment: Alignment.bottomCenter,
        child: Material(
          color: t.colors.surfaceRaised,
          shape: RoundedRectangleBorder(borderRadius: t.radii.sheetTopBr),
          child: Padding(
            padding: const EdgeInsets.only(top: CsSpace.s24),
            child: CsSheet(title: title, scrollable: true, child: child),
          ),
        ),
      ),
    );
  },
);

/// Automations and time lapse (ADR 0038, 0039), on the demo hub's data.
void main() {
  late FakeHubRepository hub;
  late List<Camera> cameras;
  final rules = DemoAutomations.rules(testNow);

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    hub = fakeHub();
    cameras = (await hub.cameras()).valueOrNull!;
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'automations',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 760),
      providers: [
        BlocProvider<AutomationsCubit>(
          create: (_) => _SeededList(
            hub,
            AutomationsState(
              loading: false,
              list: AutomationList(automations: rules, email: true),
              cameras: cameras,
              timeZone: 'Europe/Lisbon',
            ),
          ),
        ),
      ],
      const AutomationsView(),
    ),
  );

  screenGolden(
    'automations empty phone only',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 844),
      providers: [
        BlocProvider<AutomationsCubit>(
          create: (_) => _SeededList(
            hub,
            const AutomationsState(loading: false, list: AutomationList()),
          ),
        ),
      ],
      const AutomationsView(phone: true),
    ),
  );

  screenGolden(
    'automations templates',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      Builder(
        builder: (context) => _sheet(
          context.l10n.automationsTemplatesTitle,
          const TemplateSheet(),
        ),
      ),
    ),
  );

  // A filled rule: a person at night on the porch in Away mode, the
  // floodlight, an alert, a clip on another camera, a turn to a preset, and
  // the siren (marked loud).
  const filled = AutomationRequest(
    name: 'Person at night',
    trigger: DetectionTrigger(
      detections: [Detection.person, Detection.visitor],
      cameras: [DemoHub.doorId],
    ),
    conditions: AutomationConditions(
      mode: HubMode.away,
      hours: DemoAutomations.nights,
    ),
    cooldownSeconds: 300,
    actions: [
      AutomationStep(LightAction(camera: DemoHub.yardId)),
      AutomationStep(PushAction()),
      AutomationStep(RecordAction(camera: DemoHub.livingId)),
      AutomationStep(
        PresetAction(camera: DemoHub.livingId, preset: 0),
        delaySeconds: 5,
      ),
      AutomationStep(SirenAction(camera: DemoHub.yardId)),
    ],
  );

  screenGolden(
    'automation edit',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1900),
      providers: [
        BlocProvider<AutomationEditCubit>(
          create: (_) => _SeededEdit(
            hub,
            AutomationEditState(
              draft: filled,
              id: DemoAutomations.personId,
              saved: filled,
              cameras: cameras,
              presets: {
                DemoHub.livingId: demoPresets(DemoHub.livingId).presets,
              },
              email: true,
            ),
          ),
        ),
      ],
      const AutomationEditView(),
    ),
  );

  // Automations v2 (ADR 0042): a person on the porch, then in the backyard,
  // within 30 s, while the living room is private and the garden saw no
  // car lately.
  const combined = AutomationRequest(
    name: 'Someone walks up',
    trigger: CombinedTrigger(
      withinSeconds: 30,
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
    conditions: AutomationConditions(
      cameras: [
        CameraCondition(camera: DemoHub.livingId, state: 'privacyOn'),
        CameraCondition(
          camera: DemoHub.garageId,
          state: 'notSeen',
          detections: [Detection.vehicle],
          withinSeconds: 300,
        ),
      ],
    ),
    cooldownSeconds: 120,
    actions: [
      AutomationStep(PushAction()),
      AutomationStep(RecordAction(camera: triggerCamera)),
    ],
  );

  screenGolden(
    'automation edit combined',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1900),
      providers: [
        BlocProvider<AutomationEditCubit>(
          create: (_) => _SeededEdit(
            hub,
            AutomationEditState(draft: combined, cameras: cameras, email: true),
          ),
        ),
      ],
      const AutomationEditView(),
    ),
  );

  screenGolden(
    'automations add step',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      Builder(
        builder: (context) => _sheet(
          context.l10n.automationsStepsTitle,
          const AddStepSheet(mqtt: false, email: true),
        ),
      ),
    ),
  );

  screenGolden(
    'automations test results',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 700),
      Builder(
        builder: (context) => _sheet(
          context.l10n.automationsTestTitle,
          TestResultSheet(run: DemoAutomations.testRun(filled, testNow)),
        ),
      ),
    ),
  );

  final living = cameraById(DemoHub.livingId);
  final yard = cameraById(DemoHub.yardId);

  screenGolden(
    'timelapse running',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      providers: [
        BlocProvider<TimelapseCubit>(
          create: (_) => _SeededTimelapse(
            hub,
            TimelapseState(
              loading: false,
              timelapse: DemoAutomations.timelapse(living, testNow),
            ),
          ),
        ),
      ],
      const TimelapseView(cameraName: 'Living Room'),
    ),
  );

  screenGolden(
    'timelapse daily',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      providers: [
        BlocProvider<TimelapseCubit>(
          create: (_) => _SeededTimelapse(
            hub,
            TimelapseState(
              loading: false,
              timelapse: DemoAutomations.timelapse(yard, testNow),
            ),
          ),
        ),
      ],
      const TimelapseView(cameraName: 'Backyard', phone: true),
    ),
  );

  test('the goldens show the demo data', () {
    expect(rules.map((r) => r.enabled), [true, true, false]);
    expect(rules.last.lastRun!.ok, isFalse);
    expect(DemoAutomations.timelapse(living, testNow).singleStream, isTrue);
    expect(DemoAutomations.timelapse(yard, testNow).settings.daily, isNotNull);
  });
}

/// A demo camera (outside the async setup: goldens build synchronously).
Camera cameraById(String id) =>
    DemoHub.cameras(testNow).firstWhere((c) => c.id == id);

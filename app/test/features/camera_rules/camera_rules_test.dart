import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/camera_rules_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/camera_rules/presentation/cubit/camera_rules_cubit.dart';
import 'package:camstead/features/camera_rules/presentation/screens/camera_rules_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

const _refused = AppFailure(FailureKind.unknown, code: 'boom', status: 502);

/// A camera whose switch fails once the answer is lost: the cubit reloads
/// and never sends it again.
class _LostAnswerHub extends FakeHubRepository {
  _LostAnswerHub() : super(clock: testClock, bundle: DiskBundle());
  int switches = 0;

  @override
  Future<Result<CameraRules>> setCameraRule(
    String cameraId,
    int ruleId, {
    required bool enabled,
  }) async {
    switches++;
    // The camera took it, the answer never came.
    await super.setCameraRule(cameraId, ruleId, enabled: enabled);
    return const Err(_refused);
  }
}

Future<void> _frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

/// The camera's own rules (ADR 0042): listed from the camera, each with
/// its switch; owners switch, admins read.
void main() {
  group('CameraRulesCubit', () {
    blocTest<CameraRulesCubit, CameraRulesState>(
      "lists the backyard's rules and switches one on",
      build: () => CameraRulesCubit(fakeHub(), DemoHub.yardId),
      act: (c) async {
        await c.load();
        await c.setEnabled(3, enabled: true);
      },
      expect: () => [
        isA<CameraRulesState>().having((s) => s.loading, 'loading', isTrue),
        isA<CameraRulesState>()
            .having((s) => s.rules?.rules.length, 'rules', 2)
            .having((s) => s.loading, 'loading', isFalse),
        isA<CameraRulesState>().having((s) => s.pending, 'pending', {3}),
        isA<CameraRulesState>()
            .having((s) => s.pending, 'pending', isEmpty)
            .having(
              (s) => s.rules?.rules.map((r) => r.enabled).toList(),
              'enabled',
              [true, true],
            )
            .having((s) => s.effect, 'effect', CameraRulesEffect.switched),
      ],
      verify: (c) => expect(c.canSwitch, isTrue),
    );

    test('a lost answer reloads what the camera has, never resends', () async {
      final hub = _LostAnswerHub();
      final c = CameraRulesCubit(hub, DemoHub.yardId);
      addTearDown(c.close);
      await c.load();
      await c.setEnabled(0, enabled: false);
      expect(hub.switches, 1);
      expect(hub.cameraRuleWrites, [(DemoHub.yardId, 0, false)]);
      expect(c.state.effect, isNull, reason: 'the reload came after');
      expect(c.state.rules!.rules.first.enabled, isFalse, reason: 'reloaded');
      expect(c.state.pending, isEmpty);
    });

    test('admins read; the owner alone switches', () async {
      final hub = fakeHub(role: HubRole.admin);
      final c = CameraRulesCubit(hub, DemoHub.yardId);
      addTearDown(c.close);
      await c.load();
      expect(c.state.rules?.rules, hasLength(2));
      expect(c.canSwitch, isFalse);
      await c.setEnabled(3, enabled: true);
      expect(hub.cameraRuleWrites, isEmpty);
    });

    test("a camera without its own rules says it can't", () async {
      final c = CameraRulesCubit(fakeHub(), DemoHub.livingId);
      addTearDown(c.close);
      await c.load();
      expect(c.state.rules, isNull);
      expect(c.state.failure?.kind, FailureKind.unsupported);
    });
  });

  group('the page', () {
    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      await registerScreenDeps();
    });
    tearDown(GetIt.I.reset);

    testWidgets('each rule with its switch; a tap switches it', (tester) async {
      final hub = fakeHub();
      final c = CameraRulesCubit(hub, DemoHub.yardId);
      addTearDown(c.close);
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: c, child: const CameraRulesView())),
      );
      await c.load();
      await _frames(tester);
      expect(find.text('Night alarm'), findsOneWidget);
      expect(find.text('Porch light'), findsOneWidget);
      expect(find.byKey(const Key('cameraRules.notice')), findsOneWidget);
      await tester.tap(find.byKey(const Key('cameraRules.rule.3')));
      await _frames(tester);
      expect(hub.cameraRuleWrites, [(DemoHub.yardId, 3, true)]);
      final sw = tester.widget<Switch>(
        find.descendant(
          of: find.byKey(const Key('cameraRules.rule.3')),
          matching: find.byType(Switch),
        ),
      );
      expect(sw.value, isTrue);
    });

    testWidgets('an admin reads them, switches nothing', (tester) async {
      final hub = fakeHub(role: HubRole.admin);
      final c = CameraRulesCubit(hub, DemoHub.yardId);
      addTearDown(c.close);
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: c, child: const CameraRulesView())),
      );
      await c.load();
      await _frames(tester);
      expect(find.text('Only the owner switches them'), findsOneWidget);
      await tester.tap(
        find.byKey(const Key('cameraRules.rule.3')),
        warnIfMissed: false,
      );
      await _frames(tester);
      expect(hub.cameraRuleWrites, isEmpty);
    });

    testWidgets('a camera with none says so', (tester) async {
      final hub = _NoRulesHub();
      final c = CameraRulesCubit(hub, DemoHub.yardId);
      addTearDown(c.close);
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: c, child: const CameraRulesView())),
      );
      await c.load();
      await _frames(tester);
      expect(find.byKey(const Key('cameraRules.empty')), findsOneWidget);
    });
  });
}

class _NoRulesHub extends FakeHubRepository {
  _NoRulesHub() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<CameraRules>> cameraRules(String cameraId) async =>
      const Ok(CameraRules());
}

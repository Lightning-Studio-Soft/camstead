import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/cloud_ai/domain/ai_cloud.dart';
import 'package:camstead/features/cloud_ai/presentation/widgets/ai_day.dart';
import 'package:camstead/features/detection/data/tune_log.dart';
import 'package:camstead/features/detection/presentation/cubit/busy_camera_cubit.dart';
import 'package:camstead/features/detection/presentation/cubit/detection_cubit.dart';
import 'package:camstead/features/detection/presentation/cubit/tune_cubit.dart';
import 'package:camstead/features/detection/presentation/cubit/tune_result_cubit.dart';
import 'package:camstead/features/detection/presentation/screens/detection_screen.dart';
import 'package:camstead/features/detection/presentation/screens/tune_screen.dart';
import 'package:camstead/features/detection/presentation/widgets/busy_camera_row.dart';
import 'package:camstead/features/local_ai/presentation/cubit/camera_ai_cubit.dart';
import 'package:camstead/features/local_ai/presentation/screens/camera_ai_screen.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/plans/presentation/widgets/cloud_plans.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';

import '../../helpers/app_fonts.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';
import '../plans/plans_fakes.dart';

void _phone(WidgetTester tester, {double text = 1}) {
  tester.view
    ..physicalSize = const Size(390 * 3, 844 * 3)
    ..devicePixelRatio = 3;
  tester.platformDispatcher.textScaleFactorTestValue = text;
  addTearDown(tester.view.reset);
  addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
}

/// A hub whose camera won't take a new people zone.
class _RefusesPeople extends FakeHubRepository {
  _RefusesPeople() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<DetectionSettings>> setDetection(
    String cameraId,
    DetectionPatch patch,
  ) async => patch.kind == Detection.person
      ? const Err(AppFailure(FailureKind.invalidRequest))
      : await super.setDetection(cameraId, patch);
}

Future<void> _settle(WidgetTester tester) async {
  for (var i = 0; i < 8; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

Future<TuneCubit> _guide(
  WidgetTester tester,
  FakeHubRepository hub,
  String cameraId,
) async {
  final cubit = TuneCubit(hub, cameraId);
  addTearDown(cubit.close);
  await tester.runAsync(() async {
    await cubit.load();
    await Future<void>.delayed(const Duration(milliseconds: 20));
  });
  await tester.pumpWidget(
    themedApp(
      Builder(
        builder: (context) => TextButton(
          onPressed: () => Navigator.of(context).push(
            MaterialPageRoute<void>(
              builder: (_) =>
                  BlocProvider.value(value: cubit, child: const TuneView()),
            ),
          ),
          child: const Text('open'),
        ),
      ),
    ),
  );
  await tester.tap(find.text('open'));
  await _settle(tester);
  return cubit;
}

Future<void> _tap(WidgetTester tester, String key) async {
  final at = find.byKey(Key(key));
  // Below the fold: not built yet.
  if (at.evaluate().isEmpty) {
    await tester.scrollUntilVisible(
      at,
      200,
      scrollable: find.byType(Scrollable).first,
    );
  }
  await tester.ensureVisible(at);
  await _settle(tester);
  await tester.tap(at);
  await _settle(tester);
}

void main() {
  testWidgets('through the steps, skipping one, and Back', (tester) async {
    _phone(tester);
    final hub = fakeHub();
    final cubit = await _guide(tester, hub, DemoHub.livingId);
    expect(find.byKey(const Key('tune.kinds')), findsOneWidget);
    await _tap(tester, 'tune.skip');
    expect(find.byKey(const Key('tune.area')), findsOneWidget);
    // The system's Back: the step before, the guide still open.
    await tester.binding.handlePopRoute();
    await _settle(tester);
    expect(find.byKey(const Key('tune.kinds')), findsOneWidget);
    await _tap(tester, 'tune.skip');
    await _tap(tester, 'tune.skip');
    expect(find.byKey(const Key('tune.sensitivity')), findsOneWidget);
    cubit.setSensitivity(Detection.motion, 20);
    await _settle(tester);
    expect(hub.detectionWrites, isEmpty);
    await _tap(tester, 'tune.confirm');
    expect(hub.detectionWrites.single.$2.sensitivity, 20);
    expect(find.byKey(const Key('tune.done')), findsOneWidget);
    await _tap(tester, 'tune.finish');
    expect(find.byType(TuneView), findsNothing);
    expect(find.text('open'), findsOneWidget);
  });

  testWidgets('leaving with an answer not saved asks first', (tester) async {
    _phone(tester);
    final hub = fakeHub();
    final cubit = await _guide(tester, hub, DemoHub.livingId);
    cubit.setKind(Detection.pet, on: false);
    await _settle(tester);
    await tester.binding.handlePopRoute();
    await _settle(tester);
    expect(find.byKey(const Key('tune.kinds')), findsOneWidget);
    await _tap(tester, 'tune.discard');
    expect(find.byType(TuneView), findsNothing);
    expect(hub.detectionWrites, isEmpty);
  });

  group('the kinds the area is for', () {
    Finder confirm(String label) => find.descendant(
      of: find.byKey(const Key('tune.confirm')),
      matching: find.text(label),
    );

    /// A dab of the brush at [at] of the picture (0 to 1).
    Future<void> dab(WidgetTester tester, Offset at) async {
      final canvas = find.byKey(const Key('zone.canvas'));
      await tester.ensureVisible(canvas);
      await _settle(tester);
      final r = tester.getRect(canvas);
      await tester.tapAt(
        Offset(r.left + r.width * at.dx, r.top + r.height * at.dy),
      );
      await _settle(tester);
    }

    testWidgets('nothing painted: Next, and nothing saved', (tester) async {
      _phone(tester);
      final hub = fakeHub();
      await _guide(tester, hub, DemoHub.livingId);
      await _tap(tester, 'tune.skip');
      expect(find.text('Choose what, then paint where'), findsOneWidget);
      expect(confirm('Next'), findsOneWidget);
      await _tap(tester, 'tune.confirm');
      expect(find.byKey(const Key('tune.sensitivity')), findsOneWidget);
      expect(hub.detectionWrites, isEmpty);
    });

    testWidgets('one area for people, another for pets', (tester) async {
      _phone(tester);
      final hub = fakeHub();
      await _guide(tester, hub, DemoHub.livingId);
      await _tap(tester, 'tune.skip');
      await _tap(tester, 'tune.area.motion');
      await _tap(tester, 'tune.area.pet');
      await _tap(tester, 'zone.clear');
      expect(find.text('Paint some of the picture'), findsOneWidget);
      await dab(tester, const Offset(0.25, 0.5));
      await _tap(tester, 'tune.area.pet');
      await _tap(tester, 'tune.area.person');
      await _tap(tester, 'zone.clear');
      // People's is drawn, pets have none yet: not savable, and it says so.
      await _tap(tester, 'tune.area.person');
      expect(find.text('No area yet: Pets'), findsOneWidget);
      await _tap(tester, 'tune.area.person');
      await dab(tester, const Offset(0.75, 0.5));
      expect(hub.detectionWrites, isEmpty);
      expect(confirm('Save'), findsOneWidget);
      await _tap(tester, 'tune.confirm');
      final zones = {
        for (final w in hub.detectionWrites) w.$2.kind: w.$2.zone!,
      };
      expect(zones.keys, unorderedEquals([Detection.person, Detection.pet]));
      const left = 25 * 90 + 22;
      const right = 25 * 90 + 67;
      expect(zones[Detection.person]![left], '1');
      expect(zones[Detection.person]![right], '0');
      expect(zones[Detection.pet]![left], '0');
      expect(zones[Detection.pet]![right], '1');
    });

    testWidgets("one that isn't saved is named, and its area stays", (
      tester,
    ) async {
      _phone(tester);
      final hub = _RefusesPeople();
      await _guide(tester, hub, DemoHub.livingId);
      await _tap(tester, 'tune.skip');
      await _tap(tester, 'zone.all');
      await _tap(tester, 'tune.confirm');
      expect(find.text("People not saved. That didn't work"), findsOneWidget);
      expect(find.byKey(const Key('tune.area')), findsOneWidget);
      expect(confirm('Save'), findsOneWidget);
      expect(
        hub.detectionWrites.map((w) => w.$2.kind),
        unorderedEquals([Detection.motion, Detection.pet]),
      );
      await tester.pump(const Duration(seconds: 10));
    });

    testWidgets('four kinds in one row; more rows with large text', (
      tester,
    ) async {
      await tester.runAsync(loadAppFonts);
      for (final text in [1.0, 2.0]) {
        _phone(tester, text: text);
        final cubit = await _guide(tester, fakeHub(), DemoHub.yardId);
        await _tap(tester, 'tune.pet.on');
        await _tap(tester, 'tune.confirm');
        expect(cubit.state.picked, hasLength(4));
        final tops = {
          for (final t in cubit.state.withZone)
            tester.getTopLeft(find.byKey(Key('tune.area.${t.kind}'))).dy,
        };
        expect(tops.length, text == 1 ? 1 : greaterThan(1));
        await _tap(tester, 'tune.area.motion');
        expect(
          [for (final t in cubit.state.picked) t.kind],
          [Detection.person, Detection.vehicle, Detection.pet],
        );
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox());
      }
    });

    testWidgets('one zone for everything: no chips', (tester) async {
      _phone(tester);
      await _guide(tester, fakeHub(), DemoHub.doorId);
      expect(find.byKey(const Key('tune.area')), findsOneWidget);
      expect(find.byKey(const Key('tune.area.kinds')), findsNothing);
      expect(find.text('Paint where it counts'), findsOneWidget);
    });

    testWidgets('a screen reader hears each kind and if it is picked', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      _phone(tester);
      await _guide(tester, fakeHub(), DemoHub.livingId);
      await _tap(tester, 'tune.skip');
      await _tap(tester, 'tune.area.pet');
      for (final (kind, label, picked) in [
        ('person', 'People', true),
        ('pet', 'Pets', false),
        ('motion', 'Motion', true),
      ]) {
        expect(
          tester.getSemantics(find.byKey(Key('tune.area.$kind'))),
          isSemantics(
            label: label,
            isButton: true,
            isSelected: picked,
            hasTapAction: true,
          ),
        );
      }
      semantics.dispose();
    });
  });

  testWidgets('a hub from before zones says so', (tester) async {
    _phone(tester);
    await _guide(tester, fakeHub()..hubZonesRoute = false, DemoHub.doorId);
    expect(find.byKey(const Key('tune.hubUpdate')), findsOneWidget);
    expect(find.byKey(const Key('tune.confirm')), findsNothing);
  });

  testWidgets('labels and tap targets, at twice the text too', (tester) async {
    final semantics = tester.ensureSemantics();
    for (final text in [1.0, 2.0]) {
      _phone(tester, text: text);
      final hub = fakeHub()..cloudAiOn = true;
      await _guide(tester, hub, DemoHub.livingId);
      for (final step in ['kinds', 'area', 'sensitivity', 'done']) {
        expect(find.byKey(Key('tune.$step')), findsOneWidget);
        expect(tester.takeException(), isNull, reason: '$step at $text');
        await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
        await expectLater(tester, meetsGuideline(iOSTapTargetGuideline));
        if (step != 'done') await _tap(tester, 'tune.skip');
        expect(tester.takeException(), isNull, reason: '$step at $text');
      }
      await tester.pumpWidget(const SizedBox());
    }
    semantics.dispose();
  });

  group('the Detection page', () {
    Future<void> detection(
      WidgetTester tester,
      HubRepository hub, {
      TuneResult? result,
    }) async {
      _phone(tester);
      final cubit = DetectionCubit(hub, DemoHub.livingId);
      addTearDown(cubit.close);
      await tester.runAsync(cubit.load);
      await tester.pumpWidget(
        themedApp(
          MultiBlocProvider(
            providers: [
              BlocProvider<DetectionCubit>.value(value: cubit),
              if (result != null)
                BlocProvider<TuneResultCubit>(
                  create: (_) => _SeededResult(hub, result),
                ),
            ],
            child: const DetectionView(),
          ),
        ),
      );
      await _settle(tester);
    }

    testWidgets('offers the guide to the owner', (tester) async {
      await detection(tester, fakeHub());
      expect(find.byKey(const Key('detection.tune')), findsOneWidget);
      expect(find.byKey(const Key('detection.tuneResult')), findsNothing);
    });

    testWidgets('not to an admin', (tester) async {
      await detection(tester, fakeHub(role: HubRole.admin));
      expect(find.byKey(const Key('detection.tune')), findsNothing);
    });

    testWidgets('says what tuning did', (tester) async {
      await detection(
        tester,
        fakeHub(),
        result: const TuneResult(before: 285, after: 64),
      );
      final row = find.byKey(const Key('detection.tuneResult'));
      expect(row, findsOneWidget);
      expect(
        find.descendant(of: row, matching: find.textContaining('285')),
        findsOneWidget,
      );
      expect(
        find.descendant(of: row, matching: find.textContaining('64')),
        findsOneWidget,
      );
    });
  });

  testWidgets('the busy row goes when put away', (tester) async {
    _phone(tester);
    final semantics = tester.ensureSemantics();
    final hub = fakeHub()
      ..dayCounts = {
        DemoHub.doorId: {Detection.motion: 412},
      };
    final cubit = BusyCameraCubit(
      hub,
      TuneLog(hubId: hub.hubId, clock: testClock),
    );
    addTearDown(cubit.close);
    await tester.runAsync(cubit.load);
    await tester.pumpWidget(
      themedApp(
        Scaffold(
          body: BlocProvider.value(value: cubit, child: const BusyCameraView()),
        ),
      ),
    );
    expect(find.textContaining('Front Door'), findsOneWidget);
    expect(find.textContaining('412'), findsOneWidget);
    await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
    await tester.tap(find.byKey(const Key('busy.dismiss')));
    await _settle(tester);
    expect(find.byKey(const Key('busy.row')), findsNothing);
    semantics.dispose();
  });

  group('Hub AI on a camera', () {
    Future<CameraAiCubit> page(WidgetTester tester, HubRepository hub) async {
      _phone(tester);
      final cubit = CameraAiCubit(hub, DemoHub.livingId);
      addTearDown(cubit.close);
      await tester.runAsync(cubit.load);
      await tester.pumpWidget(
        themedApp(
          BlocProvider.value(value: cubit, child: const CameraAiView()),
        ),
      );
      await _settle(tester);
      return cubit;
    }

    testWidgets('what Cloud AI describes, picked by the owner', (tester) async {
      final hub = fakeHub()..cloudAiOn = true;
      final cubit = await page(tester, hub);
      await _tap(tester, 'describe.people');
      expect(hub.cameraDescribes[DemoHub.livingId], AiDescribe.people);
      expect(cubit.state.describe, AiDescribe.people);
      // Switching the AI off here keeps the choice and hides it.
      await tester.runAsync(() => cubit.set(on: false));
      await _settle(tester);
      expect(find.byKey(const Key('describe.people')), findsNothing);
      await tester.runAsync(() => cubit.set(on: true));
      expect(cubit.state.describe, AiDescribe.people);
    });

    testWidgets('an admin sees it, and cannot change it', (tester) async {
      final hub = fakeHub(role: HubRole.admin)..cloudAiOn = true;
      await page(tester, hub);
      await _tap(tester, 'describe.people');
      expect(hub.cameraDescribes, isEmpty);
    });

    testWidgets('not without Cloud AI, nor on an older hub', (tester) async {
      await page(tester, fakeHub());
      expect(find.byKey(const Key('describe.people')), findsNothing);
      await page(
        tester,
        fakeHub()
          ..cloudAiOn = true
          ..describeChoice = false,
      );
      expect(find.byKey(const Key('describe.people')), findsNothing);
    });
  });

  group("today's use", () {
    tearDown(GetIt.I.reset);

    AiUsage usage({bool full = false, DateTime? resetsAt}) => AiUsage(
      described: full ? 500 : 37,
      describedCap: 500,
      questions: 3,
      questionCap: 50,
      resetsAt: resetsAt,
      limitReached: full,
    );

    Future<void> day(
      WidgetTester tester,
      AiUsage u, {
      PlansState? plans,
    }) async {
      _phone(tester);
      if (plans != null) {
        GetIt.I.registerSingleton<PlansCubit>(SeededPlans(plans));
      }
      await tester.pumpWidget(
        themedApp(
          Scaffold(
            body: SingleChildScrollView(child: AiDay(usage: u)),
          ),
        ),
      );
      await _settle(tester);
    }

    testWidgets('out of the limit; an older cloud gives no time', (
      tester,
    ) async {
      await day(tester, usage());
      expect(find.text('37 of 500'), findsOneWidget);
      expect(find.text('3 of 50'), findsOneWidget);
      expect(find.byKey(const Key('cloudAi.resets')), findsNothing);
      expect(find.byKey(const Key('cloudAi.limit')), findsNothing);
      await day(tester, usage(resetsAt: DateTime.utc(2026, 12, 16)));
      expect(find.byKey(const Key('cloudAi.resets')), findsOneWidget);
    });

    testWidgets('at the limit: the higher plan where it is sold', (
      tester,
    ) async {
      await day(
        tester,
        usage(full: true),
        plans: plansState(entitlements: cloudAi, products: usProductsWithMax),
      );
      expect(find.byKey(const Key('cloudAi.limit')), findsOneWidget);
      expect(find.byKey(const Key('cloudAi.higherPlan')), findsOneWidget);
    });

    testWidgets('no store sells it: only the line', (tester) async {
      await day(
        tester,
        usage(full: true),
        plans: plansState(entitlements: cloudAi),
      );
      expect(find.byKey(const Key('cloudAi.limit')), findsOneWidget);
      expect(find.byKey(const Key('cloudAi.higherPlan')), findsNothing);
    });

    testWidgets('on it already: no higher plan', (tester) async {
      await day(
        tester,
        usage(full: true),
        plans: plansState(
          entitlements: cloudAiMax,
          products: usProductsWithMax,
        ),
      );
      expect(find.byKey(const Key('cloudAi.higherPlan')), findsNothing);
    });
  });

  group("Cloud AI Max's tab", () {
    Future<void> picker(WidgetTester tester, PlansState s) async {
      _phone(tester);
      await tester.pumpWidget(
        themedApp(
          Scaffold(
            body: SingleChildScrollView(
              child: BlocProvider<PlansCubit>(
                create: (_) => SeededPlans(s),
                child: CloudPlansPicker(state: s, aiOffered: true),
              ),
            ),
          ),
        ),
      );
      await _settle(tester);
    }

    testWidgets('every tab in one text size, scrolling when too wide', (
      tester,
    ) async {
      // Widths are of the real letters.
      await tester.runAsync(loadAppFonts);
      for (final width in [320.0, 390.0, 1000.0]) {
        for (final text in [1.0, 2.0]) {
          for (final tab in PlanTab.values) {
            await tester.pumpWidget(const SizedBox());
            tester.view
              ..physicalSize = Size(width, 900)
              ..devicePixelRatio = 1;
            addTearDown(tester.view.reset);
            tester.platformDispatcher.textScaleFactorTestValue = text;
            addTearDown(
              tester.platformDispatcher.clearTextScaleFactorTestValue,
            );
            await tester.pumpWidget(
              themedApp(
                Scaffold(
                  body: SingleChildScrollView(
                    child: BlocProvider<PlansCubit>(
                      create: (_) =>
                          SeededPlans(plansState(products: usProductsWithMax)),
                      child: CloudPlansPicker(
                        state: plansState(products: usProductsWithMax),
                        initial: tab,
                        aiOffered: true,
                      ),
                    ),
                  ),
                ),
              ),
            );
            await _settle(tester);
            final why = '$tab, $width wide, ${text}x';
            expect(tester.takeException(), isNull, reason: why);
            Finder at(PlanTab t) => find.byKey(Key('plans.tab.${t.name}'));
            // As drawn: a label that shrank alone would be lower.
            final heights = {
              for (final t in PlanTab.values)
                tester
                    .getRect(
                      find.descendant(of: at(t), matching: find.byType(Text)),
                    )
                    .height
                    .toStringAsFixed(2),
            };
            expect(heights, {(18 * text).toStringAsFixed(2)}, reason: why);
            // The chosen one is whole on the screen.
            final chosen = tester.getRect(at(tab));
            expect(chosen.left, greaterThanOrEqualTo(-0.5), reason: why);
            expect(chosen.right, lessThanOrEqualTo(width + 0.5), reason: why);
          }
        }
      }
    });

    testWidgets('hidden until the store sells it', (tester) async {
      await picker(tester, plansState());
      expect(find.byKey(const Key('plans.tab.ai')), findsOneWidget);
      expect(find.byKey(const Key('plans.tab.aiMax')), findsNothing);
    });

    testWidgets('sold: its limits and the price from the store', (
      tester,
    ) async {
      await picker(tester, plansState(products: usProductsWithMax));
      await _tap(tester, 'plans.tab.aiMax');
      expect(find.textContaining('2,000'), findsWidgets);
      expect(find.textContaining(r'$24.99'), findsWidgets);
    });

    testWidgets('an account on it opens there, sold or not', (tester) async {
      await picker(tester, plansState(entitlements: cloudAiMax));
      expect(find.byKey(const Key('plans.tab.aiMax')), findsOneWidget);
      expect(
        plansState(entitlements: cloudAiMax).shown.paidCloud!.tier,
        CloudTier.aiMax,
      );
    });
  });
}

class _SeededResult extends TuneResultCubit {
  _SeededResult(HubRepository hub, TuneResult r)
    : super(
        hub,
        DemoHub.livingId,
        TuneLog(hubId: hub.hubId, clock: testClock),
      ) {
    emit(r);
  }
}

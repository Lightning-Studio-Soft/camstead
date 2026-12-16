import 'dart:convert';
import 'dart:io';

import 'package:camstead/features/homes/data/plans_plus_gate.dart';
import 'package:camstead/features/homes/domain/plus_gate.dart';
import 'package:camstead/features/homes/presentation/widgets/plus.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';

import '../../helpers/themed.dart';

Entitlements _plan(String name) => Entitlements.fromJson(
  (jsonDecode(
    File('../contracts/fixtures/plans/$name').readAsStringSync(),
  ) as Map).cast<String, dynamic>(),
);

void main() {
  tearDown(GetIt.I.reset);

  test("without the app's plan, only the hub and cloud decide", () {
    const gate = PlusGate();
    expect(gate.needsPlus(PlusFeature.hubBackup, refused: true), isTrue);
    expect(gate.needsPlus(PlusFeature.hubBackup, refused: false), isFalse);
    expect(plusGate().open, isNull);
  });

  test(
    'a plan without the feature needs Plus, until the hub says it works',
    () {
      final gate = PlusGate(
        entitled: (f) => f == PlusFeature.settingsSync ? false : null,
      );
      expect(gate.needsPlus(PlusFeature.settingsSync, refused: false), isTrue);
      expect(
        gate.needsPlus(
          PlusFeature.settingsSync,
          refused: false,
          confirmed: true,
        ),
        isFalse,
        reason: "the hub's owner may be another account",
      );
      expect(gate.needsPlus(PlusFeature.alertHistory, refused: false), isFalse);
    },
  );

  group('entitlements from the plans feature', () {
    final plus = _plan('entitlements_plus.json');
    final free = _plan('entitlements_free.json');

    test('Plus includes backups, sync and history; free none', () {
      // Free keeps the last day; Plus's history is the 30 days.
      expect(free.features.alertHistoryDays, freeAlertHistoryDays);
      expect(plus.features.alertHistoryDays, plusAlertHistoryDays);
      for (final f in PlusFeature.values) {
        expect(entitledTo(plus, f), isTrue, reason: '$f');
        expect(entitledTo(free, f), isFalse, reason: '$f');
        expect(entitledTo(null, f), isNull, reason: 'not heard yet');
      }
    });

    test('a plan on hold works like free', () {
      final hold = Entitlements(
        plan: plus.plan,
        state: PlanState.hold,
        relay: plus.relay,
        features: plus.features,
      );
      expect(entitledTo(hold, PlusFeature.hubBackup), isFalse);
    });

    test('the gate reads what the plans cubit last heard', () {
      Entitlements? heard;
      final gate = plansPlusGate(() => heard);
      expect(gate.needsPlus(PlusFeature.hubBackup, refused: false), isFalse);
      heard = free;
      expect(gate.needsPlus(PlusFeature.hubBackup, refused: false), isTrue);
      heard = plus;
      expect(gate.needsPlus(PlusFeature.hubBackup, refused: false), isFalse);
      expect(gate.open, isNotNull);
    });
  });

  testWidgets('"Get Plus" shows only where the build offers Plus', (
    tester,
  ) async {
    await tester.pumpWidget(
      themedApp(const GetPlusButton(buttonKey: Key('plus'))),
    );
    expect(find.byKey(const Key('plus')), findsNothing);

    var opened = 0;
    GetIt.I.registerSingleton<PlusGate>(PlusGate(open: (_) => opened++));
    await tester.pumpWidget(
      themedApp(const GetPlusButton(buttonKey: Key('plus2'))),
    );
    await tester.tap(find.byKey(const Key('plus2')));
    expect(opened, 1);
  });
}

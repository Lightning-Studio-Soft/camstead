import 'dart:async';

import 'package:camstead/features/homes/domain/plus_gate.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/plans_routes.dart';
import 'package:go_router/go_router.dart';

/// Whether [entitlements] include [feature]: the plan must be paid now
/// (`hold`, `expired` and `refunded` work like free) and list it. Null when
/// the app hasn't heard from the cloud (signed out, not loaded).
bool? entitledTo(Entitlements? entitlements, PlusFeature feature) {
  final e = entitlements;
  if (e == null) return null;
  if (!e.isPaid) return false;
  return switch (feature) {
    PlusFeature.hubBackup => e.features.hubBackup,
    PlusFeature.settingsSync => e.features.settingsSync,
    // Free keeps a day too: this is Plus's longer history.
    PlusFeature.alertHistory =>
      e.features.alertHistoryDays > freeAlertHistoryDays,
  };
}

/// The homes screens' [PlusGate] over the plans feature: the signed-in
/// account's entitlements as the plans cubit last heard them, and "Get
/// Plus" opening Settings → Plus.
PlusGate plansPlusGate(Entitlements? Function() entitlements) => PlusGate(
  entitled: (feature) => entitledTo(entitlements(), feature),
  open: (context) => unawaited(context.push(PlansPaths.plus)),
);

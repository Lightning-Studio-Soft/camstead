import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/plans/presentation/widgets/cloud_plans.dart'
    show bundleName;
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';
import 'package:intl/intl.dart';

/// "20 GB", "1 GB", "2.5 GB" (decimal, as the relay counts).
String formatGb(int bytes) {
  final gb = bytes / 1000000000;
  final whole = gb.roundToDouble() == gb;
  return '${gb.toStringAsFixed(whole ? 0 : 1)} GB';
}

/// The plan's name: "Free", "Plus", "Lifetime Plus".
/// The plan's name; a cloud bundle (ADR 0118) is named, not "Plus".
String planName(AppLocalizations l, Entitlements e) => switch (e.plan) {
  Plan.free => l.plansFree,
  Plan.plus => switch (e.paidCloud?.tier) {
    final tier? => bundleName(l, tier),
    null => l.plansPlus,
  },
  Plan.lifetime => l.plansLifetime,
};

String _date(BuildContext context, DateTime d) =>
    DateFormat.MMMd(Localizations.localeOf(context).toString())
        .format(d.toLocal());

/// One line about where the plan stands (trial, renews, grace, hold…).
String planStateLine(BuildContext context, Entitlements e) {
  final l = context.l10n;
  final at = e.expiresAt;
  String on(String Function(String) f) =>
      at == null ? l.plansStateEndedNoDate : f(_date(context, at));
  if (e.plan == Plan.free) return l.plansStateFree;
  return switch (e.state) {
    PlanState.refunded => l.plansStateRefunded,
    PlanState.hold => l.plansStateHold,
    PlanState.expired => on(l.plansStateExpired),
    PlanState.grace => switch (e.graceUntil) {
      final until? => l.plansStateGrace(_date(context, until)),
      null => l.plansStateGraceNoDate,
    },
    _ when e.plan == Plan.lifetime => l.plansStateLifetime,
    PlanState.trial => on(l.plansStateTrial),
    _ when e.renews => on(l.plansStateRenews),
    _ => on(l.plansStateEnds),
  };
}

/// The plan needs the person's attention (payment, ended).
bool planNeedsAttention(Entitlements e) =>
    e.plan != Plan.free &&
    (e.state == PlanState.grace ||
        e.state == PlanState.hold ||
        e.state == PlanState.expired ||
        e.state == PlanState.refunded);

/// The day the Founder offer ends, short. The cloud sets it at midnight
/// UTC, so it's shown in UTC (as the relay's reset day is).
String founderDate(BuildContext context, DateTime d) =>
    DateFormat.MMMd(Localizations.localeOf(context).toString())
        .format(d.toUtc());

/// Words for a failed purchase or plan call.
String plansFailureText(AppLocalizations l, AppFailure? f) => switch (f) {
  null => l.plansFailed,
  AppFailure(code: 'store') => l.plansStoreFailed,
  AppFailure(code: PlansCodes.browser) => l.plansBrowserFailed,
  AppFailure(code: PlansCodes.notSold) => l.plansUnavailable,
  AppFailure(kind: FailureKind.offline) ||
  AppFailure(kind: FailureKind.server) => l.accountOffline,
  AppFailure(status: 400) => l.plansRefused,
  _ => l.plansFailed,
};

/// Shows what a [PlansEffect] means: a toast, or the "another account"
/// sheet. Every plan screen listens with this.
/// Words [s]'s effect, unless another screen did. True when this one did.
bool showPlansEffect(BuildContext context, PlansState s) {
  final l = context.l10n;
  final cubit = context.read<PlansCubit>();
  // One screen words each outcome, however many listen.
  if (s.effect != null && !cubit.claimEffect(s.effectId)) return false;
  switch (s.effect) {
    case null:
      return false;
    case PlansEffect.purchased:
      CsToast.show(context, l.plansPurchased, kind: CsToastKind.success);
    case PlansEffect.moved:
      CsToast.show(context, l.plansMoved, kind: CsToastKind.success);
    case PlansEffect.restored:
      CsToast.show(
        context,
        l.plansRestored(s.restoredCount),
        kind: CsToastKind.success,
      );
    case PlansEffect.nothingToRestore:
      CsToast.show(context, l.plansNothingToRestore);
    case PlansEffect.pending:
      CsToast.show(context, l.plansPending, icon: CsIconsFill.hourglassMedium);
    case PlansEffect.signInFirst:
      CsToast.show(
        context,
        l.plansSignInTitle,
        actionLabel: l.plansSignIn,
        actionKey: const Key('plans.signInToast'),
        onAction: () => unawaited(context.push(AccountPaths.account)),
      );
    case PlansEffect.failed:
      final offline = s.failure?.kind == FailureKind.offline;
      CsToast.show(
        context,
        plansFailureText(l, s.failure),
        kind: offline ? CsToastKind.warning : CsToastKind.error,
        icon: offline ? CsIconsFill.wifiSlash : null,
      );
    case PlansEffect.planElsewhere:
      unawaited(showPlanElsewhere(context, s.shown.store));
    case PlansEffect.alreadyYours:
      CsToast.show(
        context,
        l.plansStripeAlreadyYours,
        actionLabel: s.stripe ? l.plansStripeManage : null,
        actionKey: const Key('plans.alreadyYours.manage'),
        onAction: s.stripe ? () => unawaited(cubit.manage()) : null,
      );
    case PlansEffect.notSold:
      CsToast.show(context, l.plansUnavailable);
    case PlansEffect.notYet:
      CsToast.show(context, l.plansStripeNotYet, icon: CsIconsFill.browser);
    case PlansEffect.refreshed:
      CsToast.show(context, l.plansStripeRefreshed, kind: CsToastKind.success);
    case PlansEffect.nothingToManage:
      CsToast.show(context, l.plansStripeNothingToManage);
    case PlansEffect.otherAccount:
      unawaited(() async {
        final move = await showCsConfirm(
          context,
          title: l.plansOtherAccountTitle,
          helper: l.plansOtherAccountHelper,
          confirmLabel: l.plansMoveHere,
          cancelLabel: l.plansNotNow,
          destructive: false,
          confirmKey: const Key('plans.moveHere'),
        );
        if (move) {
          await cubit.moveHere();
        } else {
          cubit.keepWhereItIs();
        }
      }());
  }
  return true;
}

/// "Renews in the App Store": where Plus renews, when it isn't sold here.
String planElsewhereTitle(AppLocalizations l, PlanStore? store) =>
    switch (store) {
      PlanStore.apple => l.plansElsewhereApple,
      PlanStore.google => l.plansElsewhereGoogle,
      _ => l.plansElsewhereOther,
    };

/// `409 plan_elsewhere` on a computer (ADR 0110): it renews in another
/// store, so change or cancel it there.
Future<void> showPlanElsewhere(BuildContext context, PlanStore? store) {
  final l = context.l10n;
  return showCsSheet<void>(
    context,
    title: planElsewhereTitle(l, store),
    builder: (ctx) => Column(
      key: const Key('plans.elsewhere'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          l.plansElsewhereHelper,
          style: ctx.cs.text.body.copyWith(color: ctx.cs.colors.inkMuted),
        ),
        const SizedBox(height: CsSpace.s20),
        CsButton(
          key: const Key('plans.elsewhere.done'),
          label: l.commonDone,
          onPressed: () => Navigator.of(ctx).pop(),
        ),
      ],
    ),
  );
}

/// The line under Restore (or Refresh and Manage): where the plan is
/// changed or cancelled. A phone never links to Stripe (store rules).
String plansManageText(AppLocalizations l, PlansState s) {
  final store = s.shown.isPaid ? s.shown.store : null;
  if (s.stripe) {
    return switch (store) {
      PlanStore.apple => l.plansManageAppStore,
      PlanStore.google => l.plansManageGooglePlay,
      _ => l.plansStripeFootnote,
    };
  }
  return store == PlanStore.stripe ? l.plansManageComputer : l.plansManage;
}

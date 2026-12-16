import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:camstead/features/plans/plans_routes.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/plans/presentation/screens/plus_screen.dart';
import 'package:camstead/features/plans/presentation/widgets/plan_widgets.dart';
import 'package:camstead/features/plans/presentation/widgets/plans_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:intl/intl.dart';

/// "Get more" when the home's relay is used up (`limited`) or nearly
/// (`warning`): a top-up, Extra relay or Plus. Resolves true once the cloud
/// confirmed a purchase (live view then tries again).
Future<bool> showGetMoreSheet(
  BuildContext context, {
  RelayStatus? relay,
}) async {
  final cubit = GetIt.I<PlansCubit>();
  unawaited(cubit.load());
  final bought = await showCsSheet<bool>(
    context,
    title: context.l10n.plansGetMoreTitle,
    scrollable: true,
    builder: (ctx) => BlocProvider.value(
      value: cubit,
      child: GetMoreView(relay: relay),
    ),
  );
  return bought ?? false;
}

/// The sheet's content under a [PlansCubit] from the context.
class GetMoreView extends StatelessWidget {
  const GetMoreView({this.relay, super.key});

  final RelayStatus? relay;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    return BlocConsumer<PlansCubit, PlansState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) {
        showPlansEffect(context, s);
        if (s.effect == PlansEffect.purchased ||
            s.effect == PlansEffect.moved) {
          Navigator.of(context).pop(true);
        }
      },
      builder: (context, s) {
        final cubit = context.read<PlansCubit>();
        final plus = s.products[PlanProducts.plusMonthly];
        final plusNow = s.shown.isPaid && s.shown.plan != Plan.free;
        final r = relay;
        return Column(
          key: const Key('plans.getMore'),
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (r?.usedBytes != null && r?.limitBytes != null)
              Text(
                [
                  l.plansGetMoreUsed(
                    formatGb(r!.usedBytes!),
                    formatGb(r.limitBytes!),
                  ),
                  if (r.resetsAt != null)
                    l.plansGetMoreResets(
                      DateFormat.MMMd(locale).format(r.resetsAt!.toUtc()),
                    ),
                ].join(' · '),
                style: t.text.body.copyWith(color: t.colors.inkMuted),
              ),
            const SizedBox(height: CsSpace.s16),
            // Stripe Checkout open in the browser (a computer, ADR 0110).
            if (s.checkout != null) ...[
              CheckoutWaitCard(
                refreshing: s.refreshing,
                onRefresh: () => unawaited(cubit.refresh()),
                onCancel: cubit.cancelCheckout,
              ),
              const SizedBox(height: CsSpace.s12),
            ],
            if (!s.signedIn) ...[
              CsButton(
                key: const Key('plans.getMore.signIn'),
                label: l.plansSignIn,
                onPressed: () {
                  final router = GoRouter.of(context);
                  Navigator.of(context).pop(false);
                  unawaited(router.push(AccountPaths.account));
                },
              ),
              const SizedBox(height: CsSpace.s4),
              Text(
                l.plansSignInHelper,
                style: t.text.caption,
                textAlign: TextAlign.center,
              ),
              const SizedBox(height: CsSpace.s16),
            ],
            RelayOptions(
              state: s,
              extras: const [PlanProducts.extra25, PlanProducts.extra100],
            ),
            if (!plusNow) ...[
              const SizedBox(height: CsSpace.s12),
              CsGroup(
                children: [
                  CsRow(
                    key: const Key('plans.getMore.plus'),
                    icon: CsIconsFill.crown,
                    title: l.plansPlus,
                    subtitle: plus?.freeTrial ?? false
                        ? l.plansFreeMonth
                        : l.plansGetMorePlus,
                    value: plus == null
                        ? l.plansUnavailable
                        : l.plansPerMonth(plus.price),
                    trailing:
                        s.busy == PlanProducts.plusMonthly ||
                            s.checkout == PlanProducts.plusMonthly
                        ? const PlanSpinner()
                        : null,
                    showChevron: false,
                    onTap: plus == null || s.buying
                        ? null
                        : () => unawaited(cubit.buy(PlanProducts.plusMonthly)),
                  ),
                ],
              ),
            ],
            const SizedBox(height: CsSpace.s8),
            CsButton.ghost(
              key: const Key('plans.getMore.all'),
              label: l.plansSeeAll,
              expand: true,
              size: CsButtonSize.large,
              onPressed: () {
                final router = GoRouter.of(context);
                Navigator.of(context).pop(false);
                unawaited(router.push(PlansPaths.plus));
              },
            ),
            CsFootnote(l.plansGetMoreOwner),
          ],
        );
      },
    );
  }
}

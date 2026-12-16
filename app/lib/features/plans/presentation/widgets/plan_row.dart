import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/plans/plans_routes.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/plans/presentation/widgets/plans_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// A settings row with the account's plan ("Plus"), opening Settings →
/// Plus. A plan that needs attention (payment, ended) says why.
class PlanRow extends StatelessWidget {
  const PlanRow({required this.rowKey, this.settings = false, super.key});

  /// The row's stable key (`account.plan`, `settings.plus`).
  final Key rowKey;

  /// In the Settings list: titled "Camstead Plus" (else "Plan").
  final bool settings;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return BlocBuilder<PlansCubit, PlansState>(
      bloc: GetIt.I<PlansCubit>(),
      builder: (context, s) {
        final e = s.shown;
        return CsRow(
          key: rowKey,
          icon: CsIconsFill.crown,
          title: settings ? l.plansTitle : l.plansRowTitle,
          value: planName(l, e),
          subtitle: planNeedsAttention(e) ? planStateLine(context, e) : null,
          onTap: () => unawaited(context.push(PlansPaths.plus)),
        );
      },
    );
  }
}

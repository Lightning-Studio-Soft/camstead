import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cloud_ai/domain/ai_cloud.dart';
import 'package:camstead/features/plans/domain/ai_plans.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/plans_routes.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/plans/presentation/widgets/cloud_plans.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Today's descriptions and questions out of the plan's, and when the day
/// starts over (ADR 0123 §5). At the limit, one line says so, with the
/// higher plan only when the store sells it.
class AiDay extends StatelessWidget {
  const AiDay({required this.usage, super.key});

  final AiUsage usage;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final resets = usage.resetsAt;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (usage.limitReached)
          CsNotice(
            l.cloudAiDayLimit,
            key: const Key('cloudAi.limit'),
            icon: CsIcons.info,
          ),
        CsGroup(
          children: [
            CsRow(
              key: const Key('cloudAi.described'),
              icon: CsIconsFill.sparkle,
              title: l.cloudAiDayDescriptions,
              value: l.cloudAiDayOf(usage.described, usage.describedCap),
            ),
            CsRow(
              key: const Key('cloudAi.questions'),
              icon: CsIconsFill.chatCircleText,
              title: l.cloudAiDayQuestions,
              value: l.cloudAiDayOf(usage.questions, usage.questionCap),
            ),
          ],
        ),
        if (resets != null) ...[
          const SizedBox(height: CsSpace.s8),
          CsFootnote(
            l.cloudAiDayResets(clockTime(resets, locale)),
            key: const Key('cloudAi.resets'),
          ),
        ],
        if (usage.limitReached && GetIt.I.isRegistered<PlansCubit>())
          BlocProvider.value(
            value: GetIt.I<PlansCubit>(),
            child: const HigherAiPlan(),
          ),
      ],
    );
  }
}

/// The way to Cloud AI Max, or nothing: the store doesn't sell it, or the
/// account has it.
class HigherAiPlan extends StatefulWidget {
  const HigherAiPlan({super.key});

  @override
  State<HigherAiPlan> createState() => _HigherAiPlanState();
}

class _HigherAiPlanState extends State<HigherAiPlan> {
  @override
  void initState() {
    super.initState();
    // The store is asked when the plans load: not yet, when this page was
    // opened first.
    final plans = context.read<PlansCubit>();
    if (!plans.state.loaded) unawaited(plans.load());
  }

  @override
  Widget build(BuildContext context) {
    final s = context.watch<PlansCubit>().state;
    if (!s.sellsAiMax || s.shown.paidCloud?.tier == CloudTier.aiMax) {
      return const SizedBox.shrink();
    }
    return Padding(
      padding: const EdgeInsets.only(top: CsSpace.s16),
      child: CsGroup(
        children: [
          CsRow(
            key: const Key('cloudAi.higherPlan'),
            icon: CsIconsFill.trendUp,
            title: AiPlans.max.name,
            subtitle: context.l10n.cloudAiMoreADay(
              AiPlans.max.descriptionsPerDay,
            ),
            onTap: () =>
                unawaited(context.push(PlansPaths.plus, extra: PlanTab.aiMax)),
          ),
        ],
      ),
    );
  }
}

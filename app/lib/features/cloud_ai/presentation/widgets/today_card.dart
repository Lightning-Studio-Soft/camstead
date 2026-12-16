import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/cloud_ai/cloud_ai_routes.dart';
import 'package:camstead/features/cloud_ai/domain/ai_cloud.dart';
import 'package:camstead/features/cloud_ai/presentation/cubit/cloud_ai_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

/// History's "Today" card (ADR 0116): Cloud AI's summary of the home's day
/// and the way into Ask. Nothing when the home has no Cloud AI.
class TodayCard extends StatelessWidget {
  const TodayCard({super.key, this.top = 0});

  /// The gap above the card, only when it shows (nothing takes space when
  /// Cloud AI is off).
  final double top;

  @override
  Widget build(BuildContext context) {
    final s = context.watch<CloudAiCubit?>()?.state;
    if (s == null || !s.active) return const SizedBox.shrink();
    final t = context.cs;
    final l = context.l10n;
    final summary = s.summary;
    final text = switch (summary?.state) {
      SummaryState.ready when summary?.text != null => summary!.text!,
      SummaryState.pending => l.cloudAiTodayPending,
      _ => l.cloudAiTodayNone,
    };
    final ready = summary?.state == SummaryState.ready;
    return Padding(
      padding: EdgeInsets.only(top: top),
      child: CsEntrance(
        child: CsCard(
          key: const Key('cloudAi.today'),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Icon(CsIconsFill.sparkle, size: 18, color: t.colors.primary),
                  const SizedBox(width: CsSpace.s6),
                  Expanded(
                    child: Text(
                      [
                        l.cloudAiToday,
                        if (ready && summary!.events > 0)
                          l.cloudAiTodayEvents(summary.events),
                      ].join(' · '),
                      style: t.text.label,
                    ),
                  ),
                ],
              ),
              const SizedBox(height: CsSpace.s8),
              Text(
                text,
                key: const Key('cloudAi.today.text'),
                style: ready
                    ? t.text.body
                    : t.text.body.copyWith(color: t.colors.inkMuted),
              ),
              const SizedBox(height: CsSpace.s12),
              CsButton.secondary(
                key: const Key('cloudAi.today.ask'),
                label: l.cloudAiAsk,
                icon: CsIconsFill.chatCircleText,
                size: CsButtonSize.compact,
                expand: false,
                onPressed: () => unawaited(
                  context.push(
                    CloudAiPaths.ask,
                    extra: s.status?.usage?.questionsLeft,
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

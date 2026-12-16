import 'dart:async';
import 'dart:math' as math;

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/homes/domain/plus_gate.dart';
import 'package:camstead/features/homes/presentation/cubit/alert_history_cubit.dart';
import 'package:camstead/features/homes/presentation/widgets/hub_link_sheet.dart';
import 'package:camstead/features/homes/presentation/widgets/plus.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

/// Settings → Hub → Alert history (owners and admins; contracts/homes.md
/// §6).
class AlertHistoryScreen extends StatelessWidget {
  const AlertHistoryScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) => GetIt.I<AlertHistoryCubit>(param1: hub)..load().ignore(),
      child: HubLinkScope(hub: hub, child: const AlertHistoryView()),
    ),
  );
}

/// A free plan's history: it keeps [days] (the last day); one line says
/// what Plus keeps, and Get Plus under it (the button under the words, for
/// large text).
class _PlusKeeps extends StatelessWidget {
  const _PlusKeeps({required this.days});
  final int days;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      key: const Key('history.lastDay'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Icon(CsIconsFill.sparkle, color: t.colors.primary),
              const SizedBox(width: CsSpace.s12),
              Expanded(
                child: Text(
                  joinDot([
                    l.homesHistoryKept(days),
                    l.homesHistoryPlusKeeps(plusAlertHistoryDays),
                  ]),
                  style: t.text.body,
                ),
              ),
            ],
          ),
          const GetPlusButton(buttonKey: Key('history.plus')),
        ],
      ),
    );
  }
}

/// The alerts the cloud kept (sealed; opened here), newest first. Under an
/// [AlertHistoryCubit].
class AlertHistoryView extends StatelessWidget {
  const AlertHistoryView({super.key});

  /// "Link the hub first", done here (the link sheet), then read again.
  static Future<void> _link(BuildContext context) async {
    final cubit = context.read<AlertHistoryCubit>();
    if (await ensureHubLinked(context) && !cubit.isClosed) await cubit.load();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final now = GetIt.I<AppClock>().now();
    final locale = Localizations.localeOf(context).toString();
    return BlocBuilder<AlertHistoryCubit, AlertHistoryState>(
      builder: (context, s) {
        // A cloud from before free history refused it (the hub's word).
        final needsPlus = s.off == HistoryOff.needsPlus;
        // Free keeps the last day (ADR 0016, amendment 2026-12-04): show
        // it, with what Plus keeps. The hub says the days once the cloud
        // has; this phone's own Plus covers the time before.
        final plusHere =
            plusGate().entitled?.call(PlusFeature.alertHistory) ?? false;
        final days = plusHere ? math.max(s.days, plusAlertHistoryDays) : s.days;
        final lastDay =
            s.off == null && days < plusAlertHistoryDays && !s.loading;
        final canGetPlus = plusGate().open != null;
        final notLinked = s.off == HistoryOff.notLinked;
        final off = notLinked
            ? l.homesLinkFirst
            : needsPlus
            ? l.homesNeedsPlus
            : null;
        Widget body;
        if (s.loading) {
          body = Padding(
            padding: const EdgeInsets.all(CsSpace.screen),
            child: CsSkeleton(height: 220, radius: t.radii.cardBr),
          );
        } else if (s.items.isEmpty) {
          body = CsEmptyState(
            key: const Key('history.empty'),
            icon: off != null ? CsIconsFill.bellSlash : CsIconsFill.bell,
            title: s.failure != null
                ? failureText(l, s.failure)
                : off ?? l.homesHistoryEmpty,
            helper: off != null
                ? l.homesHistoryOff
                : lastDay
                ? joinDot([
                    l.homesHistoryKept(days),
                    l.homesHistoryPlusKeeps(plusAlertHistoryDays),
                  ])
                : l.homesHistoryKept(days),
            actionLabel: s.failure != null
                ? l.commonRetry
                : notLinked
                ? l.homesLink
                : (needsPlus || lastDay) && canGetPlus
                ? l.homesGetPlus
                : null,
            actionKey: const Key('history.action'),
            onAction: s.failure != null
                ? () => unawaited(context.read<AlertHistoryCubit>().load())
                : notLinked
                ? () => unawaited(_link(context))
                : (needsPlus || lastDay) && canGetPlus
                ? () => plusGate().open!(context)
                : null,
          );
        } else {
          body = ListView(
            key: const Key('history.list'),
            padding: CsLayout.inset(
              context,
              const EdgeInsets.fromLTRB(
                CsSpace.screen,
                CsSpace.s8,
                CsSpace.screen,
                CsSpace.s40,
              ),
            ),
            children: [
              if (off != null) ...[
                CsCard(
                  child: Row(
                    children: [
                      Icon(CsIconsFill.bellSlash, color: t.colors.warning),
                      const SizedBox(width: CsSpace.s12),
                      Expanded(
                        child: Text(
                          joinDot([off, l.homesHistoryOff]),
                          style: t.text.body,
                        ),
                      ),
                    ],
                  ),
                ),
                if (needsPlus)
                  const GetPlusButton(buttonKey: Key('history.plus')),
                if (notLinked)
                  Padding(
                    padding: const EdgeInsets.only(top: CsSpace.s12),
                    child: CsButton(
                      key: const Key('history.link'),
                      label: l.homesLink,
                      onPressed: () => unawaited(_link(context)),
                    ),
                  ),
                const SizedBox(height: CsSpace.s16),
              ],
              if (lastDay) ...[
                _PlusKeeps(days: days),
                const SizedBox(height: CsSpace.s16),
              ],
              CsEntrance(
                child: CsGroup(
                  children: [
                    for (final i in s.items)
                      CsRow(
                        key: Key('history.item.${i.id}'),
                        icon: detectionIcon(
                          i.ring ? Detection.visitor : i.kind,
                        ),
                        // "Front Door saw someone" (2026-12-05).
                        title: kindSentence(
                          l,
                          null,
                          i.ring ? Detection.visitor : i.kind,
                          i.cameraName,
                        ),
                        value: timeAgo(l, i.at, now, locale),
                      ),
                  ],
                ),
              ),
              CsFootnote(l.homesHistoryKept(days)),
              if (s.hasMore) ...[
                const SizedBox(height: CsSpace.s12),
                Center(
                  child: CsButton.ghost(
                    key: const Key('history.more'),
                    label: l.homesMore,
                    loading: s.loadingMore,
                    onPressed: () =>
                        unawaited(context.read<AlertHistoryCubit>().more()),
                  ),
                ),
              ],
            ],
          );
        }
        return Scaffold(
          appBar: CsAppBar(title: Text(l.homesHistory)),
          body: body,
        );
      },
    );
  }
}

import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/widgets/device_icon.dart';
import 'package:camstead/features/sharing/presentation/cubit/pair_requests_cubit.dart';
import 'package:camstead/features/sharing/presentation/widgets/pair_approve_form.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

class PairRequestsScreen extends StatelessWidget {
  const PairRequestsScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<PairRequestsCubit>(param1: hub);
        unawaited(cubit.load());
        return cubit;
      },
      child: const PairRequestsView(),
    ),
  );
}

/// Phones that scanned the hub's code and wait for an owner or admin
/// (ADR 0107). A tap opens the approve sheet.
class PairRequestsView extends StatelessWidget {
  const PairRequestsView({super.key});

  Future<void> answer(BuildContext context, PairRequestInfo r) async {
    final cubit = context.read<PairRequestsCubit>();
    final s = cubit.state;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final answer = await showCsSheet<PairAnswer>(
      context,
      scrollable: true,
      title: l.pairRequestsApproveTitle(r.deviceName),
      builder: (_) => PairApproveForm(
        asked: joinDot([
          timeAgo(l, r.requestedAt, cubit.now, locale),
          if (r.away) l.pairRequestsAway,
        ]),
        draft: cubit.draft,
        roles: cubit.roles,
        cameras: s.cameras,
        groups: s.groups,
        now: cubit.now,
        timeZone: s.timeZone,
      ),
    );
    if (answer == null) return;
    final draft = answer.draft;
    await (answer.approve && draft != null
        ? cubit.approve(r, draft)
        : cubit.deny(r));
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<PairRequestsCubit>();
    final locale = Localizations.localeOf(context).toString();
    return BlocConsumer<PairRequestsCubit, PairRequestsState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => switch (s.effect) {
        PairRequestsEffect.approved => CsToast.show(
          context,
          l.pairRequestsApproved(s.effectName ?? ''),
          kind: CsToastKind.success,
        ),
        PairRequestsEffect.denied => CsToast.show(
          context,
          l.pairRequestsDenied(s.effectName ?? ''),
        ),
        PairRequestsEffect.closed => CsToast.show(
          context,
          l.pairRequestsClosed,
        ),
        PairRequestsEffect.failed => showFailure(context, s.failure),
        null => null,
      },
      builder: (context, s) {
        final requests = s.requests;
        return Scaffold(
          appBar: CsAppBar(title: Text(l.pairRequestsTitle)),
          body: s.loading && requests == null
              ? Padding(
                  padding: const EdgeInsets.all(CsSpace.screen),
                  child: CsSkeleton(height: 120, radius: t.radii.cardBr),
                )
              : requests == null
              ? CsEmptyState(
                  icon: CsIconsFill.wifiSlash,
                  title: failureText(l, s.failure),
                  actionLabel: l.commonRetry,
                  onAction: () => unawaited(cubit.load()),
                )
              : requests.isEmpty
              ? CsEmptyState.empty(
                  key: const Key('pairRequests.empty'),
                  icon: CsIconsFill.userPlus,
                  title: l.pairRequestsNone,
                )
              : ListView(
                  key: const Key('pairRequests.list'),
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
                    CsEntrance(
                      child: CsGroup(
                        children: [
                          for (final r in requests)
                            CsRow(
                              key: Key('pairRequests.${r.id}'),
                              icon: deviceIcon(r.platform),
                              title: r.deviceName,
                              subtitle: joinDot([
                                timeAgo(l, r.requestedAt, cubit.now, locale),
                                if (r.away) l.pairRequestsAway,
                              ]),
                              trailing: s.busy == r.id
                                  ? SizedBox.square(
                                      dimension: CsSpace.s20,
                                      child: CircularProgressIndicator(
                                        strokeWidth: 2.4,
                                        color: t.colors.primary,
                                      ),
                                    )
                                  : null,
                              onTap: s.busy == null
                                  ? () => unawaited(answer(context, r))
                                  : null,
                            ),
                        ],
                      ),
                    ),
                    CsFootnote(l.pairRequestsFootnote),
                  ],
                ),
        );
      },
    );
  }
}

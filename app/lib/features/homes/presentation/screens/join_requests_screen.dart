import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/presentation/cubit/join_requests_cubit.dart';
import 'package:camstead/features/sharing/domain/access_draft.dart';
import 'package:camstead/features/sharing/presentation/widgets/pair_approve_form.dart';
import 'package:camstead/features/sharing/presentation/widgets/role_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Settings → Account → Requests (contracts/homes.md §3).
class JoinRequestsScreen extends StatelessWidget {
  const JoinRequestsScreen({super.key});

  @override
  Widget build(BuildContext context) => BlocProvider(
    create: (_) => GetIt.I<JoinRequestsCubit>()..load().ignore(),
    child: const JoinRequestsView(),
  );
}

/// People asking to join this account's homes (approve, which makes an
/// invite on the hub; or deny), and this account's own requests (join once
/// approved). Under a [JoinRequestsCubit].
class JoinRequestsView extends StatelessWidget {
  const JoinRequestsView({super.key});

  String _state(AppLocalizations l, JoinState s) => switch (s) {
    JoinState.pending => l.homesStatePending,
    JoinState.approved => l.homesStateApproved,
    JoinState.denied => l.homesStateDenied,
    JoinState.expired => l.homesStateExpired,
  };

  Future<void> _answer(BuildContext context, IncomingJoinRequest r) async {
    final cubit = context.read<JoinRequestsCubit>();
    if (r.home && cubit.canApprove(r.hubId)) {
      return await _answerHome(context, r);
    }
    final answer = await showCsSheet<(bool, HubRole)>(
      context,
      title: context.l10n.homesApproveTitle(r.from),
      builder: (_) =>
          _ApproveForm(request: r, canApprove: cubit.canApprove(r.hubId)),
    );
    if (answer == null) return;
    final (approve, role) = answer;
    await (approve ? cubit.approve(r, role: role) : cubit.deny(r));
  }

  /// Someone asks to join the whole home (§2a): what an invite gives.
  Future<void> _answerHome(BuildContext context, IncomingJoinRequest r) async {
    final cubit = context.read<JoinRequestsCubit>();
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final access = await cubit.access(r);
    if (access == null || !context.mounted) return;
    final answer = await showCsSheet<PairAnswer>(
      context,
      scrollable: true,
      title: l.homesApproveTitle(r.from),
      builder: (_) => PairApproveForm(
        asked: joinDot([
          r.deviceName,
          timeAgo(l, r.createdAt, cubit.now, locale),
        ]),
        draft: AccessDraft.least(access.roles),
        roles: access.roles,
        cameras: access.cameras,
        groups: access.groups,
        now: cubit.now,
        timeZone: access.timeZone,
      ),
    );
    if (answer == null) return;
    final draft = answer.draft;
    await (answer.approve && draft != null
        ? cubit.approveHome(r, draft, groups: access.groups)
        : cubit.deny(r));
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final now = GetIt.I<AppClock>().now();
    final locale = Localizations.localeOf(context).toString();
    return BlocConsumer<JoinRequestsCubit, JoinRequestsState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => switch (s.effect) {
        JoinEffect.approved => CsToast.show(
          context,
          l.homesApproved,
          kind: CsToastKind.success,
        ),
        JoinEffect.denied => CsToast.show(context, l.homesDenied),
        JoinEffect.joined => () {
          CsToast.show(context, l.homesJoined, kind: CsToastKind.success);
          context.go(AppRoutes.cameras);
        }(),
        JoinEffect.failed => showFailure(context, s.effectFailure),
        null => null,
      },
      builder: (context, s) {
        final r = s.requests;
        final empty = r != null && r.incoming.isEmpty && r.outgoing.isEmpty;
        return Scaffold(
          appBar: CsAppBar(title: Text(l.homesRequestsTitle)),
          body: s.loading && r == null
              ? Padding(
                  padding: const EdgeInsets.all(CsSpace.screen),
                  child: CsSkeleton(height: 120, radius: t.radii.cardBr),
                )
              : r == null
              ? CsEmptyState(
                  icon: CsIconsFill.wifiSlash,
                  title: failureText(l, s.failure),
                  actionLabel: l.commonRetry,
                  onAction: () =>
                      unawaited(context.read<JoinRequestsCubit>().load()),
                )
              : empty
              ? CsEmptyState.empty(
                  icon: CsIconsFill.userPlus,
                  title: l.homesNoRequests,
                )
              : ListView(
                  key: const Key('requests.list'),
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
                    if (r.incoming.isNotEmpty) ...[
                      CsSectionHeader(title: l.homesIncoming),
                      CsEntrance(
                        child: CsGroup(
                          children: [
                            for (final i in r.incoming)
                              CsRow(
                                key: Key('requests.in.${i.id}'),
                                icon: i.home
                                    ? CsIconsFill.houseLine
                                    : CsIconsFill.userPlus,
                                title: i.cameraName,
                                subtitle: joinDot([
                                  i.from,
                                  i.deviceName,
                                  timeAgo(l, i.createdAt, now, locale),
                                ]),
                                value: _state(l, i.state),
                                trailing: s.busy == i.id
                                    ? const _Spinner()
                                    : null,
                                onTap:
                                    i.state == JoinState.pending &&
                                        s.busy == null
                                    ? () => unawaited(_answer(context, i))
                                    : null,
                              ),
                          ],
                        ),
                      ),
                    ],
                    if (r.outgoing.isNotEmpty) ...[
                      CsSectionHeader(title: l.homesOutgoing),
                      CsEntrance(
                        index: 1,
                        child: CsGroup(
                          children: [
                            for (final o in r.outgoing)
                              CsRow(
                                key: Key('requests.out.${o.id}'),
                                icon: o.home
                                    ? CsIconsFill.houseLine
                                    : CsIconsFill.videoCamera,
                                title: o.cameraName,
                                subtitle: _state(l, o.state),
                                showChevron: false,
                                trailing:
                                    o.state == JoinState.approved &&
                                        o.invite != null
                                    ? CsButton.ghost(
                                        key: Key('requests.join.${o.id}'),
                                        label: l.homesJoin,
                                        loading: s.busy == o.id,
                                        onPressed: s.busy != null
                                            ? null
                                            : () => unawaited(
                                                context
                                                    .read<JoinRequestsCubit>()
                                                    .join(o),
                                              ),
                                      )
                                    : null,
                              ),
                          ],
                        ),
                      ),
                    ],
                  ],
                ),
        );
      },
    );
  }
}

class _Spinner extends StatelessWidget {
  const _Spinner();

  @override
  Widget build(BuildContext context) => SizedBox.square(
    dimension: CsSpace.s20,
    child: CircularProgressIndicator(
      strokeWidth: 2.4,
      color: context.cs.colors.primary,
    ),
  );
}

/// Approve as viewer or member (only on a hub this phone manages), or
/// deny. Pops `(approve, role)`.
class _ApproveForm extends StatefulWidget {
  const _ApproveForm({required this.request, required this.canApprove});

  final IncomingJoinRequest request;
  final bool canApprove;

  @override
  State<_ApproveForm> createState() => _ApproveFormState();
}

class _ApproveFormState extends State<_ApproveForm> {
  HubRole _role = HubRole.viewer;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          widget.canApprove
              ? l.homesApproveHelper(widget.request.cameraName)
              : l.homesApproveElsewhere,
          style: t.text.body.copyWith(color: t.colors.inkMuted),
        ),
        const SizedBox(height: CsSpace.s16),
        if (widget.canApprove) ...[
          CsSegmented<HubRole>(
            key: const Key('requests.role'),
            segments: [
              for (final r in const [HubRole.viewer, HubRole.member])
                CsSegment(value: r, label: roleLabel(l, r)),
            ],
            selected: _role,
            onChanged: (r) => setState(() => _role = r),
          ),
          const SizedBox(height: CsSpace.s16),
          CsButton(
            key: const Key('requests.approve'),
            label: l.homesApprove,
            onPressed: () => Navigator.of(context).pop((true, _role)),
          ),
          const SizedBox(height: CsSpace.s8),
        ],
        CsButton.destructive(
          key: const Key('requests.deny'),
          label: l.homesDeny,
          onPressed: () => Navigator.of(context).pop((false, _role)),
        ),
      ],
    );
  }
}

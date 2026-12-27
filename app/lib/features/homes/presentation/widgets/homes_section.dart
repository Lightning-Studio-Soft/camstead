import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/domain/plus_gate.dart';
import 'package:camstead/features/homes/homes_paths.dart';
import 'package:camstead/features/homes/presentation/cubit/ask_home_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/homes_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/settings_sync_cubit.dart';
import 'package:camstead/features/homes/presentation/widgets/ask_home_section.dart';
import 'package:camstead/features/homes/presentation/widgets/plus.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

/// "Your homes": the account's linked hubs, which are on this phone, and
/// Rejoin for the others (it needs the home network; contracts/homes.md
/// §2). With none, the homes on this Wi-Fi to ask to join, when the page has
/// an [AskHomeCubit]. Under a [HomesCubit].
class HomesSection extends StatelessWidget {
  const HomesSection({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return BlocBuilder<HomesCubit, HomesState>(
      builder: (context, s) {
        final homes = s.homes;
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            CsSectionHeader(title: l.homesTitle),
            if (homes == null && s.failure != null)
              CsFootnote(l.homesFailed)
            else if (homes == null)
              const CsGroup(children: [_RowSkeleton()])
            else if (homes.isEmpty) ...[
              CsFootnote(l.homesEmpty),
              if (context.read<AskHomeCubit?>() != null) const AskHomeSection(),
            ] else
              CsGroup(
                children: [for (final h in homes) _HomeRow(home: h, state: s)],
              ),
          ],
        );
      },
    );
  }
}

class _HomeRow extends StatelessWidget {
  const _HomeRow({required this.home, required this.state});

  final Home home;
  final HomesState state;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final paired = state.paired.contains(home.hubId);
    final notHome = state.notHome.contains(home.hubId);
    final busy = state.rejoining == home.hubId;
    return CsRow(
      key: Key('homes.home.${home.hubId}'),
      icon: CsIconsFill.houseLine,
      title: home.name,
      subtitle: paired
          ? l.homesOnPhone
          : notHome
          ? l.homesNotHome
          : l.homesNotOnPhone,
      showChevron: false,
      trailing: paired
          ? Icon(CsIconsFill.checkCircle, color: context.cs.colors.success)
          : CsButton.ghost(
              key: Key('homes.rejoin.${home.hubId}'),
              label: notHome ? l.commonRetry : l.homesRejoin,
              loading: busy,
              onPressed: state.rejoining != null
                  ? null
                  : () => unawaited(context.read<HomesCubit>().rejoin(home)),
            ),
    );
  }
}

/// Requests (with how many wait) and settings sync, under the account.
/// Under a [HomesCubit] and a [SettingsSyncCubit].
class AccountHomesRows extends StatelessWidget {
  const AccountHomesRows({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final incoming = context.select<HomesCubit, int>((c) => c.state.incoming);
    final sync = context.watch<SettingsSyncCubit>().state;
    final gate = plusGate();
    final needsPlus = gate.needsPlus(
      PlusFeature.settingsSync,
      refused: sync.needsPlus,
      confirmed: sync.enabled && sync.revision > 0,
    );
    return CsGroup(
      children: [
        CsRow(
          key: const Key('account.requests'),
          icon: CsIconsFill.userPlus,
          title: l.homesRequests,
          value: incoming == 0 ? null : l.homesRequestsWaiting(incoming),
          onTap: () => unawaited(() async {
            final homes = context.read<HomesCubit>();
            await context.push(HomesPaths.requests);
            await homes.load();
          }()),
        ),
        CsSwitchRow(
          key: const Key('account.sync'),
          icon: CsIconsFill.arrowsClockwise,
          title: l.homesSync,
          subtitle: needsPlus ? l.homesNeedsPlus : l.homesSyncHelper,
          value: sync.enabled,
          onChanged: sync.busy
              ? null
              : (on) => unawaited(
                  context.read<SettingsSyncCubit>().setEnabled(on: on),
                ),
        ),
        if (needsPlus && gate.open != null)
          CsRow(
            key: const Key('account.plus'),
            icon: CsIconsFill.sparkle,
            title: l.homesGetPlus,
            onTap: () => gate.open!(context),
          ),
      ],
    );
  }
}

/// A rejoined home opens; a refusal says why.
class HomesListener extends StatelessWidget {
  const HomesListener({required this.child, super.key});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return BlocListener<HomesCubit, HomesState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) {
        switch (s.effect) {
          case HomesEffect.rejoined:
            CsToast.show(
              context,
              s.rejoinedAs == HubRole.owner
                  ? l.homesRejoined
                  : l.homesRejoinedMember,
              kind: CsToastKind.success,
            );
            context.go(AppRoutes.cameras);
          case HomesEffect.failed:
            showFailure(context, s.effectFailure);
          case null:
            break;
        }
      },
      child: child,
    );
  }
}

class _RowSkeleton extends StatelessWidget {
  const _RowSkeleton();

  @override
  Widget build(BuildContext context) => const Padding(
    padding: EdgeInsets.symmetric(
      horizontal: CsSpace.s16,
      vertical: CsSpace.s16,
    ),
    child: Row(
      children: [
        CsSkeleton(width: 24, height: 24, circle: true),
        SizedBox(width: CsSpace.s12),
        Expanded(child: CsSkeleton(height: 16)),
      ],
    ),
  );
}

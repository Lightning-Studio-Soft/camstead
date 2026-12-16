import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/homes/homes_paths.dart';
import 'package:camstead/features/homes/presentation/cubit/account_link_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

/// Settings → Hub → Account (owner): the hub's link to the signed-in
/// account (contracts/homes.md §1). Under an [AccountLinkCubit]. Hidden
/// when the hub can't reach Camstead cloud (`--no-cloud`).
class HubAccountRow extends StatelessWidget {
  const HubAccountRow({super.key});

  Future<void> _tap(BuildContext context, AccountLinkState s) async {
    final l = context.l10n;
    final cubit = context.read<AccountLinkCubit>();
    final linked = s.linked;
    final ok = await showCsConfirm(
      context,
      title: linked ? l.homesUnlinkTitle : l.homesLinkTitle,
      helper: linked ? l.homesUnlinkHelper : l.homesLinkHelper,
      confirmLabel: linked ? l.homesUnlink : l.homesLink,
      cancelLabel: l.commonCancel,
      destructive: linked,
      confirmKey: const Key('hub.accountConfirm'),
    );
    if (!ok) return;
    await (linked ? cubit.unlink() : cubit.link());
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return BlocConsumer<AccountLinkCubit, AccountLinkState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) {
        switch (s.effect) {
          case AccountLinkEffect.linked:
            CsToast.show(context, l.homesLinked, kind: CsToastKind.success);
          case AccountLinkEffect.unlinked:
            CsToast.show(context, l.homesUnlinked);
          case AccountLinkEffect.needsSignIn:
            CsToast.show(context, l.homesSignInFirst);
            unawaited(context.push(AccountPaths.account));
          case AccountLinkEffect.failed:
            showFailure(context, s.failure);
          case null:
            break;
        }
      },
      builder: (context, s) {
        if (s.link?.available == false) return const SizedBox.shrink();
        return CsRow(
          key: const Key('hub.account'),
          icon: CsIconsFill.userCircleCheck,
          title: l.homesAccount,
          value: s.loading
              ? null
              : s.linked
              ? s.link?.email ?? l.homesLinked
              : l.homesNotLinked,
          trailing: s.busy
              ? SizedBox.square(
                  dimension: CsSpace.s20,
                  child: CircularProgressIndicator(
                    strokeWidth: 2.4,
                    color: context.cs.colors.primary,
                  ),
                )
              : null,
          onTap: s.loading || s.busy || s.link == null
              ? null
              : () => unawaited(_tap(context, s)),
        );
      },
    );
  }
}

/// Settings → Hub → Backup (owner).
class HubBackupRow extends StatelessWidget {
  const HubBackupRow({super.key});

  @override
  Widget build(BuildContext context) => CsRow(
    key: const Key('hub.backup'),
    icon: CsIconsFill.cloudArrowUp,
    title: context.l10n.homesBackup,
    onTap: () => unawaited(context.push(HomesPaths.backup)),
  );
}

/// Settings → Hub → Alert history (owners and admins).
class HubHistoryRow extends StatelessWidget {
  const HubHistoryRow({super.key});

  @override
  Widget build(BuildContext context) => CsRow(
    key: const Key('hub.history'),
    icon: CsIconsFill.bellSimpleRinging,
    title: context.l10n.homesHistory,
    onTap: () => unawaited(context.push(HomesPaths.history)),
  );
}

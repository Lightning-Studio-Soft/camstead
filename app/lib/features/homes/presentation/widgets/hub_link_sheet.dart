import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/homes/presentation/cubit/hub_link_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Gives [child] a [HubLinkCubit] for [hub] (a [HubLinkCard] and
/// [ensureHubLinked] read it). The demo needs no account: no cubit.
class HubLinkScope extends StatelessWidget {
  const HubLinkScope({required this.hub, required this.child, super.key});

  final HubRepository hub;
  final Widget child;

  static bool offers(HubRepository hub) =>
      !hub.isDemo && GetIt.I.isRegistered<HubLinkCubit>();

  @override
  Widget build(BuildContext context) => !offers(hub)
      ? child
      : BlocProvider<HubLinkCubit>(
          create: (_) {
            final cubit = GetIt.I<HubLinkCubit>(param1: hub);
            unawaited(cubit.check());
            return cubit;
          },
          child: child,
        );
}

/// Whether the hub is the signed-in account's. When it isn't, offers the
/// link right here (whose account, one button) so the person goes on with
/// what they were doing. True once it's linked. Nothing is linked without
/// the button. Uses the page's [HubLinkCubit]; without one ([hub] given) it
/// makes its own.
Future<bool> ensureHubLinked(BuildContext context, {HubRepository? hub}) async {
  final page = context.read<HubLinkCubit?>();
  if (page == null && (hub == null || !HubLinkScope.offers(hub))) return false;
  final cubit = page ?? GetIt.I<HubLinkCubit>(param1: hub);
  try {
    await cubit.check();
    if (cubit.isClosed || !context.mounted) return false;
    if (cubit.state.owned) return true;
    return await showLinkHubSheet(context, cubit);
  } finally {
    if (page == null) await cubit.close();
  }
}

/// The sheet for [cubit]'s state. True when the hub got linked.
Future<bool> showLinkHubSheet(BuildContext context, HubLinkCubit cubit) async {
  final linked = await showCsSheet<bool>(
    context,
    builder: (_) =>
        BlocProvider.value(value: cubit, child: const HubLinkBody()),
  );
  return linked ?? false;
}

typedef _Words = ({IconData icon, String title, String helper});

_Words _words(AppLocalizations l, HubLinkState s) => switch (s.status) {
  HubLinkStatus.checking => (
    icon: CsIconsFill.linkSimple,
    title: l.homesHubLinkChecking,
    helper: '',
  ),
  HubLinkStatus.notLinked => (
    icon: CsIconsFill.linkSimple,
    title: s.phoneOnly ? l.homesHubLinkTitlePhone : l.homesHubLinkTitle,
    helper: l.homesHubLinkHelper,
  ),
  HubLinkStatus.otherAccount => (
    icon: CsIconsFill.userSwitch,
    title: l.homesHubLinkOther,
    helper: l.homesHubLinkOtherHelper,
  ),
  HubLinkStatus.notHubOwner => (
    icon: CsIconsFill.userCircle,
    title: l.homesHubLinkNotOwner,
    helper: l.homesHubLinkNotOwnerHelper,
  ),
  HubLinkStatus.signedOut => (
    icon: CsIconsFill.userCircle,
    title: l.homesHubLinkSignedOut,
    helper: l.homesHubLinkSignedOutHelper,
  ),
  HubLinkStatus.hubNoCloud => (
    icon: CsIconsFill.cloudSlash,
    title: l.homesHubLinkNoCloud,
    helper: l.homesHubLinkNoCloudHelper,
  ),
  HubLinkStatus.cloudOffline => (
    icon: CsIconsFill.cloudSlash,
    title: l.homesHubLinkCloudOffline,
    helper: l.homesHubLinkCloudOfflineHelper,
  ),
  HubLinkStatus.hubOffline => (
    icon: CsIconsFill.wifiSlash,
    title: s.phoneOnly ? l.homesHubLinkOfflinePhone : l.homesHubLinkOffline,
    helper: s.phoneOnly
        ? l.homesHubLinkOfflineHelperPhone
        : l.homesHubLinkOfflineHelper,
  ),
  HubLinkStatus.owned => (
    icon: CsIconsFill.checkCircle,
    title: l.homesLinked,
    helper: '',
  ),
};

/// The sheet's content: what's in the way, whose account, and one button.
/// Under a [HubLinkCubit]; closes with true once the hub is linked.
class HubLinkBody extends StatelessWidget {
  const HubLinkBody({super.key});

  Future<void> _signIn(BuildContext context) async {
    final cubit = context.read<HubLinkCubit>();
    await context.push(AccountPaths.account);
    if (!cubit.isClosed) await cubit.retry();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<HubLinkCubit>();
    return BlocConsumer<HubLinkCubit, HubLinkState>(
      listenWhen: (a, b) => !a.owned && b.owned,
      listener: (context, _) => Navigator.of(context).pop(true),
      builder: (context, s) {
        final w = _words(l, s);
        final email = s.email;
        final action = switch (s.status) {
          HubLinkStatus.notLinked => (
            l.homesLink,
            const Key('homes.hubLink.link'),
            () => unawaited(cubit.link()),
          ),
          HubLinkStatus.otherAccount => (
            l.homesHubLinkMove,
            const Key('homes.hubLink.move'),
            () => unawaited(cubit.link()),
          ),
          HubLinkStatus.signedOut => (
            l.homesSignIn,
            const Key('homes.hubLink.signIn'),
            () => unawaited(_signIn(context)),
          ),
          HubLinkStatus.cloudOffline || HubLinkStatus.hubOffline => (
            l.commonRetry,
            const Key('homes.hubLink.retry'),
            () => unawaited(cubit.retry()),
          ),
          _ => null,
        };
        return Column(
          key: const Key('homes.hubLink'),
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            Semantics(header: true, child: Text(w.title, style: t.text.title)),
            if (w.helper.isNotEmpty) ...[
              const SizedBox(height: CsSpace.s4),
              Text(
                w.helper,
                style: t.text.body.copyWith(color: t.colors.inkMuted),
              ),
            ],
            const SizedBox(height: CsSpace.s16),
            if (s.status == HubLinkStatus.checking)
              CsSkeleton(height: 64, radius: t.radii.cardBr)
            else if (s.status.canLink && email != null)
              CsGroup(
                children: [
                  if (s.linkedEmail case final theirs?)
                    CsRow(
                      key: const Key('homes.hubLink.theirs'),
                      icon: CsIconsFill.linkBreak,
                      title: l.homesHubLinkTheirs,
                      value: theirs,
                      showChevron: false,
                    ),
                  CsRow(
                    key: const Key('homes.hubLink.yours'),
                    icon: CsIconsFill.userCircleCheck,
                    title: l.homesHubLinkYours,
                    value: email,
                    showChevron: false,
                  ),
                ],
              ),
            if (s.failure case final f?) ...[
              const SizedBox(height: CsSpace.s12),
              Text(
                failureText(l, f),
                key: const Key('homes.hubLink.failure'),
                style: t.text.caption.copyWith(color: t.colors.danger),
              ),
            ],
            const SizedBox(height: CsSpace.s20),
            if (action case (final label, final key, final onPressed)) ...[
              CsButton(
                key: key,
                label: label,
                loading: s.busy,
                onPressed: s.busy ? null : onPressed,
              ),
              const SizedBox(height: CsSpace.s8),
            ],
            CsButton.ghost(
              key: const Key('homes.hubLink.close'),
              label: action == null ? l.commonDone : l.homesHubLinkNotNow,
              expand: true,
              size: CsButtonSize.large,
              onPressed: () => Navigator.of(context).pop(false),
            ),
          ],
        );
      },
    );
  }
}

/// First on a page whose plan needs the hub's account (cloud recording,
/// Plus, Cloud AI): says why the plan can't work yet, with the way out.
/// Nothing once linked, while checking, and for what the page says itself
/// (signed out, offline). [onLinked] reads the page again.
class HubLinkCard extends StatelessWidget {
  const HubLinkCard({this.onLinked, super.key});

  final VoidCallback? onLinked;

  /// [s] needs the card.
  static bool shows(HubLinkState? s) => switch (s?.status) {
    HubLinkStatus.notLinked ||
    HubLinkStatus.otherAccount ||
    HubLinkStatus.notHubOwner ||
    HubLinkStatus.hubNoCloud ||
    HubLinkStatus.hubOffline => true,
    _ => false,
  };

  @override
  Widget build(BuildContext context) {
    final cubit = context.read<HubLinkCubit?>();
    if (cubit == null) return const SizedBox.shrink();
    return BlocConsumer<HubLinkCubit, HubLinkState>(
      listenWhen: (a, b) => a.status.canLink && b.owned,
      listener: (context, _) {
        CsToast.show(
          context,
          context.l10n.homesLinked,
          kind: CsToastKind.success,
        );
        onLinked?.call();
      },
      builder: (context, s) => shows(s)
          ? Padding(
              padding: const EdgeInsets.only(bottom: CsSpace.s12),
              child: _Card(state: s),
            )
          : const SizedBox.shrink(),
    );
  }
}

class _Card extends StatelessWidget {
  const _Card({required this.state});

  final HubLinkState state;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final s = state;
    final cubit = context.read<HubLinkCubit>();
    final w = _words(l, s);
    final (title, helper) = switch (s.status) {
      HubLinkStatus.notLinked => (
        s.phoneOnly ? l.homesHubLinkCardPhone : l.homesHubLinkCard,
        l.homesHubLinkCardHelper,
      ),
      HubLinkStatus.otherAccount => (w.title, s.linkedEmail ?? w.helper),
      _ => (w.title, w.helper),
    };
    final action = switch (s.status) {
      HubLinkStatus.notLinked => (
        l.homesLink,
        () => unawaited(showLinkHubSheet(context, cubit)),
      ),
      HubLinkStatus.otherAccount => (
        l.homesHubLinkMove,
        () => unawaited(showLinkHubSheet(context, cubit)),
      ),
      HubLinkStatus.hubOffline => (
        l.commonRetry,
        () => unawaited(cubit.check()),
      ),
      _ => null,
    };
    return CsCard(
      key: const Key('homes.hubLink.card'),
      child: Row(
        children: [
          Icon(w.icon, color: t.colors.warning),
          const SizedBox(width: CsSpace.s12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(title, style: t.text.headline),
                Text(
                  helper,
                  style: t.text.caption.copyWith(color: t.colors.inkMuted),
                ),
              ],
            ),
          ),
          if (action case (final label, final onPressed)) ...[
            const SizedBox(width: CsSpace.s12),
            CsButton(
              key: const Key('homes.hubLink.open'),
              label: label,
              expand: false,
              size: CsButtonSize.compact,
              onPressed: onPressed,
            ),
          ],
        ],
      ),
    );
  }
}

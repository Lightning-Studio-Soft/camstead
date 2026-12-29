import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/nearby_hubs.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/platform/system_settings.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/homes/presentation/cubit/ask_home_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Gives [child] an [AskHomeCubit] when this device has no hub but its own:
/// someone already in a home isn't offered its neighbors.
class AskHomeScope extends StatelessWidget {
  const AskHomeScope({required this.child, super.key});

  final Widget child;

  static bool get _offers {
    final g = GetIt.I;
    return g.isRegistered<AskHomeCubit>() &&
        g.isRegistered<HubSessions>() &&
        (!g<HubSessions>().hasHub ||
            (phoneOnlyActive() && g<HubSessions>().hubs.length == 1));
  }

  @override
  Widget build(BuildContext context) => _offers
      ? BlocProvider(create: (_) => GetIt.I<AskHomeCubit>(), child: child)
      : child;
}

/// The homes on this Wi-Fi, for someone signed in whom no hub knows
/// (contracts/homes.md §2a): asks the owner, waits for the answer, and opens
/// the home. Under an [AskHomeCubit]; it starts looking when it first shows,
/// unless its page did ([start] false).
class AskHomeSection extends StatefulWidget {
  const AskHomeSection({this.start = true, super.key});

  final bool start;

  @override
  State<AskHomeSection> createState() => _AskHomeSectionState();
}

class _AskHomeSectionState extends State<AskHomeSection> {
  @override
  void initState() {
    super.initState();
    if (widget.start) unawaited(context.read<AskHomeCubit>().start());
  }

  void _effect(BuildContext context, AskHomeState s) {
    final l = context.l10n;
    switch (s.effect) {
      case AskHomeEffect.joined:
        CsToast.show(context, l.homesJoined, kind: CsToastKind.success);
        context.go(AppRoutes.cameras);
      case AskHomeEffect.denied:
        CsToast.show(context, l.homesDenied);
      case AskHomeEffect.failed:
        showFailure(context, s.effectFailure);
      case null:
        break;
    }
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<AskHomeCubit>();
    final asksLocalNetwork = PlatformCaps.current.asksLocalNetwork;
    return BlocConsumer<AskHomeCubit, AskHomeState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: _effect,
      builder: (context, s) {
        final home = s.request?.cameraName ?? '';
        // The one thing to do here, as wide as the page.
        final (Widget rows, List<Widget> actions) = switch (s.step) {
          AskHomeStep.looking => (
            _group(
              CsRow(
                key: const Key('askHome.looking'),
                icon: CsIconsFill.houseLine,
                title: l.homesNearbyLooking,
                trailing: const CsSpinner(size: CsSpace.s20),
              ),
            ),
            const [],
          ),
          AskHomeStep.found => _found(context, s),
          AskHomeStep.nothing => (
            _group(
              CsRow(
                key: const Key('askHome.nothing'),
                icon: CsIconsFill.wifiSlash,
                title: l.homesNearbyNothing,
                subtitle: l.homesNearbyNothingHelper,
              ),
              // iOS says nothing to the app when it is refused.
              asksLocalNetwork ? l.homesNearbyLocalNetwork : null,
            ),
            [
              CsButton.secondary(
                key: const Key('askHome.retry'),
                label: l.commonRetry,
                onPressed: () => unawaited(cubit.look()),
              ),
              if (asksLocalNetwork)
                CsButton.ghost(
                  key: const Key('askHome.settings'),
                  label: l.commonOpenSettings,
                  expand: true,
                  size: CsButtonSize.large,
                  onPressed: () =>
                      unawaited(openSystemSettings(SettingsPage.app)),
                ),
            ],
          ),
          AskHomeStep.waiting => (
            _group(
              CsRow(
                key: const Key('askHome.waiting'),
                icon: CsIconsFill.houseLine,
                title: l.homesAskWaiting,
                subtitle: home,
                trailing: const CsSpinner(size: CsSpace.s20),
              ),
              l.homesAskWaitingHelper,
            ),
            [_cancel(context)],
          ),
          AskHomeStep.joining => (
            _group(
              CsRow(
                key: const Key('askHome.joining'),
                icon: CsIconsFill.houseLine,
                title: l.homesAskJoining(home),
                trailing: const CsSpinner(size: CsSpace.s20),
              ),
            ),
            const [],
          ),
          AskHomeStep.approved => (
            _group(
              CsRow(
                key: const Key('askHome.approved'),
                icon: CsIconsFill.checkCircle,
                title: l.homesAskApproved,
                subtitle: l.homesAskApprovedHelper,
              ),
            ),
            [
              CsButton(
                key: const Key('askHome.join'),
                label: l.homesJoin,
                onPressed: () => unawaited(cubit.join(s.request!)),
              ),
              _cancel(context),
            ],
          ),
        };
        return Column(
          key: const Key('askHome'),
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            CsSectionHeader(title: l.homesNearby),
            rows,
            for (final a in actions) ...[
              const SizedBox(height: CsSpace.s12),
              a,
            ],
          ],
        );
      },
    );
  }

  Widget _group(CsRow row, [String? footnote]) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      CsGroup(children: [row]),
      if (footnote != null) CsFootnote(footnote),
    ],
  );

  Widget _cancel(BuildContext context) => CsButton.ghost(
    key: const Key('askHome.cancel'),
    label: context.l10n.commonCancel,
    expand: true,
    size: CsButtonSize.large,
    onPressed: () => unawaited(context.read<AskHomeCubit>().cancel()),
  );

  /// One home, the usual case: a wide button under it. More: a row each.
  (Widget, List<Widget>) _found(BuildContext context, AskHomeState s) {
    final l = context.l10n;
    final cubit = context.read<AskHomeCubit>();
    VoidCallback? ask(NearbyHub h) =>
        s.asking != null || s.closed.contains(h.id)
        ? null
        : () => unawaited(cubit.ask(h));
    final one = s.hubs.length == 1 ? s.hubs.single : null;
    return (
      CsGroup(
        children: [
          for (final h in s.hubs)
            if (s.closed.contains(h.id))
              CsRow(
                key: Key('askHome.closed.${h.id}'),
                icon: CsIconsFill.houseLine,
                title: h.name,
                subtitle: l.homesNearbyClosed,
              )
            else if (one != null)
              CsRow(icon: CsIconsFill.houseLine, title: h.name)
            else
              CsRow(
                key: Key('askHome.ask.${h.id}'),
                icon: CsIconsFill.houseLine,
                title: h.name,
                value: l.homesAskOwner,
                trailing: s.asking == h.id
                    ? const CsSpinner(size: CsSpace.s20)
                    : null,
                onTap: ask(h),
              ),
        ],
      ),
      [
        if (one != null && !s.closed.contains(one.id))
          CsButton(
            key: Key('askHome.ask.${one.id}'),
            label: l.homesAskOwner,
            loading: s.asking == one.id,
            onPressed: ask(one),
          ),
      ],
    );
  }
}

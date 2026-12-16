import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/sharing/presentation/cubit/invite_cubit.dart';
import 'package:camstead/features/sharing/presentation/widgets/access_editor.dart';
import 'package:camstead/features/sharing/presentation/widgets/invite_link_view.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

class InviteScreen extends StatelessWidget {
  const InviteScreen({this.cameraId, super.key});

  /// From a camera's Share row: that camera alone, to start with.
  final String? cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<InviteCubit>(param1: hub, param2: cameraId);
        unawaited(cubit.load());
        return cubit;
      },
      child: const InviteView(),
    ),
  );
}

/// Invite someone: a role first, the cameras behind "Choose cameras", guest
/// access and how long the link works, with "Create link" pinned at the
/// bottom; then its QR code (ADR 0009, finding 27).
class InviteView extends StatelessWidget {
  const InviteView({super.key});

  /// The cameras and what they can see, in a sheet over the form.
  static Future<void> chooseCameras(BuildContext context) async {
    final cubit = context.read<InviteCubit>();
    await showCsSheet<void>(
      context,
      title: context.l10n.sharingChooseCameras,
      scrollable: true,
      builder: (_) =>
          BlocProvider.value(value: cubit, child: const InviteCamerasView()),
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<InviteCubit>();
    return BlocConsumer<InviteCubit, InviteState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => switch (s.effect) {
        InviteEffect.failed => showFailure(context, s.failure),
        null => null,
      },
      builder: (context, s) {
        final invite = s.invite;
        final form = invite == null && !s.loading;
        return Scaffold(
          appBar: CsAppBar(title: Text(l.sharingInviteTitle)),
          body: ListView(
            key: const Key('invite.list'),
            padding: CsLayout.inset(
              context,
              EdgeInsets.fromLTRB(
                CsSpace.screen,
                CsSpace.s8,
                CsSpace.screen,
                form ? CsSpace.s16 : CsSpace.s40,
              ),
            ),
            children: [
              if (invite != null)
                InviteLinkView(invite: invite, onAnother: cubit.again)
              else if (s.loading)
                CsSkeleton(height: 320, radius: t.radii.cardBr)
              else ...[
                AccessEditor(
                  draft: s.draft,
                  roles: cubit.roles,
                  cameras: s.cameras,
                  groups: s.groups,
                  now: cubit.now,
                  timeZone: s.timeZone,
                  onChanged: cubit.edit,
                  enabled: !s.creating,
                  onChooseCameras: () => unawaited(chooseCameras(context)),
                ),
                CsSectionHeader(title: l.sharingInviteLasts),
                CsSegmented<int>(
                  key: const Key('invite.lasts'),
                  segments: [
                    for (final m in inviteLasts)
                      CsSegment(
                        value: m,
                        key: Key('invite.lasts.$m'),
                        label: switch (m) {
                          60 => l.sharingLastsHour,
                          1440 => l.sharingLastsDay,
                          _ => l.sharingLastsWeek,
                        },
                      ),
                  ],
                  selected: s.lastsMinutes,
                  onChanged: cubit.setLasts,
                ),
              ],
            ],
          ),
          // Always in reach, however long the form (finding 27).
          bottomNavigationBar: form
              ? SafeArea(
                  left: false,
                  right: false,
                  minimum: const EdgeInsets.only(bottom: CsSpace.s16),
                  child: Padding(
                    padding: CsLayout.inset(
                      context,
                      const EdgeInsets.fromLTRB(
                        CsSpace.screen,
                        CsSpace.s8,
                        CsSpace.screen,
                        0,
                      ),
                    ),
                    child: CsButton(
                      key: const Key('invite.create'),
                      label: l.sharingInviteCreate,
                      icon: CsIconsBold.qrCode,
                      loading: s.creating,
                      onPressed: cubit.canCreate
                          ? () => unawaited(cubit.create())
                          : null,
                    ),
                  ),
                )
              : null,
        );
      },
    );
  }
}

/// What "Choose cameras" opens: every camera or some (groups, cameras),
/// what they can see, and by camera (ADR 0009, ADR 0042, ADR 0046).
class InviteCamerasView extends StatelessWidget {
  const InviteCamerasView({super.key});

  @override
  Widget build(BuildContext context) {
    final cubit = context.read<InviteCubit>();
    return BlocBuilder<InviteCubit, InviteState>(
      builder: (context, s) => Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          AccessEditor(
            draft: s.draft,
            roles: cubit.roles,
            cameras: s.cameras,
            groups: s.groups,
            now: cubit.now,
            timeZone: s.timeZone,
            onChanged: cubit.edit,
            enabled: !s.creating,
            camerasOnly: true,
          ),
          const SizedBox(height: CsSpace.s24),
          CsButton(
            key: const Key('invite.camerasDone'),
            label: context.l10n.commonDone,
            onPressed: () => Navigator.of(context).pop(),
          ),
        ],
      ),
    );
  }
}

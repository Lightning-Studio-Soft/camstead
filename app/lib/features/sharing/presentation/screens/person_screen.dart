import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/widgets/device_icon.dart';
import 'package:camstead/features/sharing/presentation/cubit/person_cubit.dart';
import 'package:camstead/features/sharing/presentation/widgets/access_editor.dart';
import 'package:camstead/features/sharing/presentation/widgets/role_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:intl/intl.dart';

class PersonScreen extends StatelessWidget {
  const PersonScreen({required this.deviceId, super.key});

  final String deviceId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<PersonCubit>(param1: hub, param2: deviceId);
        unawaited(cubit.load());
        return cubit;
      },
      child: const PersonView(),
    ),
  );
}

/// One person on the hub: when they were last seen and what they watch
/// now, their role, cameras, live view and history, guest access; remove
/// them (at once) or hand them the hub (ADR 0009, 0042).
class PersonView extends StatelessWidget {
  const PersonView({super.key});

  Future<void> _remove(BuildContext context, String name) async {
    final l = context.l10n;
    final cubit = context.read<PersonCubit>();
    final ok = await showCsConfirm(
      context,
      title: l.sharingRemoveTitle(name),
      helper: l.sharingRemoveHelper,
      confirmLabel: l.sharingRemove,
      cancelLabel: l.commonCancel,
      confirmKey: const Key('person.confirmRemove'),
    );
    if (ok) await cubit.remove();
  }

  Future<void> _handOver(BuildContext context, String name) async {
    final l = context.l10n;
    final cubit = context.read<PersonCubit>();
    final ok = await showCsConfirm(
      context,
      title: l.sharingMakeOwnerTitle(name),
      helper: l.sharingMakeOwnerHelper,
      confirmLabel: l.sharingMakeOwner,
      cancelLabel: l.commonCancel,
      confirmKey: const Key('person.confirmOwner'),
    );
    if (ok) await cubit.handOver();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<PersonCubit>();
    return BlocConsumer<PersonCubit, PersonState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) {
        switch (s.effect) {
          case PersonEffect.saved:
            CsToast.show(context, l.sharingSaved, kind: CsToastKind.success);
          case PersonEffect.removed:
            CsToast.show(
              context,
              l.settingsDeviceRemoved,
              kind: CsToastKind.success,
            );
            context.pop(true);
          case PersonEffect.handedOver:
            CsToast.show(
              context,
              l.sharingOwnerChanged,
              kind: CsToastKind.success,
            );
            context.pop(true);
          case PersonEffect.failed:
            showFailure(context, s.failure);
          case null:
            break;
        }
      },
      builder: (context, s) {
        final d = s.device;
        final draft = s.draft;
        final editable = cubit.canEdit;
        return Scaffold(
          appBar: CsAppBar(title: Text(d?.name ?? l.sharingPeople)),
          body: ListView(
            key: const Key('person.list'),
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
              if (s.loading)
                CsSkeleton(height: 320, radius: t.radii.cardBr)
              else if (d == null || draft == null)
                CsEmptyState(
                  icon: CsIconsFill.userMinus,
                  title: l.settingsDeviceRemoved,
                )
              else ...[
                _Seen(device: d, cameras: s.cameras, now: cubit.now),
                const SizedBox(height: CsSpace.s16),
                if (!editable)
                  CsGroup(
                    children: [
                      CsRow(
                        icon: roleIcon(d.role),
                        title: l.sharingRole,
                        value: roleLabel(l, d.role),
                      ),
                      CsRow(
                        icon: CsIconsFill.videoCamera,
                        title: l.sharingCameras,
                        value: scopeLabel(l, d.scope, s.groups),
                      ),
                      if (accessLabel(l, d) case final p?)
                        CsRow(
                          icon: CsIconsFill.eye,
                          title: l.shareDeviceCanSee,
                          value: p,
                        ),
                    ],
                  )
                else
                  AccessEditor(
                    draft: draft,
                    roles: cubit.roles,
                    cameras: s.cameras,
                    groups: s.groups,
                    now: cubit.now,
                    timeZone: s.timeZone,
                    onChanged: cubit.edit,
                    enabled: !s.saving,
                  ),
                if (editable) ...[
                  const SizedBox(height: CsSpace.s24),
                  CsButton(
                    key: const Key('person.save'),
                    label: l.sharingSave,
                    loading: s.saving,
                    onPressed: cubit.canSave
                        ? () => unawaited(cubit.save())
                        : null,
                  ),
                ],
                if (cubit.canHandOver) ...[
                  const SizedBox(height: CsSpace.s8),
                  CsButton.secondary(
                    key: const Key('person.owner'),
                    label: l.sharingMakeOwner,
                    icon: CsIconsBold.crown,
                    onPressed: s.saving
                        ? null
                        : () => unawaited(_handOver(context, d.name)),
                  ),
                ],
                if (editable) ...[
                  const SizedBox(height: CsSpace.s32),
                  CsButton.destructive(
                    key: const Key('person.remove'),
                    label: l.sharingRemove,
                    onPressed: s.saving
                        ? null
                        : () => unawaited(_remove(context, d.name)),
                  ),
                ],
              ],
            ],
          ),
        );
      },
    );
  }
}

/// When the person was last seen and paired, and what they watch now.
class _Seen extends StatelessWidget {
  const _Seen({required this.device, required this.cameras, required this.now});
  final Device device;
  final List<Camera> cameras;
  final DateTime now;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final d = device;
    final watching = watchingLabel(d, cameras);
    return CsGroup(
      key: const Key('person.seen'),
      children: [
        CsRow(
          key: const Key('person.lastSeen'),
          icon: deviceIcon(d.platform),
          title: l.shareDeviceLastSeen,
          value: d.lastSeenAt == null
              ? l.shareDeviceNotYet
              : timeAgo(l, d.lastSeenAt!, now, locale),
        ),
        CsRow(
          key: const Key('person.paired'),
          icon: CsIconsFill.calendarCheck,
          title: l.shareDevicePaired,
          value: DateFormat.yMMMd(locale).format(d.pairedAt.toLocal()),
        ),
        if (watching != null)
          CsRow(
            key: const Key('person.watching'),
            icon: CsIconsFill.broadcast,
            title: l.shareDeviceWatching,
            value: watching,
          ),
      ],
    );
  }
}

import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/sharing/presentation/cubit/group_edit_cubit.dart';
import 'package:camstead/features/sharing/presentation/widgets/access_editor.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

class GroupEditScreen extends StatelessWidget {
  const GroupEditScreen({this.groupId, super.key});

  /// Null for a new group.
  final String? groupId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<GroupEditCubit>(param1: hub, param2: groupId);
        unawaited(cubit.load());
        return cubit;
      },
      child: const GroupEditView(),
    ),
  );
}

/// A group's name and cameras; delete it (ADR 0009).
class GroupEditView extends StatelessWidget {
  const GroupEditView({super.key});

  Future<void> _rename(BuildContext context, String current) async {
    final l = context.l10n;
    final cubit = context.read<GroupEditCubit>();
    final name = await showCsTextSheet(
      context,
      title: l.sharingGroupName,
      label: l.sharingGroupName,
      actionLabel: l.commonDone,
      initial: current,
      fieldKey: const Key('group.nameField'),
      actionKey: const Key('group.nameDone'),
    );
    if (name != null) cubit.setName(name);
  }

  Future<void> _delete(BuildContext context, String name) async {
    final l = context.l10n;
    final cubit = context.read<GroupEditCubit>();
    final ok = await showCsConfirm(
      context,
      title: l.sharingDeleteGroupTitle(name),
      helper: l.sharingDeleteGroupHelper,
      confirmLabel: l.sharingDeleteGroup,
      cancelLabel: l.commonCancel,
      confirmKey: const Key('group.confirmDelete'),
    );
    if (ok) await cubit.delete();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<GroupEditCubit>();
    return BlocConsumer<GroupEditCubit, GroupEditState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) {
        switch (s.effect) {
          case GroupEditEffect.saved:
            CsToast.show(
              context,
              l.sharingGroupSaved,
              kind: CsToastKind.success,
            );
            context.pop(true);
          case GroupEditEffect.deleted:
            CsToast.show(
              context,
              l.sharingGroupDeleted,
              kind: CsToastKind.success,
            );
            context.pop(true);
          case GroupEditEffect.nameTaken:
            CsToast.show(context, l.sharingNameTaken, kind: CsToastKind.error);
          case GroupEditEffect.failed:
            showFailure(context, s.failure);
          case null:
            break;
        }
      },
      builder: (context, s) => Scaffold(
        appBar: CsAppBar(
          title: Text(cubit.isNew ? l.sharingNewGroup : l.sharingEditGroup),
        ),
        body: ListView(
          key: const Key('group.list'),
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
              CsSkeleton(height: 240, radius: t.radii.cardBr)
            else ...[
              CsGroup(
                children: [
                  CsRow(
                    key: const Key('group.name'),
                    icon: CsIconsFill.folders,
                    title: l.sharingGroupName,
                    value: s.name.trim().isEmpty
                        ? l.sharingGroupNameHint
                        : s.name.trim(),
                    onTap: s.saving
                        ? null
                        : () => unawaited(_rename(context, s.name)),
                  ),
                ],
              ),
              CsSectionHeader(title: l.sharingCameras),
              CsGroup(
                children: [
                  for (final c in s.cameras)
                    CheckRow(
                      key: Key('group.camera.${c.id}'),
                      icon: CsIconsFill.videoCamera,
                      title: c.name,
                      selected: s.cameraIds.contains(c.id),
                      onTap: s.saving ? null : () => cubit.toggleCamera(c.id),
                    ),
                ],
              ),
              const SizedBox(height: CsSpace.s24),
              CsButton(
                key: const Key('group.save'),
                label: l.sharingSave,
                loading: s.saving,
                onPressed: cubit.canSave ? () => unawaited(cubit.save()) : null,
              ),
              if (!cubit.isNew) ...[
                const SizedBox(height: CsSpace.s32),
                CsButton.destructive(
                  key: const Key('group.delete'),
                  label: l.sharingDeleteGroup,
                  onPressed: s.saving
                      ? null
                      : () => unawaited(
                          _delete(context, s.group?.name ?? s.name),
                        ),
                ),
              ],
            ],
          ],
        ),
      ),
    );
  }
}

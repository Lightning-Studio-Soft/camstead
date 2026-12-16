import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// What a long press on a camera offers.
enum CameraAction { settings, rename, groups, remove }

/// The long-press sheet: the camera's name, then what can be done with it.
/// Renaming, grouping and removing are for owners and admins ([manages]).
Future<CameraAction?> showCameraActions(
  BuildContext context, {
  required Camera camera,
  required bool manages,
}) => showCsSheet<CameraAction>(
  context,
  title: camera.name,
  builder: (ctx) => CameraActionsList(
    manages: manages,
    onPick: (a) => Navigator.of(ctx).pop(a),
  ),
);

/// The rows of [showCameraActions].
class CameraActionsList extends StatelessWidget {
  const CameraActionsList({
    required this.manages,
    required this.onPick,
    super.key,
  });
  final bool manages;
  final ValueChanged<CameraAction> onPick;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return CsGroup(
      children: [
        CsRow(
          key: const Key('cameraActions.settings'),
          icon: CsIcons.gear,
          title: l.camerasSettings,
          onTap: () => onPick(CameraAction.settings),
        ),
        if (manages) ...[
          CsRow(
            key: const Key('cameraActions.rename'),
            icon: CsIcons.pencilSimple,
            title: l.commonRename,
            onTap: () => onPick(CameraAction.rename),
          ),
          CsRow(
            key: const Key('cameraActions.groups'),
            icon: CsIcons.folders,
            title: l.sharingGroups,
            onTap: () => onPick(CameraAction.groups),
          ),
          CsRow(
            key: const Key('cameraActions.remove'),
            icon: CsIcons.trash,
            title: l.commonRemove,
            destructive: true,
            showChevron: false,
            onTap: () => onPick(CameraAction.remove),
          ),
        ],
      ],
    );
  }
}

/// Asks for a new name and saves it; a toast says how it went.
Future<void> renameCameraFlow(
  BuildContext context,
  Camera camera,
  Future<AppFailure?> Function(String name) rename,
) async {
  final l = context.l10n;
  final name = await showCsTextSheet(
    context,
    title: l.commonRename,
    label: l.commonName,
    actionLabel: l.commonSave,
    initial: camera.name,
    fieldKey: const Key('camera.nameField'),
    actionKey: const Key('camera.nameSave'),
  );
  final trimmed = name?.trim() ?? '';
  if (trimmed.isEmpty || trimmed == camera.name || !context.mounted) return;
  final failure = await rename(trimmed);
  if (!context.mounted) return;
  if (failure == null) {
    CsToast.show(context, l.settingsRenamed, kind: CsToastKind.success);
  } else {
    showFailure(context, failure);
  }
}

/// Picks the groups a camera is in (or makes a new one with it), then
/// saves the choice.
Future<void> pickCameraGroupsFlow(
  BuildContext context, {
  required Camera camera,
  required List<Group> groups,
  required Future<AppFailure?> Function(Set<String> groupIds) save,
  required Future<Result<Group>> Function(String name) create,
}) async {
  final l = context.l10n;
  final picked = await showCsSheet<Set<String>>(
    context,
    title: l.camerasGroupsOf(camera.name),
    scrollable: true,
    builder: (_) =>
        CameraGroupPicker(camera: camera, groups: groups, create: create),
  );
  if (picked == null || !context.mounted) return;
  final failure = await save(picked);
  if (!context.mounted) return;
  if (failure == null) {
    CsToast.show(context, l.sharingGroupSaved, kind: CsToastKind.success);
  } else {
    showFailure(context, failure);
  }
}

/// The groups to pick in [pickCameraGroupsFlow]; Done pops the choice.
class CameraGroupPicker extends StatefulWidget {
  const CameraGroupPicker({
    required this.camera,
    required this.groups,
    required this.create,
    super.key,
  });
  final Camera camera;
  final List<Group> groups;
  final Future<Result<Group>> Function(String name) create;

  @override
  State<CameraGroupPicker> createState() => _CameraGroupPickerState();
}

class _CameraGroupPickerState extends State<CameraGroupPicker> {
  late final List<Group> _groups = [...widget.groups];
  late final Set<String> _picked = {
    for (final g in widget.groups)
      if (g.cameraIds.contains(widget.camera.id)) g.id,
  };

  Future<void> _new() async {
    final l = context.l10n;
    final name = await showCsTextSheet(
      context,
      title: l.sharingNewGroup,
      label: l.sharingGroupName,
      actionLabel: l.commonSave,
      fieldKey: const Key('groups.newName'),
      actionKey: const Key('groups.newSave'),
    );
    final trimmed = name?.trim() ?? '';
    if (trimmed.isEmpty || !mounted) return;
    final r = await widget.create(trimmed);
    if (!mounted) return;
    switch (r) {
      case Ok(:final value):
        // Made with this camera in it.
        setState(() {
          _groups.add(value);
          _picked.add(value.id);
        });
      case Err(:final failure):
        showFailure(context, failure);
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsGroup(
          children: [
            for (final g in _groups)
              CsRow(
                key: Key('groups.pick.${g.id}'),
                icon: CsIcons.folder,
                title: g.name,
                showChevron: false,
                trailing: Icon(
                  _picked.contains(g.id)
                      ? CsIconsFill.checkCircle
                      : CsIcons.circle,
                  color: _picked.contains(g.id)
                      ? t.colors.primary
                      : t.colors.inkMuted,
                ),
                onTap: () => setState(
                  () => _picked.contains(g.id)
                      ? _picked.remove(g.id)
                      : _picked.add(g.id),
                ),
              ),
            CsRow(
              key: const Key('groups.new'),
              icon: CsIcons.folderPlus,
              title: l.sharingNewGroup,
              onTap: _new,
            ),
          ],
        ),
        // Sharing needs a hub: Phone only has no one to share with.
        if (!phoneOnlyActive()) ...[
          const SizedBox(height: CsSpace.s8),
          Text(
            l.camerasGroupsHelper,
            style: t.text.caption.copyWith(color: t.colors.inkMuted),
          ),
        ],
        const SizedBox(height: CsSpace.s16),
        CsButton(
          key: const Key('groups.done'),
          label: l.commonDone,
          onPressed: () => Navigator.of(context).pop(_picked),
        ),
      ],
    );
  }
}

/// Asks first, then removes it; true when it's gone.
Future<bool> removeCameraFlow(
  BuildContext context,
  Camera camera,
  Future<AppFailure?> Function() remove,
) async {
  final l = context.l10n;
  final ok = await showCsConfirm(
    context,
    title: l.settingsRemoveCamera(camera.name),
    helper: l.camerasRemoveHelper,
    confirmLabel: l.commonRemove,
    cancelLabel: l.commonCancel,
    confirmKey: const Key('camera.confirmRemove'),
  );
  if (!ok || !context.mounted) return false;
  final failure = await remove();
  if (!context.mounted) return failure == null;
  if (failure == null) {
    CsToast.show(context, l.settingsCameraRemoved, kind: CsToastKind.success);
  } else {
    showFailure(context, failure);
  }
  return failure == null;
}

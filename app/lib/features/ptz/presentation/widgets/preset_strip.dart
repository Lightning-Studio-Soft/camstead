import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/ptz/presentation/cubit/presets_cubit.dart';
import 'package:camstead/features/ptz/presentation/widgets/ptz_sheets.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Live view: the camera's presets one tap away, its guard position, and
/// (owners and admins) the current view saved as a new preset, and Edit
/// for renaming and deleting them in Pan and tilt ([onEdit]). Going there
/// is the live view's PTZ queue ([onPreset], [onGuard]).
class PresetStrip extends StatelessWidget {
  const PresetStrip({
    required this.hub,
    required this.cameraId,
    required this.onPreset,
    this.onGuard,
    this.onEdit,
    super.key,
  });

  final HubRepository hub;
  final String cameraId;
  final ValueChanged<int> onPreset;

  /// Null: the camera has no guard position.
  final VoidCallback? onGuard;

  /// Opens the camera's Pan and tilt settings (shown to owners and admins);
  /// the presets load again when it's closed.
  final Future<void> Function()? onEdit;

  @override
  Widget build(BuildContext context) => BlocProvider(
    key: ValueKey('presets.${hub.hubId}.$cameraId'),
    create: (_) {
      final cubit = PresetsCubit(hub, cameraId);
      unawaited(cubit.load());
      return cubit;
    },
    child: PresetStripView(
      onPreset: onPreset,
      onGuard: onGuard,
      onEdit: onEdit,
    ),
  );
}

class PresetStripView extends StatelessWidget {
  const PresetStripView({
    required this.onPreset,
    this.onGuard,
    this.onEdit,
    super.key,
  });

  final ValueChanged<int> onPreset;
  final VoidCallback? onGuard;
  final Future<void> Function()? onEdit;

  Future<void> _save(BuildContext context, PresetsState s) async {
    final l = context.l10n;
    final cubit = context.read<PresetsCubit>();
    final presets = s.presets;
    if (presets == null) return;
    if (presets.full) {
      CsToast.show(context, l.ptzPresetsFull, kind: CsToastKind.warning);
      return;
    }
    final name = await askPresetName(
      context,
      title: l.ptzPresetSaveTitle,
      maxNameLength: presets.maxNameLength,
      actionLabel: l.ptzPresetSave,
    );
    if (name != null) await cubit.save(name);
  }

  @override
  Widget build(BuildContext context) =>
      BlocConsumer<PresetsCubit, PresetsState>(
        listenWhen: (a, b) => a.effectId != b.effectId,
        listener: (context, s) {
          switch (s.effect) {
            case PresetsEffect.saved:
              CsToast.show(
                context,
                context.l10n.ptzPresetSaved,
                kind: CsToastKind.success,
              );
            case PresetsEffect.failed:
              showFailure(context, s.failure);
            case null:
              break;
          }
        },
        builder: (context, s) {
          final l = context.l10n;
          final cubit = context.read<PresetsCubit>();
          final presets = s.presets?.presets ?? const [];
          final canSave = cubit.canSave && s.presets != null;
          if (presets.isEmpty && !canSave && onGuard == null) {
            return const SizedBox.shrink();
          }
          return Column(
            key: const Key('live.presets'),
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              CsSectionHeader(
                title: l.ptzPresets,
                padding: const EdgeInsets.only(bottom: CsSpace.s8),
                // Renaming and deleting are in Pan and tilt, one tap away.
                actionLabel: cubit.canSave ? l.ptzPresetsEdit : null,
                onAction: switch (onEdit) {
                  final edit? when cubit.canSave => () => unawaited(() async {
                    await edit();
                    if (!cubit.isClosed) await cubit.load();
                  }()),
                  _ => null,
                },
                actionKey: const Key('live.presets.edit'),
              ),
              Wrap(
                spacing: CsSpace.s8,
                runSpacing: CsSpace.s8,
                children: [
                  if (onGuard != null)
                    CsChip(
                      key: const Key('live.preset.guard'),
                      icon: CsIcons.houseLine,
                      label: l.ptzGuardChip,
                      onTap: onGuard,
                    ),
                  for (final p in presets)
                    CsChip(
                      key: Key('live.preset.${p.id}'),
                      icon: CsIcons.mapPin,
                      label: p.name,
                      onTap: () => onPreset(p.id),
                    ),
                  if (canSave)
                    CsChip(
                      key: const Key('live.preset.add'),
                      icon: s.saving ? null : CsIcons.plus,
                      label: s.saving ? l.ptzPresetSave : l.ptzAdd,
                      onTap: s.saving
                          ? null
                          : () => unawaited(_save(context, s)),
                    ),
                ],
              ),
            ],
          );
        },
      );
}

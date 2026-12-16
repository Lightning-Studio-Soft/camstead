import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/detection/presentation/cubit/privacy_masks_cubit.dart';
import 'package:camstead/features/detection/presentation/widgets/detection_picture.dart';
import 'package:camstead/features/detection/presentation/widgets/mask_canvas.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

/// Camera settings → Privacy masks: rectangles blacked out of the picture
/// (live video, recordings, what detection sees), drawn over the camera's
/// latest picture and saved together.
class PrivacyMasksScreen extends StatelessWidget {
  const PrivacyMasksScreen({
    required this.cameraId,
    this.onHub = false,
    super.key,
  });
  final String cameraId;

  /// The hub's own privacy zones (ADR 0112), for a camera with no masks.
  final bool onHub;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final l = context.l10n;
      if (!hub.role.manages) {
        return Scaffold(
          appBar: CsAppBar(
            title: Text(onHub ? l.detectionHubMasks : l.detectionMasks),
          ),
          body: CsEmptyState(
            icon: CsIcons.lock,
            title: l.settingsControlsOwner,
          ),
        );
      }
      return BlocProvider(
        key: ValueKey(cameraId),
        create: (_) {
          final cubit = PrivacyMasksCubit(hub, cameraId, onHub: onHub);
          unawaited(cubit.load());
          return cubit;
        },
        child: const PrivacyMasksView(),
      );
    },
  );
}

class PrivacyMasksView extends StatelessWidget {
  const PrivacyMasksView({super.key});

  Future<void> _leave(BuildContext context) async {
    final l = context.l10n;
    final discard = await showCsConfirm(
      context,
      title: l.detectionDiscardTitle,
      confirmLabel: l.detectionDiscard,
      cancelLabel: l.detectionKeepEditing,
      confirmKey: const Key('masks.discard'),
    );
    if (discard && context.mounted) context.pop();
  }

  @override
  Widget build(
    BuildContext context,
  ) => BlocConsumer<PrivacyMasksCubit, PrivacyMasksState>(
    listenWhen: (a, b) => a.effectId != b.effectId,
    listener: (context, s) {
      final l = context.l10n;
      switch (s.effect) {
        case MasksEffect.saved:
          CsToast.show(context, l.detectionSaved, kind: CsToastKind.success);
        case MasksEffect.changed:
          CsToast.show(context, l.detectionChanged, kind: CsToastKind.warning);
        case MasksEffect.failed:
          showFailure(context, s.failure);
        case null:
          break;
      }
    },
    builder: (context, s) {
      final l = context.l10n;
      final t = context.cs;
      final cubit = context.read<PrivacyMasksCubit>();
      final masks = s.masks;
      final edit = cubit.canEdit && !s.saving && !s.loading;
      return PopScope(
        canPop: !s.dirty,
        onPopInvokedWithResult: (didPop, _) {
          if (!didPop) unawaited(_leave(context));
        },
        child: Scaffold(
          appBar: CsAppBar(
            title: Text(cubit.onHub ? l.detectionHubMasks : l.detectionMasks),
          ),
          body: SafeArea(
            left: false,
            right: false,
            child: ListView(
              key: const Key('masks.list'),
              padding: CsLayout.inset(
                context,
                const EdgeInsets.fromLTRB(
                  CsSpace.screen,
                  CsSpace.s8,
                  CsSpace.screen,
                  CsSpace.s32,
                ),
              ),
              children: [
                if (masks == null && s.loading)
                  CsSkeleton(height: 320, radius: t.radii.cardBr)
                else if (s.unsupported)
                  CsEmptyState(
                    key: const Key('masks.unsupported'),
                    icon: CsIcons.eyeSlash,
                    title: l.detectionMasksUnsupported,
                  )
                // An older hub without hub-zones (ADR 0112).
                else if (cubit.onHub &&
                    s.camera != null &&
                    s.failure?.kind == FailureKind.notFound)
                  CsEmptyState(
                    key: const Key('masks.hubUpdate'),
                    icon: CsIcons.eyeSlash,
                    title: l.detectionHubUpdate,
                  )
                else if (masks == null)
                  CsEmptyState(
                    icon: CsIcons.wifiSlash,
                    title: failureText(l, s.failure),
                    actionLabel: l.commonRetry,
                    onAction: () => unawaited(cubit.load()),
                  )
                else ...[
                  if (!cubit.canEdit)
                    CsNotice(
                      l.detectionOwnerOnly,
                      key: const Key('masks.ownerOnly'),
                    ),
                  CsGroup(
                    children: [
                      CsSwitchRow(
                        key: const Key('masks.enabled'),
                        icon: CsIcons.eyeSlash,
                        title: cubit.onHub
                            ? l.detectionHubMasksOn
                            : l.detectionMasksOn,
                        subtitle: cubit.onHub
                            ? l.detectionHubMasksHelper
                            : l.detectionMasksHelper,
                        value: s.enabled,
                        onChanged: edit
                            ? (on) => cubit.setEnabled(on: on)
                            : null,
                      ),
                    ],
                  ),
                  const SizedBox(height: CsSpace.s16),
                  DetectionPicture(
                    key: const Key('masks.picture'),
                    picture: s.picture,
                    aspect: s.aspect,
                    overlay: Stack(
                      fit: StackFit.expand,
                      children: [
                        MaskCanvas(
                          key: const Key('masks.canvas'),
                          areas: s.areas,
                          selected: s.selected,
                          enabled: s.enabled,
                          editable: edit,
                          onSelect: cubit.select,
                          onMove: cubit.move,
                          onResize: cubit.resize,
                        ),
                        // After a save: the camera's own picture is on
                        // its way.
                        if (s.refreshingPicture)
                          const PositionedDirectional(
                            top: CsSpace.s8,
                            end: CsSpace.s8,
                            child: _PictureUpdating(),
                          ),
                      ],
                    ),
                  ),
                  if (cubit.canEdit && s.areas.isNotEmpty) ...[
                    const SizedBox(height: CsSpace.s12),
                    Text(
                      l.detectionMasksDragHint,
                      key: const Key('masks.helper'),
                      style: t.text.caption,
                      textAlign: TextAlign.center,
                    ),
                  ],
                  if (cubit.canEdit) ...[
                    const SizedBox(height: CsSpace.s16),
                    ButtonPair(
                      first: CsButton.secondary(
                        key: const Key('masks.add'),
                        icon: CsIcons.plus,
                        label: l.detectionMasksAdd,
                        onPressed: edit && !s.full ? cubit.add : null,
                      ),
                      second: CsButton.secondary(
                        key: const Key('masks.remove'),
                        icon: CsIcons.trash,
                        label: l.commonRemove,
                        onPressed: edit && s.selected != null
                            ? cubit.remove
                            : null,
                      ),
                    ),
                    const SizedBox(height: CsSpace.s8),
                    Text(
                      l.detectionMasksCount(s.areas.length, masks.maxAreas),
                      key: const Key('masks.count'),
                      style: t.text.caption,
                      textAlign: TextAlign.center,
                    ),
                    const SizedBox(height: CsSpace.s24),
                    CsButton(
                      key: const Key('masks.save'),
                      label: l.commonSave,
                      loading: s.saving,
                      onPressed: edit && s.dirty
                          ? () => unawaited(cubit.save())
                          : null,
                    ),
                  ],
                ],
              ],
            ),
          ),
        ),
      );
    },
  );
}

/// A small spinner in the picture's corner while it's taken again.
class _PictureUpdating extends StatelessWidget {
  const _PictureUpdating();

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return IgnorePointer(
      child: Semantics(
        key: const Key('masks.updating'),
        label: context.l10n.masksUpdating,
        liveRegion: true,
        child: DecoratedBox(
          decoration: BoxDecoration(
            color: t.colors.scrim.withValues(alpha: 0.55),
            borderRadius: t.radii.pillBr,
          ),
          child: Padding(
            padding: const EdgeInsets.all(CsSpace.s6),
            child: SizedBox.square(
              dimension: 16,
              child: CircularProgressIndicator(
                strokeWidth: 2,
                color: t.colors.onScrim,
              ),
            ),
          ),
        ),
      ),
    );
  }
}

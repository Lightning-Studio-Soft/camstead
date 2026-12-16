import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/detection/presentation/cubit/zone_editor_cubit.dart';
import 'package:camstead/features/detection/presentation/screens/detection_screen.dart';
import 'package:camstead/features/detection/presentation/widgets/detection_picture.dart';
import 'package:camstead/features/detection/presentation/widgets/zone_canvas.dart';
import 'package:camstead/features/detection/presentation/widgets/zone_tools.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

/// A kind's detection zone over the camera's latest picture: paint the
/// cells where it counts (Draw), clear some (Erase), or All and Clear.
/// Save hands the cells back to the detection page, which writes them.
class ZoneEditorScreen extends StatelessWidget {
  const ZoneEditorScreen({required this.args, super.key});
  final ZoneEditorArgs args;

  @override
  Widget build(BuildContext context) => BlocProvider(
    create: (_) => ZoneEditorCubit(args.zone),
    child: ZoneEditorView(args: args),
  );
}

class ZoneEditorView extends StatelessWidget {
  const ZoneEditorView({required this.args, super.key});
  final ZoneEditorArgs args;

  Future<void> _leave(BuildContext context, ZoneEditorState s) async {
    final l = context.l10n;
    final discard = await showCsConfirm(
      context,
      title: l.detectionDiscardTitle,
      confirmLabel: l.detectionDiscard,
      cancelLabel: l.detectionKeepEditing,
      confirmKey: const Key('zone.discard'),
    );
    if (discard && context.mounted) context.pop();
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    return BlocBuilder<ZoneEditorCubit, ZoneEditorState>(
      builder: (context, s) {
        final cubit = context.read<ZoneEditorCubit>();
        final edit = args.editable;
        return PopScope(
          canPop: !s.dirty,
          onPopInvokedWithResult: (didPop, _) {
            if (!didPop) unawaited(_leave(context, s));
          },
          child: Scaffold(
            appBar: CsAppBar(
              title: Text(l.detectionZoneTitle(kindLabel(l, args.kind))),
            ),
            body: SafeArea(
              left: false,
              right: false,
              child: ListView(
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
                  if (!edit)
                    CsNotice(
                      l.detectionOwnerOnly,
                      key: const Key('zone.ownerOnly'),
                    ),
                  DetectionPicture(
                    key: const Key('zone.picture'),
                    picture: args.picture,
                    aspect: args.aspect,
                    overlay: ZoneCanvas(
                      key: const Key('zone.canvas'),
                      zone: s.zone,
                      tint: t.badgeColor(args.kind),
                      onStroke: edit ? cubit.stroke : null,
                    ),
                  ),
                  if (edit) ...[
                    const SizedBox(height: CsSpace.s12),
                    Text(
                      l.detectionZoneHelper,
                      style: t.text.caption,
                      textAlign: TextAlign.center,
                    ),
                    const SizedBox(height: CsSpace.s16),
                    ZoneTools(
                      erase: s.erase,
                      onErase: (erase) => cubit.setErase(erase: erase),
                      onAll: s.zone.whole ? null : () => cubit.fill(on: true),
                      onClear: s.zone.count == 0
                          ? null
                          : () => cubit.fill(on: false),
                    ),
                    const SizedBox(height: CsSpace.s24),
                    CsButton(
                      key: const Key('zone.save'),
                      label: l.commonSave,
                      onPressed: s.dirty
                          ? () => context.pop(s.zone.cells)
                          : null,
                    ),
                  ],
                ],
              ),
            ),
          ),
        );
      },
    );
  }
}

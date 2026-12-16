import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/cameras/data/apple_matter.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/widgets/matter_code.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Add camera → Matter on iOS (ADR 0102): Apple's MatterSupport sheet
/// finds or scans the camera (App Store guideline 2.5.17), instead of the
/// code field Android keeps ([MatterCodeForm]). Below iOS 16.1 it says, in
/// one line, that Matter isn't there; in Phone only, that it needs a hub
/// (the hub inside the iPhone app has no Matter until it's CSA-certified).
class MatterAppleStep extends StatelessWidget {
  const MatterAppleStep({required this.state, super.key});
  final AddCameraState state;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final support = state.appleMatter;
    final error = matterError(l, state.failure);
    final line = switch (support) {
      AppleMatterSupport.oldIos => l.matterAppleOld,
      AppleMatterSupport.unavailable => l.matterAppleUnavailable,
      AppleMatterSupport.needsHub => l.matterAppleNeedsHub,
      _ => l.matterAppleSetup,
    };
    final can = support == null || support == AppleMatterSupport.supported;
    return ListView(
      padding: CsLayout.inset(
        context,
        const EdgeInsets.fromLTRB(
          CsSpace.screen,
          CsSpace.s8,
          CsSpace.screen,
          CsSpace.s24,
        ),
        max: CsLayout.maxFocused,
      ),
      children: [
        Text(
          l.matterAppleTitle,
          key: const Key('add.matterAppleTitle'),
          style: t.text.title,
        ),
        const SizedBox(height: CsSpace.s4),
        Text(
          line,
          key: Key(can ? 'add.matterAppleSetup' : 'add.matterAppleUnsupported'),
          style: t.text.body.copyWith(color: t.colors.inkMuted),
        ),
        if (error != null) ...[
          const SizedBox(height: CsSpace.s12),
          Text(
            error,
            key: const Key('add.matterAppleError'),
            style: t.text.caption.copyWith(color: t.colors.danger),
          ),
        ],
        if (can) ...[
          const SizedBox(height: CsSpace.s24),
          CsButton(
            key: const Key('add.matterApplePair'),
            label: l.matterApplePair,
            // Enabled once this iPhone said it has MatterSupport.
            onPressed: support == AppleMatterSupport.supported
                ? () =>
                      unawaited(context.read<AddCameraCubit>().pairWithApple())
                : null,
          ),
        ],
      ],
    );
  }
}

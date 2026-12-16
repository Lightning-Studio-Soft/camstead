import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/local_ai/presentation/cubit/camera_ai_cubit.dart';
import 'package:camstead/features/local_ai/presentation/widgets/describe_choice.dart';
import 'package:camstead/features/local_ai/presentation/widgets/local_ai_name.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Camera settings → Hub AI (ADR 0113): one switch, whether the hub's AI
/// looks at this camera.
class CameraAiScreen extends StatelessWidget {
  const CameraAiScreen({required this.cameraId, super.key});
  final String cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final l = context.l10n;
      if (!hub.role.manages) {
        return Scaffold(
          appBar: CsAppBar(title: Text(l.localAiCameraTitle)),
          body: CsEmptyState(
            icon: CsIcons.lock,
            title: l.settingsControlsOwner,
          ),
        );
      }
      return BlocProvider(
        key: ValueKey(cameraId),
        create: (_) {
          final cubit = CameraAiCubit(hub, cameraId);
          unawaited(cubit.load());
          return cubit;
        },
        child: const CameraAiView(),
      );
    },
  );
}

class CameraAiView extends StatelessWidget {
  const CameraAiView({super.key});

  @override
  Widget build(BuildContext context) =>
      BlocConsumer<CameraAiCubit, CameraAiState>(
        listenWhen: (a, b) => a.effectId != b.effectId,
        listener: (context, s) {
          switch (s.effect) {
            case CameraAiEffect.saved:
              CsToast.show(
                context,
                context.l10n.localAiCameraSaved,
                kind: CsToastKind.success,
              );
            case CameraAiEffect.failed:
              showFailure(context, s.failure);
            case null:
              break;
          }
        },
        builder: (context, s) {
          final l = context.l10n;
          final t = context.cs;
          final cubit = context.read<CameraAiCubit>();
          final on = s.on;
          return Scaffold(
            appBar: CsAppBar(title: Text(l.localAiCameraTitle)),
            body: ListView(
              key: const Key('cameraAi.list'),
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
                if (on == null && s.loading)
                  CsSkeleton(height: 120, radius: t.radii.cardBr)
                else if (s.oldHub)
                  CsEmptyState(
                    key: const Key('cameraAi.oldHub'),
                    icon: CsIcons.sparkle,
                    title: l.localAiCameraUpdateHub,
                  )
                else if (on == null)
                  CsEmptyState(
                    icon: CsIcons.wifiSlash,
                    title: failureText(l, s.failure),
                    actionLabel: l.commonRetry,
                    onAction: () => unawaited(cubit.load()),
                  )
                else ...[
                  CsEntrance(
                    index: 0,
                    child: CsGroup(
                      children: [
                        CsSwitchRow(
                          key: const Key('cameraAi.on'),
                          icon: CsIcons.sparkle,
                          title: l.localAiCameraSwitch,
                          subtitle: l.localAiCameraSwitchHint,
                          value: on,
                          onChanged: s.saving
                              ? null
                              : (v) => unawaited(cubit.set(on: v)),
                        ),
                      ],
                    ),
                  ),
                  CsEntrance(
                    index: 1,
                    child: CsFootnote(l.localAiCameraNote(localAiName(l))),
                  ),
                  // "Nothing leaves home" isn't so once Cloud AI describes it.
                  if (s.describe == null)
                    CsEntrance(index: 2, child: CsFootnote(localAiNotice(l))),
                  if (s.describe case final describe?)
                    CsEntrance(
                      index: 3,
                      child: DescribeChoice(
                        selected: describe,
                        onChanged: s.saving || !cubit.canDescribe
                            ? null
                            : (d) => unawaited(cubit.setDescribe(d)),
                      ),
                    ),
                ],
              ],
            ),
          );
        },
      );
}

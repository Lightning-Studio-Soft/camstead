import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/settings/presentation/cubit/camera_manage_cubit.dart';
import 'package:camstead/features/sharing/sharing_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

class CamerasSettingsScreen extends StatelessWidget {
  const CamerasSettingsScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<CameraManageCubit>(param1: hub);
        unawaited(cubit.load());
        return cubit;
      },
      child: const CamerasSettingsView(),
    ),
  );
}

/// Settings → Cameras: each camera opens its settings (owners and admins);
/// others see the list.
class CamerasSettingsView extends StatelessWidget {
  const CamerasSettingsView({super.key});

  /// A camera's settings page (name, groups, its own settings, cloud
  /// recording, remove), then the list again.
  Future<void> _manage(BuildContext context, Camera camera) async {
    final cubit = context.read<CameraManageCubit>();
    await context.push(AppRoutes.cameraSettings(camera.id), extra: camera);
    if (context.mounted) await cubit.load();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final owner = context.read<CameraManageCubit>().role.manages;
    return BlocConsumer<CameraManageCubit, CameraManageState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => switch (s.effect) {
        CameraManageEffect.renamed => CsToast.show(
          context,
          l.settingsRenamed,
          kind: CsToastKind.success,
        ),
        CameraManageEffect.removed => CsToast.show(
          context,
          l.settingsCameraRemoved,
          kind: CsToastKind.success,
        ),
        CameraManageEffect.failed => showFailure(context, s.failure),
        null => null,
      },
      builder: (context, s) => Scaffold(
        appBar: CsAppBar(title: Text(l.settingsCameras)),
        body: ListView(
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
            if (owner) ...[
              CsGroup(
                children: [
                  CsRow(
                    key: const Key('manage.groups'),
                    icon: CsIconsFill.folders,
                    title: l.sharingGroupsTitle,
                    subtitle: l.sharingGroupsEmptyHelper,
                    onTap: () => unawaited(context.push(SharingPaths.groups)),
                  ),
                ],
              ),
              CsSectionHeader(title: l.settingsCameras),
            ],
            if (s.loading)
              CsSkeleton(height: 180, radius: t.radii.cardBr)
            else if (s.cameras.isEmpty)
              CsEmptyState(
                icon: CsIconsFill.videoCamera,
                title: l.camerasEmptyTitle,
              )
            else
              CsGroup(
                children: [
                  for (final c in s.cameras)
                    CsRow(
                      key: Key('manage.${c.id}'),
                      icon: CsIconsFill.videoCamera,
                      title: c.name,
                      subtitle: joinDot([?c.model, c.host]),
                      onTap: owner
                          ? () => unawaited(_manage(context, c))
                          : null,
                    ),
                ],
              ),
            if (owner) ...[
              const SizedBox(height: CsSpace.s16),
              CsButton.secondary(
                key: const Key('manage.add'),
                label: l.camerasAdd,
                icon: CsIconsBold.plus,
                onPressed: () => unawaited(context.push(AppRoutes.addCamera)),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/detection/data/tune_log.dart';
import 'package:camstead/features/detection/detection_paths.dart';
import 'package:camstead/features/detection/presentation/cubit/busy_camera_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

/// The Cloud AI page's: the busiest camera of [hub], by name.
class BusyCameraRow extends StatelessWidget {
  const BusyCameraRow({required this.hub, super.key});

  final HubRepository hub;

  @override
  Widget build(BuildContext context) => BlocProvider(
    key: ValueKey(hub.hubId),
    create: (_) {
      final cubit = BusyCameraCubit(hub, TuneLog.of(hub));
      unawaited(cubit.load());
      return cubit;
    },
    child: const BusyCameraView(),
  );
}

/// A busy camera's one quiet row, or nothing, from the [BusyCameraCubit]
/// above: on its settings and on the Cloud AI page.
class BusyCameraView extends StatelessWidget {
  const BusyCameraView({this.named = true, super.key});

  /// Says which camera; its own settings needn't.
  final bool named;

  Future<void> _tune(BuildContext context, String cameraId) async {
    final cubit = context.read<BusyCameraCubit>();
    await context.push(DetectionPaths.tune(cameraId));
    if (!cubit.isClosed) await cubit.load();
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final busy = context.watch<BusyCameraCubit?>()?.state;
    if (busy == null) return const SizedBox.shrink();
    final events = l.detectionBusyEvents(busy.events);
    return Padding(
      padding: const EdgeInsets.only(bottom: CsSpace.s16),
      child: CsGroup(
        children: [
          CsRow(
            key: const Key('busy.row'),
            icon: CsIcons.magicWand,
            title: named
                ? l.detectionBusyTune(busy.name)
                : l.detectionTuneTitle,
            subtitle: events,
            showChevron: false,
            onTap: () => unawaited(_tune(context, busy.id)),
            trailing: IconButton(
              key: const Key('busy.dismiss'),
              tooltip: l.detectionBusyDismiss,
              icon: const Icon(CsIcons.x),
              onPressed: () =>
                  unawaited(context.read<BusyCameraCubit>().dismiss()),
            ),
          ),
        ],
      ),
    );
  }
}

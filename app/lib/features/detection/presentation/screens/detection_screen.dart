import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_zones_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/detection/data/tune_log.dart';
import 'package:camstead/features/detection/detection_paths.dart';
import 'package:camstead/features/detection/presentation/cubit/detection_cubit.dart';
import 'package:camstead/features/detection/presentation/cubit/tune_result_cubit.dart';
import 'package:camstead/features/detection/presentation/widgets/detection_controls.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

/// What the zone editor needs from the detection page.
class ZoneEditorArgs {
  const ZoneEditorArgs({
    required this.kind,
    required this.zone,
    required this.aspect,
    required this.editable,
    this.picture,
  });

  final String kind;
  final DetectionZone zone;
  final double aspect;
  final bool editable;
  final Uint8List? picture;
}

/// Camera settings → Detection: each kind the camera detects, with its
/// switch, sensitivity, delay, zone, object size and times of day, as far
/// as the camera has them.
class DetectionScreen extends StatelessWidget {
  const DetectionScreen({
    required this.cameraId,
    this.onHub = false,
    super.key,
  });
  final String cameraId;

  /// The hub's own motion zone (ADR 0112), for a camera with no settings.
  final bool onHub;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final l = context.l10n;
      if (!hub.role.manages) {
        return Scaffold(
          appBar: CsAppBar(
            title: Text(onHub ? l.detectionHubTitle : l.detectionTitle),
          ),
          body: CsEmptyState(
            icon: CsIcons.lock,
            title: l.settingsControlsOwner,
          ),
        );
      }
      return MultiBlocProvider(
        key: ValueKey(cameraId),
        providers: [
          BlocProvider(
            create: (_) {
              final cubit = DetectionCubit(hub, cameraId, onHub: onHub);
              unawaited(cubit.load());
              return cubit;
            },
          ),
          BlocProvider(
            create: (_) {
              final cubit = TuneResultCubit(hub, cameraId, TuneLog.of(hub));
              unawaited(cubit.load());
              return cubit;
            },
          ),
        ],
        child: const DetectionView(),
      );
    },
  );
}

class DetectionView extends StatelessWidget {
  const DetectionView({super.key});

  /// The guide writes the same settings: read them again after it.
  Future<void> _tune(BuildContext context) async {
    final cubit = context.read<DetectionCubit>();
    await context.push(DetectionPaths.tune(cubit.cameraId));
    if (cubit.isClosed || !context.mounted) return;
    unawaited(context.read<TuneResultCubit?>()?.load());
    await cubit.load();
  }

  @override
  Widget build(
    BuildContext context,
  ) => BlocConsumer<DetectionCubit, DetectionState>(
    listenWhen: (a, b) => a.effectId != b.effectId,
    listener: (context, s) {
      final l = context.l10n;
      switch (s.effect) {
        case DetectionEffect.saved:
          CsToast.show(context, l.detectionSaved, kind: CsToastKind.success);
        case DetectionEffect.changed:
          CsToast.show(context, l.detectionChanged, kind: CsToastKind.warning);
        case DetectionEffect.failed:
          showFailure(context, s.failure);
        case null:
          break;
      }
    },
    builder: (context, s) {
      final l = context.l10n;
      final t = context.cs;
      final cubit = context.read<DetectionCubit>();
      final settings = s.settings;
      return Scaffold(
        appBar: CsAppBar(
          title: Text(cubit.onHub ? l.detectionHubTitle : l.detectionTitle),
          actions: [
            IconButton(
              key: const Key('detection.reload'),
              tooltip: l.commonRetry,
              icon: const Icon(CsIcons.arrowClockwise),
              onPressed: s.saving || s.loading
                  ? null
                  : () => unawaited(cubit.load()),
            ),
          ],
        ),
        body: ListView(
          key: const Key('detection.list'),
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
            if (settings == null && s.loading)
              CsSkeleton(height: 420, radius: t.radii.cardBr)
            else if (s.unsupported)
              CsEmptyState(
                key: const Key('detection.unsupported'),
                icon: CsIcons.scan,
                title: l.detectionUnsupported,
              )
            // An older hub without hub-zones (ADR 0112): the camera is there.
            else if (cubit.onHub &&
                s.camera != null &&
                s.failure?.kind == FailureKind.notFound)
              CsEmptyState(
                key: const Key('detection.hubUpdate'),
                icon: CsIcons.scan,
                title: l.detectionHubUpdate,
              )
            else if (settings == null)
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
                  key: const Key('detection.ownerOnly'),
                ),
              if (cubit.hubStatus case final status?
                  when hubStatusText(l, status) != null)
                CsNotice(
                  hubStatusText(l, status)!,
                  key: const Key('detection.hubStatus'),
                ),
              // Nothing to tune where the hub can't look.
              if (cubit.canEdit &&
                  cubit.hubStatus?.motion != HubMotionBy.unavailable) ...[
                CsGroup(
                  children: [
                    CsRow(
                      key: const Key('detection.tune'),
                      icon: CsIcons.magicWand,
                      title: l.detectionTuneTitle,
                      subtitle: l.detectionTuneHint,
                      onTap: s.saving ? null : () => unawaited(_tune(context)),
                    ),
                    if (context.watch<TuneResultCubit?>()?.state case final r?)
                      CsRow(
                        key: const Key('detection.tuneResult'),
                        icon: CsIcons.chartBar,
                        title: l.detectionTuneResult,
                        subtitle: l.detectionTuneResultValue(r.before, r.after),
                      ),
                  ],
                ),
                const SizedBox(height: CsSpace.s16),
              ],
              for (final (i, type) in settings.types.indexed) ...[
                if (i > 0) const SizedBox(height: CsSpace.s16),
                CsEntrance(
                  index: i,
                  child: _TypeGroup(
                    type: s.view(type.kind) ?? type,
                    state: s,
                    editable: cubit.canEdit && !s.saving && !s.loading,
                  ),
                ),
              ],
            ],
          ],
        ),
      );
    },
  );
}

/// How the hub's motion zone works on this camera (ADR 0112), or null
/// when it's off.
String? hubStatusText(AppLocalizations l, HubZonesStatus s) =>
    switch (s.motion) {
      HubMotionBy.off => null,
      HubMotionBy.pixels => switch (s.cpuPercent) {
        final cpu? => l.detectionHubPixelsCpu(cpu.toStringAsFixed(1)),
        null => l.detectionHubPixels,
      },
      HubMotionBy.keyframes => l.detectionHubKeyframes,
      HubMotionBy.positions => l.detectionHubPositions,
      HubMotionBy.unavailable => switch (s.reason) {
        'h265' => l.detectionHubH265,
        'battery' => l.detectionHubBattery,
        'on_demand' => l.detectionHubOnDemand,
        'no_decoder' => l.detectionHubNoDecoder,
        _ => l.detectionHubNoStream,
      },
    };

/// "Whole picture", "Nowhere" or "62 % of the picture".
String zoneLabel(AppLocalizations l, DetectionZone z) {
  if (z.whole) return l.detectionZoneWhole;
  if (z.count == 0) return l.detectionZoneNone;
  return l.detectionZonePart((z.coverage * 100).round().clamp(1, 99));
}

class _TypeGroup extends StatelessWidget {
  const _TypeGroup({
    required this.type,
    required this.state,
    required this.editable,
  });

  final DetectionType type;
  final DetectionState state;
  final bool editable;

  Future<void> _zone(BuildContext context, DetectionZone zone) async {
    final cubit = context.read<DetectionCubit>();
    final cells = await context.push<String>(
      DetectionPaths.zone(cubit.cameraId, type.kind),
      extra: ZoneEditorArgs(
        kind: type.kind,
        zone: zone,
        aspect: state.aspect,
        editable: editable,
        picture: state.picture,
      ),
    );
    if (cells != null) await cubit.setZone(type.kind, cells);
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<DetectionCubit>();
    final kind = type.kind;
    final name = kindLabel(l, kind);
    final enabled = type.enabled;
    final sensitivity = type.sensitivity;
    final delay = type.delay;
    final zone = type.zone;
    final size = type.targetSize;
    final on = type.periods.where((p) => p.enabled).length;
    return CsGroup(
      children: [
        if (enabled == null)
          CsRow(
            key: Key('detection.$kind.always'),
            icon: detectionIcon(kind),
            title: name,
            value: l.detectionAlwaysOn,
          )
        else
          CsSwitchRow(
            key: Key('detection.$kind.enabled'),
            icon: detectionIcon(kind),
            title: name,
            value: enabled,
            onChanged: editable
                ? (next) => unawaited(cubit.setEnabled(kind, on: next))
                : null,
          ),
        if (!type.off) ...[
          if (sensitivity != null)
            LevelSlider(
              key: Key('detection.$kind.sensitivity'),
              icon: CsIcons.gauge,
              title: l.detectionSensitivity,
              level: sensitivity,
              label: (v) => '$v',
              onChanged: editable
                  ? (v) => unawaited(cubit.setSensitivity(kind, v))
                  : null,
            ),
          if (delay != null)
            LevelSlider(
              key: Key('detection.$kind.delay'),
              icon: CsIcons.timer,
              title: l.detectionDelay,
              level: delay,
              label: l.detectionSeconds,
              onChanged: editable
                  ? (v) => unawaited(cubit.setDelay(kind, v))
                  : null,
            ),
          if (zone != null)
            CsRow(
              key: Key('detection.$kind.zone'),
              icon: CsIcons.selection,
              title: l.detectionZone,
              value: zoneLabel(l, zone),
              onTap: state.saving
                  ? null
                  : () => unawaited(_zone(context, zone)),
            ),
          if (size != null)
            CsRow(
              key: Key('detection.$kind.size'),
              icon: CsIcons.boundingBox,
              title: l.detectionSize,
              value: size.any ? l.detectionSizeAny : l.detectionSizeCustom,
              onTap: editable
                  ? () async {
                      final next = await showTargetSizeSheet(context, size);
                      if (next != null) {
                        await cubit.setTargetSize(kind, next);
                      }
                    }
                  : null,
            ),
          if (type.periods.isNotEmpty && sensitivity != null)
            CsRow(
              key: Key('detection.$kind.periods'),
              icon: CsIcons.clock,
              title: l.detectionPeriods,
              value: on == 0 ? l.detectionPeriodsOff : l.detectionPeriodsOn(on),
              onTap: editable
                  ? () async {
                      final next = await showPeriodsSheet(
                        context,
                        type.periods,
                        sensitivity,
                      );
                      if (next != null) await cubit.setPeriods(kind, next);
                    }
                  : null,
            ),
        ],
      ],
    );
  }
}

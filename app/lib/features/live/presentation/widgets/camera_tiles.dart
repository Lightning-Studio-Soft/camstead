import 'dart:async';

import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/features/alerts/presentation/cubit/alerts_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_summary_cubit.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_summary_labels.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_offer.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/camera_cloud_cubit.dart';
import 'package:camstead/features/detection/detection_paths.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/widgets/camera_quick_sheets.dart';
import 'package:camstead/features/live/presentation/widgets/ptz_joystick.dart';
import 'package:camstead/features/local_ai/local_ai_paths.dart';
import 'package:camstead/features/local_ai/presentation/widgets/local_ai_name.dart';
import 'package:camstead/features/ptz/presentation/widgets/preset_strip.dart';
import 'package:camstead/features/ptz/ptz_routes.dart';
import 'package:camstead/features/siren/siren_routes.dart';
import 'package:camstead/features/sound_alerts/sound_alerts_routes.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

/// Under the video, what this camera does in a few big tiles (2026-12-04):
/// Detection, Siren, the hub's Recording, Cloud recording and Alerts, each with
/// its state and a short sheet (2026-12-15), and on a phone a Controls tile
/// that opens the joystick and presets in place.
///
/// Owners and admins see the settings tiles, the owner with an account the
/// cloud's; every role sees its Alerts; anyone who can steer sees
/// Controls. [ptz]: the joystick and presets live behind Controls (a
/// phone); beside the video (a wide window) they have their own column.
class CameraTiles extends StatefulWidget {
  const CameraTiles({required this.state, required this.ptz, super.key});
  final LiveState state;
  final bool ptz;

  @override
  State<CameraTiles> createState() => _CameraTilesState();
}

class _CameraTilesState extends State<CameraTiles> {
  var _controlsOpen = false;

  /// One of its settings pages. `CameraView` reads the tiles again when it
  /// shows again, whatever covered it.
  Future<void> _open(String path, {Object? extra}) async {
    if (mounted) await context.push<Object?>(path, extra: extra);
  }

  /// A sheet the tiles open, then they read again: what it changed, and what
  /// the phone's settings did meanwhile. (A sheet doesn't cover the page.)
  Future<void> _then(Future<Object?> Function(BuildContext) show) async {
    final summary = context.read<CameraSummaryCubit>();
    final cloud = context.read<CameraCloudCubit?>();
    final alerts = context.read<AlertsCubit?>();
    final hub = context.read<LiveCubit>().hub;
    final camera = widget.state.camera!;
    await show(context);
    await readTilesAgain(
      hub: hub,
      camera: camera,
      summary: summary,
      cloud: cloud,
      alerts: alerts,
    );
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final s = widget.state;
    final camera = s.camera;
    if (camera == null) return const SizedBox.shrink();
    final cubit = context.read<LiveCubit>();
    final caps = camera.capabilities;
    final summary = context.watch<CameraSummaryCubit>().state;
    final cloud = context.watch<CameraCloudCubit?>()?.state;
    final alerts = context.watch<AlertsCubit?>()?.state;
    final locale = Localizations.localeOf(context).toString();
    final live = cubit.hub.permissionsOn(s.cameraId).live;
    final steer =
        widget.ptz && cubit.controls && live && caps.canMove && camera.isOnline;
    final tiles = <Widget>[
      if (cubit.manages) ...[
        _Tile(
          key: const Key('live.tile.detection'),
          icon: CsIconsFill.scan,
          kinds: summary.kinds,
          label: l.liveTileDetection,
          value: switch (summary.kinds) {
            final k? => kindsValue(l, k),
            null => null,
          },
          onTap: () => unawaited(
            showDetectionSheet(context, camera: camera, open: _open),
          ),
        ),
        if (caps.siren && caps.sirenSettings)
          _Tile(
            key: const Key('live.tile.siren'),
            icon: CsIconsFill.siren,
            label: l.liveTileSiren,
            value: switch (summary.sirenAuto) {
              final on? => onOffValue(l, on: on),
              null => null,
            },
            onTap: () => unawaited(_open(SirenPaths.settings(camera.id))),
          ),
        _Tile(
          key: const Key('live.tile.recording'),
          icon: CsIconsFill.hardDrives,
          // The hub's, so it can't be mistaken for the cloud's.
          label: hubRecordingLabel(l),
          value: switch (summary.record) {
            final r? => recordValue(l, r),
            null => null,
          },
          onTap: () => unawaited(
            _then(
              (c) => showHubRecordingSheet(
                c,
                camera: camera,
                summary: context.read<CameraSummaryCubit>(),
                open: _open,
              ),
            ),
          ),
        ),
      ],
      if (cloud != null && cloudRecordingForCamera(cubit.hub, camera))
        _Tile(
          key: const Key('live.tile.cloud'),
          icon: CsIconsFill.cloudArrowUp,
          label: l.liveTileCloud,
          value: cloudValue(l, cloud),
          onTap: () => unawaited(
            _then(
              (c) => showCameraCloudSheet(
                c,
                camera: camera,
                cloud: context.read<CameraCloudCubit?>()!,
                open: _open,
              ),
            ),
          ),
        ),
      if (alerts != null)
        _Tile(
          key: const Key('live.tile.alerts'),
          icon: alerts.access == AlertAccess.off
              ? CsIcons.bellSlash
              : alerts.of(camera).anyOn && alerts.snoozed(camera)
              ? CsIconsFill.bellZ
              : CsIconsFill.bell,
          label: l.liveTileAlerts,
          value: alertsValue(l, alerts, camera.id, locale),
          onTap: () => unawaited(
            _then(
              (c) => showCameraAlertsSheet(
                c,
                camera: camera,
                alerts: context.read<AlertsCubit?>()!,
                open: _open,
              ),
            ),
          ),
        ),
      if (steer)
        _Tile(
          key: const Key('live.tile.controls'),
          icon: CsIconsFill.arrowsOutCardinal,
          label: l.liveTileControls,
          value: l.livePtz,
          selected: _controlsOpen,
          onTap: () => setState(() => _controlsOpen = !_controlsOpen),
        ),
    ];
    if (tiles.isEmpty) return const SizedBox.shrink();
    final open = steer && _controlsOpen;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _TileGrid(tiles: tiles),
        AnimatedSize(
          duration: CsMotion.of(context, CsMotion.base),
          curve: CsMotion.baseCurve,
          alignment: Alignment.topCenter,
          child: open
              ? Padding(
                  padding: const EdgeInsets.only(top: CsSpace.s20),
                  child: LivePtzPanel(state: s),
                )
              : const SizedBox(width: double.infinity),
        ),
      ],
    );
  }
}

/// Reads what the camera page's tiles say again (nothing once it's gone).
Future<void> readTilesAgain({
  required HubRepository hub,
  required Camera camera,
  required CameraSummaryCubit summary,
  CameraCloudCubit? cloud,
  AlertsCubit? alerts,
}) async {
  await Future.wait([
    if (!summary.isClosed) summary.refresh(),
    if (cloud != null &&
        !cloud.isClosed &&
        cloudRecordingForCamera(hub, camera))
      cloud.load(camera),
    ?alerts?.load(pictures: false),
  ]);
}

/// How many tiles go in a row of [width] for [count] tiles: as many as fit
/// (three at most), spread over the fewest rows, so 4 are two by two and 5
/// or 6 three and two or three. At large text a tile needs more room, so a
/// phone gets one a row and a tablet two.
@visibleForTesting
int tileColumns(int count, double width, {required bool big}) {
  const gap = CsSpace.s12;
  final least = big ? 200.0 : 96.0;
  final fit = ((width + gap) / (least + gap)).floor().clamp(1, 3);
  if (count <= fit) return count < 1 ? 1 : count;
  final rows = (count / fit).ceil();
  return (count / rows).ceil();
}

/// The tiles in rows ([tileColumns]); a short last row's tiles share it.
class _TileGrid extends StatelessWidget {
  const _TileGrid({required this.tiles});
  final List<Widget> tiles;

  @override
  Widget build(BuildContext context) {
    final big = MediaQuery.textScalerOf(context).scale(10) > 13;
    return LayoutBuilder(
      builder: (context, box) {
        final perRow = tileColumns(tiles.length, box.maxWidth, big: big);
        final rows = <Widget>[
          for (var i = 0; i < tiles.length; i += perRow)
            IntrinsicHeight(
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  for (var j = i; j < i + perRow && j < tiles.length; j++) ...[
                    if (j > i) const SizedBox(width: CsSpace.s12),
                    Expanded(child: tiles[j]),
                  ],
                ],
              ),
            ),
        ];
        return Column(
          key: const Key('live.tiles'),
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            for (final (i, r) in rows.indexed) ...[
              if (i > 0) const SizedBox(height: CsSpace.s12),
              r,
            ],
          ],
        );
      },
    );
  }
}

/// One big tile: its icon (or the kinds that are on), a label and the
/// value; no value while it isn't known.
class _Tile extends StatelessWidget {
  const _Tile({
    required this.icon,
    required this.label,
    required this.value,
    required this.onTap,
    this.kinds,
    this.selected = false,
    super.key,
  });

  final IconData icon;
  final String label;
  final String? value;
  final VoidCallback onTap;

  /// Detection's kinds: their icons instead of [icon].
  final List<String>? kinds;
  final bool selected;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final kinds = this.kinds;
    final value = this.value;
    final iconColor = selected ? c.onPrimary : c.primary;
    return CsPressable(
      onTap: onTap,
      borderRadius: t.radii.cardBr,
      semanticsLabel: value == null ? label : '$label, $value',
      child: ExcludeSemantics(
        child: AnimatedContainer(
          duration: CsMotion.of(context, CsMotion.fast),
          padding: const EdgeInsets.all(CsSpace.s12),
          decoration: BoxDecoration(
            color: selected ? c.primary : c.surfaceRaised,
            borderRadius: t.radii.cardBr,
            boxShadow: t.shadowSoft,
            border: t.isDark && !selected
                ? Border.all(color: c.line.withValues(alpha: 0.7))
                : null,
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              if (kinds != null && kinds.isNotEmpty)
                Wrap(
                  spacing: CsSpace.s4,
                  children: [
                    for (final k in kinds.take(4))
                      Icon(
                        detectionIcon(k),
                        key: ValueKey('live.tile.kind.$k'),
                        size: CsSpace.s24,
                        color: iconColor,
                      ),
                  ],
                )
              else
                Icon(icon, size: CsSpace.s24, color: iconColor),
              const SizedBox(height: CsSpace.s8),
              Text(
                label,
                style: t.text.caption.copyWith(
                  color: selected ? c.onPrimary : c.inkMuted,
                ),
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
              ),
              AnimatedSwitcher(
                duration: CsMotion.of(context, CsMotion.fast),
                child: Text(
                  value ?? '',
                  key: ValueKey(value),
                  style: t.text.itemTitle.copyWith(
                    color: selected ? c.onPrimary : c.ink,
                  ),
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Detection's pages for this camera in a sheet: what the camera (or the
/// hub) counts, sound alerts, and the hub's local AI.
Future<void> showDetectionSheet(
  BuildContext context, {
  required Camera camera,
  required Future<void> Function(String path, {Object? extra}) open,
}) {
  final l = context.l10n;
  final caps = camera.capabilities;
  return showCsSheet<void>(
    context,
    title: l.liveTileDetection,
    builder: (sheet) {
      void go(String path) {
        Navigator.of(sheet).pop();
        unawaited(open(path));
      }

      return CsGroup(
        children: [
          if (caps.detectionSettings)
            CsRow(
              key: const Key('live.detection.camera'),
              icon: CsIcons.scan,
              title: l.detectionTitle,
              subtitle: l.detectionHint,
              onTap: () => go(DetectionPaths.detection(camera.id)),
            )
          else
            CsRow(
              key: const Key('live.detection.hub'),
              icon: CsIcons.scan,
              title: l.detectionHubTitle,
              subtitle: l.detectionHubHint,
              onTap: () => go(DetectionPaths.hubMotion(camera.id)),
            ),
          if (camera.streams.isNotEmpty)
            CsRow(
              key: const Key('live.detection.sound'),
              icon: CsIcons.speakerHigh,
              title: l.soundAlertsTitle,
              subtitle: l.soundAlertsHint,
              onTap: () => go(SoundAlertsPaths.settings(camera.id)),
            ),
          CsRow(
            key: const Key('live.detection.ai'),
            icon: CsIcons.sparkle,
            title: localAiName(l),
            onTap: () => go(LocalAiPaths.settings),
          ),
        ],
      );
    },
  );
}

/// The joystick, its one line and the presets: behind Controls on a
/// phone, in the side column on a wide window. Dimmed while there's no
/// picture to steer.
class LivePtzPanel extends StatelessWidget {
  const LivePtzPanel({required this.state, super.key});
  final LiveState state;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<LiveCubit>();
    final ptz = state.camera!.capabilities.ptz!;
    final noVideo =
        state.phase == LivePhase.failed &&
        state.failure?.code == LiveCubit.codecUnsupportedCode;
    return IgnorePointer(
      ignoring: noVideo,
      child: Opacity(
        opacity: noVideo ? CsOpacity.dimmed : 1,
        child: Column(
          children: [
            Center(
              child: PtzJoystick(
                key: const Key('live.joystick'),
                semanticsLabel: l.livePtz,
                pan: ptz.pan,
                tilt: ptz.tilt,
                onDirection: (d) =>
                    d == null ? cubit.ptzRelease() : cubit.ptzPress(d),
              ),
            ),
            const SizedBox(height: CsSpace.s8),
            Text(
              l.livePtzHelper,
              style: t.text.caption,
              textAlign: TextAlign.center,
            ),
            const SizedBox(height: CsSpace.s20),
            // Presets one tap away (2026-10-17).
            if (ptz.presets || ptz.guard) ...[
              PresetStrip(
                hub: cubit.hub,
                cameraId: state.cameraId,
                onPreset: cubit.goToPreset,
                onGuard: ptz.guard ? cubit.goToGuard : null,
                // Owners and admins rename and delete them in Pan and tilt.
                onEdit: () => context.push(PtzPaths.settings(state.cameraId)),
              ),
              const SizedBox(height: CsSpace.s20),
            ],
          ],
        ),
      ),
    );
  }
}

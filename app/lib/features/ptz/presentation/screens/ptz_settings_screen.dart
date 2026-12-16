import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/detection/presentation/widgets/detection_controls.dart';
import 'package:camstead/features/ptz/presentation/cubit/ptz_settings_cubit.dart';
import 'package:camstead/features/ptz/presentation/widgets/ptz_sheets.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Camera settings → Pan and tilt: presets, the guard position, the
/// patrol, auto tracking and calibration, as far as the camera has them.
class PtzSettingsScreen extends StatelessWidget {
  const PtzSettingsScreen({required this.cameraId, super.key});
  final String cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final l = context.l10n;
      if (!hub.role.manages) {
        return Scaffold(
          appBar: CsAppBar(title: Text(l.ptzTitle)),
          body: CsEmptyState(
            icon: CsIcons.lock,
            title: l.settingsControlsOwner,
          ),
        );
      }
      return BlocProvider(
        key: ValueKey(cameraId),
        create: (_) {
          final cubit = PtzSettingsCubit(hub, cameraId);
          unawaited(cubit.load());
          return cubit;
        },
        child: const PtzSettingsView(),
      );
    },
  );
}

class PtzSettingsView extends StatelessWidget {
  const PtzSettingsView({super.key});

  @override
  Widget build(BuildContext context) =>
      BlocConsumer<PtzSettingsCubit, PtzSettingsState>(
        listenWhen: (a, b) => a.effectId != b.effectId,
        listener: (context, s) {
          final l = context.l10n;
          switch (s.effect) {
            case PtzEffect.saved:
              CsToast.show(context, l.ptzSaved, kind: CsToastKind.success);
            case PtzEffect.renamed:
              CsToast.show(
                context,
                l.ptzPresetRenamed,
                kind: CsToastKind.success,
              );
            case PtzEffect.deleted:
              CsToast.show(context, l.ptzPresetDeleted);
            case PtzEffect.calibrating:
              CsToast.show(context, l.ptzCalibrating);
            case PtzEffect.changed:
              CsToast.show(context, l.ptzChanged, kind: CsToastKind.warning);
            case PtzEffect.failed:
              showFailure(context, s.failure);
            case null:
              break;
          }
        },
        builder: (context, s) {
          final l = context.l10n;
          final t = context.cs;
          final cubit = context.read<PtzSettingsCubit>();
          final caps = s.caps;
          return Scaffold(
            appBar: CsAppBar(
              title: Text(l.ptzTitle),
              actions: [
                IconButton(
                  key: const Key('ptz.reload'),
                  tooltip: l.commonRetry,
                  icon: const Icon(CsIcons.arrowClockwise),
                  onPressed: s.busy || s.loading
                      ? null
                      : () => unawaited(cubit.load()),
                ),
              ],
            ),
            body: ListView(
              key: const Key('ptz.list'),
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
                if (s.camera == null && s.loading)
                  CsSkeleton(height: 420, radius: t.radii.cardBr)
                else if (s.camera == null)
                  CsEmptyState(
                    icon: CsIcons.wifiSlash,
                    title: failureText(l, s.failure),
                    actionLabel: l.commonRetry,
                    onAction: () => unawaited(cubit.load()),
                  )
                else if (caps == null)
                  CsEmptyState(
                    key: const Key('ptz.unsupported'),
                    icon: CsIcons.arrowsOutCardinal,
                    title: l.ptzUnsupported,
                  )
                // A section that didn't load isn't one it lacks.
                else if (s.loadFailure case final f?)
                  CsEmptyState(
                    key: const Key('ptz.failed'),
                    icon: CsIcons.wifiSlash,
                    title: failureText(l, f),
                    actionLabel: l.commonRetry,
                    onAction: () => unawaited(cubit.load()),
                  )
                else if (!_hasAny(caps))
                  CsEmptyState(
                    key: const Key('ptz.nothing'),
                    icon: CsIcons.arrowsOutCardinal,
                    title: l.ptzNothing,
                    helper: l.ptzNothingHint,
                  )
                else
                  ..._sections(context, s, caps),
              ],
            ),
          );
        },
      );

  List<Widget> _sections(
    BuildContext context,
    PtzSettingsState s,
    PtzCapabilities caps,
  ) {
    final l = context.l10n;
    final editable = !s.busy && !s.loading;
    final guard = s.guard;
    final patrol = s.patrol;
    final tracking = caps.tracking && s.tracking != null;
    // Only what the camera has; what it hasn't is said once, at the end
    // (as in Camera settings).
    final sections = <Widget>[
      if (caps.presets) ...[
        CsSectionHeader(title: l.ptzPresets),
        _Presets(state: s, editable: editable),
      ],
      if (caps.guard && guard != null) ...[
        CsSectionHeader(title: l.ptzGuard),
        _Guard(guard: guard, editable: editable),
      ],
      if (caps.patrol && patrol != null) ...[
        CsSectionHeader(title: l.ptzPatrol),
        _Patrol(state: s, patrol: patrol, editable: editable),
      ],
      if (tracking || caps.calibrate) ...[
        const SizedBox(height: CsSpace.s16),
        _More(state: s, editable: editable),
      ],
      if (!caps.presets ||
          !caps.guard ||
          !caps.patrol ||
          !tracking ||
          !caps.calibrate)
        CsFootnote(l.camerasSomeMissing, key: const Key('ptz.missing')),
    ];
    return [
      for (final (i, w) in sections.indexed) CsEntrance(index: i, child: w),
    ];
  }
}

/// Anything to set: presets, a guard, a patrol, tracking or calibration.
bool _hasAny(PtzCapabilities c) =>
    c.presets || c.guard || c.patrol || c.tracking || c.calibrate;

class _Presets extends StatelessWidget {
  const _Presets({required this.state, required this.editable});
  final PtzSettingsState state;
  final bool editable;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<PtzSettingsCubit>();
    final presets = state.presets;
    if (presets == null) {
      // A camera that goes to presets by number but can't list them.
      return CsGroup(
        children: [
          CsRow(
            key: const Key('ptz.presets.unlisted'),
            icon: CsIcons.mapPin,
            title: l.ptzPresetsListOnly,
            showChevron: false,
          ),
        ],
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsGroup(
          children: [
            if (presets.presets.isEmpty)
              CsRow(
                key: const Key('ptz.presets.empty'),
                icon: CsIcons.mapPin,
                title: l.ptzPresetsNone,
                showChevron: false,
              ),
            for (final p in presets.presets)
              CsRow(
                key: Key('ptz.preset.${p.id}'),
                icon: CsIcons.mapPin,
                title: p.name,
                onTap: editable
                    ? () => unawaited(
                        showPresetActions(
                          context,
                          preset: p,
                          maxNameLength: presets.maxNameLength,
                          rename: (name) => cubit.renamePreset(p.id, name),
                          delete: () => cubit.deletePreset(p.id),
                        ),
                      )
                    : null,
              ),
          ],
        ),
        CsFootnote(l.ptzPresetsFromLive),
      ],
    );
  }
}

class _Guard extends StatelessWidget {
  const _Guard({required this.guard, required this.editable});
  final PtzGuard guard;
  final bool editable;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<PtzSettingsCubit>();
    // An ONVIF home position (ADR 0051): there to set and go to, but the
    // camera never goes back by itself (`returnAfter` 0 to 0).
    final returns = guard.returnAfter.max > 0;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsGroup(
          children: [
            if (returns) ...[
              CsSwitchRow(
                key: const Key('ptz.guard.enabled'),
                icon: CsIcons.arrowUUpLeft,
                title: l.ptzGuardReturn,
                subtitle: guard.set ? null : l.ptzGuardNotSet,
                value: guard.enabled,
                onChanged: editable && (guard.set || guard.enabled)
                    ? (on) => unawaited(cubit.setGuardEnabled(on: on))
                    : null,
              ),
              LevelSlider(
                key: const Key('ptz.guard.after'),
                icon: CsIcons.timer,
                title: l.ptzGuardAfter,
                level: guard.returnAfter,
                label: l.ptzSeconds,
                onChanged: editable
                    ? (v) => unawaited(cubit.setGuardReturn(v))
                    : null,
              ),
            ],
            CsRow(
              key: const Key('ptz.guard.setHere'),
              icon: CsIcons.crosshair,
              title: l.ptzGuardSetHere,
              subtitle: l.ptzGuardSetHereHint,
              onTap: editable
                  ? () async {
                      final ok = await showCsConfirm(
                        context,
                        title: l.ptzGuardSetTitle,
                        helper: l.ptzGuardSetHereHint,
                        confirmLabel: l.ptzGuardSet,
                        cancelLabel: l.commonCancel,
                        destructive: false,
                        confirmKey: const Key('ptz.guard.confirm'),
                      );
                      if (ok) await cubit.setGuardHere();
                    }
                  : null,
            ),
            if (guard.set)
              CsRow(
                key: const Key('ptz.guard.go'),
                icon: CsIcons.houseLine,
                title: l.ptzGuardGo,
                onTap: () => unawaited(cubit.goToGuard()),
              ),
          ],
        ),
      ],
    );
  }
}

class _Patrol extends StatelessWidget {
  const _Patrol({
    required this.state,
    required this.patrol,
    required this.editable,
  });
  final PtzSettingsState state;
  final PtzPatrol patrol;
  final bool editable;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<PtzSettingsCubit>();
    final presets = state.presets?.presets ?? const <PtzPreset>[];
    return CsGroup(
      children: [
        CsSwitchRow(
          key: const Key('ptz.patrol.running'),
          icon: CsIcons.path,
          title: l.ptzPatrolRunning,
          subtitle: patrol.stops.length < 2 ? l.ptzPatrolNeedsTwo : null,
          value: patrol.running,
          onChanged: editable && (patrol.stops.length >= 2 || patrol.running)
              ? (on) => unawaited(cubit.setPatrolRunning(on: on))
              : null,
        ),
        CsRow(
          key: const Key('ptz.patrol.stops'),
          icon: CsIcons.mapPinLine,
          title: l.ptzPatrolStops,
          value: patrol.stops.isEmpty
              ? l.ptzPatrolStopCount(0)
              : patrol.stops.map((x) => state.presetName(x.preset)).join(', '),
          onTap: editable && presets.length >= 2
              ? () async {
                  final stops = await showPatrolSheet(
                    context,
                    patrol: patrol,
                    presets: presets,
                  );
                  if (stops != null) await cubit.setPatrolStops(stops);
                }
              : null,
        ),
      ],
    );
  }
}

/// Tracking and calibration.
class _More extends StatelessWidget {
  const _More({required this.state, required this.editable});
  final PtzSettingsState state;
  final bool editable;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<PtzSettingsCubit>();
    final caps = state.caps;
    final tracking = state.tracking;
    return CsGroup(
      children: [
        if (caps?.tracking == true && tracking != null)
          CsSwitchRow(
            key: const Key('ptz.tracking'),
            icon: CsIcons.target,
            title: l.ptzTracking,
            subtitle: l.ptzTrackingHint,
            value: tracking,
            onChanged: editable
                ? (on) => unawaited(cubit.setTracking(on: on))
                : null,
          ),
        if (caps?.calibrate == true)
          CsRow(
            key: const Key('ptz.calibrate'),
            icon: CsIcons.compass,
            title: l.ptzCalibrate,
            subtitle: l.ptzCalibrateHint,
            onTap: editable
                ? () async {
                    final ok = await showCsConfirm(
                      context,
                      title: l.ptzCalibrateTitle,
                      helper: l.ptzCalibrateHint,
                      confirmLabel: l.ptzCalibrate,
                      cancelLabel: l.commonCancel,
                      destructive: false,
                      confirmKey: const Key('ptz.calibrate.confirm'),
                    );
                    if (ok) await cubit.calibrate();
                  }
                : null,
          ),
      ],
    );
  }
}

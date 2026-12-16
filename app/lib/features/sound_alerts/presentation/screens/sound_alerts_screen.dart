import 'dart:async';

import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/sound_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/detection/presentation/widgets/detection_controls.dart';
import 'package:camstead/features/sound_alerts/presentation/cubit/sound_alerts_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Why the hub can't listen to the camera, or hear crying (ADR 0117).
String? soundUnavailableText(AppLocalizations l, String? reason) =>
    switch (reason) {
      null => null,
      'on_demand' => l.soundAlertsOnDemand,
      _ => l.soundAlertsNoVideo,
    };

String? cryUnavailableText(AppLocalizations l, String? reason) =>
    switch (reason) {
      null => null,
      'slow' => l.soundAlertsCrySlow,
      'no_model' => l.soundAlertsCryNoModel,
      _ => l.soundAlertsCryFailed,
    };

/// Camera settings → Sound alerts: loud sounds and crying, heard by the
/// hub in the camera's sound, for any brand.
class SoundAlertsScreen extends StatelessWidget {
  const SoundAlertsScreen({required this.cameraId, super.key});
  final String cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final l = context.l10n;
      if (!hub.role.manages) {
        return Scaffold(
          appBar: CsAppBar(title: Text(l.soundAlertsTitle)),
          body: CsEmptyState(
            icon: CsIcons.lock,
            title: l.settingsControlsOwner,
          ),
        );
      }
      return BlocProvider(
        key: ValueKey(cameraId),
        create: (_) {
          final cubit = SoundAlertsCubit(hub, cameraId);
          unawaited(cubit.load());
          return cubit;
        },
        child: const SoundAlertsView(),
      );
    },
  );
}

class SoundAlertsView extends StatelessWidget {
  const SoundAlertsView({super.key});

  @override
  Widget build(BuildContext context) =>
      BlocConsumer<SoundAlertsCubit, SoundAlertsState>(
        listenWhen: (a, b) => a.effectId != b.effectId,
        listener: (context, s) {
          final l = context.l10n;
          switch (s.effect) {
            case SoundAlertsEffect.saved:
              CsToast.show(
                context,
                l.soundAlertsSaved,
                kind: CsToastKind.success,
              );
            case SoundAlertsEffect.failed:
              showFailure(context, s.failure);
            case null:
              break;
          }
        },
        builder: (context, s) {
          final l = context.l10n;
          final t = context.cs;
          final cubit = context.read<SoundAlertsCubit>();
          final view = s.view;
          return Scaffold(
            appBar: CsAppBar(title: Text(l.soundAlertsTitle)),
            body: ListView(
              key: const Key('soundAlerts.list'),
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
                if (view == null && s.loading)
                  CsSkeleton(height: 240, radius: t.radii.cardBr)
                else if (s.oldHub)
                  CsEmptyState(
                    key: const Key('soundAlerts.oldHub'),
                    icon: CsIcons.ear,
                    title: l.soundAlertsUpdateHub,
                  )
                else if (view == null)
                  CsEmptyState(
                    icon: CsIcons.wifiSlash,
                    title: failureText(l, s.failure),
                    actionLabel: l.commonRetry,
                    onAction: () => unawaited(cubit.load()),
                  )
                else
                  ..._body(context, view, editable: !s.saving),
              ],
            ),
          );
        },
      );

  List<Widget> _body(
    BuildContext context,
    SoundDetection s, {
    required bool editable,
  }) {
    final l = context.l10n;
    final cubit = context.read<SoundAlertsCubit>();
    final unavailable = soundUnavailableText(l, s.unavailable);
    final cryOff = cryUnavailableText(l, s.cryUnavailable);
    final can = editable && unavailable == null;
    final parts = <Widget>[
      CsGroup(
        children: [
          CsSwitchRow(
            key: const Key('soundAlerts.loud'),
            icon: CsIcons.speakerHigh,
            title: l.soundAlertsLoud,
            subtitle: l.soundAlertsLoudHint,
            value: s.loud,
            onChanged: can ? (on) => unawaited(cubit.setLoud(on: on)) : null,
          ),
          CsSwitchRow(
            key: const Key('soundAlerts.cry'),
            icon: detectionIcon('cry', fill: false),
            title: l.soundAlertsCry,
            subtitle: cryOff ?? l.soundAlertsCryHint,
            value: s.cry && cryOff == null,
            onChanged: can && cryOff == null
                ? (on) => unawaited(cubit.setCry(on: on))
                : null,
          ),
          if (s.any && unavailable == null)
            LevelSlider(
              key: const Key('soundAlerts.sensitivity'),
              icon: CsIcons.waveform,
              title: l.soundAlertsSensitivity,
              level: DetectionLevel(
                value: s.sensitivity,
                min: SoundDetection.minSensitivity,
                max: SoundDetection.maxSensitivity,
              ),
              label: (v) => '$v',
              onChanged: can ? (v) => unawaited(cubit.setSensitivity(v)) : null,
            ),
        ],
      ),
      CsFootnote(unavailable ?? l.soundAlertsSensitivityHint),
      CsFootnote(l.soundAlertsPrivate),
    ];
    return [for (final (i, w) in parts.indexed) CsEntrance(index: i, child: w)];
  }
}

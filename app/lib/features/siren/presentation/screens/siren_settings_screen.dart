import 'dart:async';

import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/detection/presentation/widgets/detection_controls.dart';
import 'package:camstead/features/siren/presentation/cubit/siren_settings_cubit.dart';
import 'package:camstead/features/siren/presentation/widgets/week_grid.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// "Always", "Never" or "40 h a week".
String sirenHoursLabel(AppLocalizations l, SirenSchedule s) {
  if (s.always) return l.sirenAlways;
  if (s.never) return l.sirenNever;
  return l.sirenHours(s.count);
}

/// Opens one detection's week; resolves with its new hours.
Future<String?> showSirenScheduleSheet(
  BuildContext context,
  SirenSchedule schedule,
) {
  final l = context.l10n;
  return showCsSheet<String>(
    context,
    title: l.sirenScheduleTitle(kindLabel(l, schedule.kind)),
    scrollable: true,
    builder: (_) => WeekForm(initial: schedule.hours),
  );
}

/// Camera settings → Siren: the camera's alarm switch, volume and when
/// each detection sounds it, and how many times it plays when sounded from
/// the app. Nothing here makes a sound.
class SirenSettingsScreen extends StatelessWidget {
  const SirenSettingsScreen({required this.cameraId, super.key});
  final String cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final l = context.l10n;
      if (!hub.role.manages) {
        return Scaffold(
          appBar: CsAppBar(title: Text(l.sirenTitle)),
          body: CsEmptyState(
            icon: CsIcons.lock,
            title: l.settingsControlsOwner,
          ),
        );
      }
      return BlocProvider(
        key: ValueKey(cameraId),
        create: (_) {
          final cubit = SirenSettingsCubit(hub, cameraId);
          unawaited(cubit.load());
          return cubit;
        },
        child: const SirenSettingsView(),
      );
    },
  );
}

class SirenSettingsView extends StatelessWidget {
  const SirenSettingsView({super.key});

  @override
  Widget build(BuildContext context) =>
      BlocConsumer<SirenSettingsCubit, SirenSettingsState>(
        listenWhen: (a, b) => a.effectId != b.effectId,
        listener: (context, s) {
          final l = context.l10n;
          switch (s.effect) {
            case SirenEffect.saved:
              CsToast.show(context, l.sirenSaved, kind: CsToastKind.success);
            case SirenEffect.changed:
              CsToast.show(context, l.sirenChanged, kind: CsToastKind.warning);
            case SirenEffect.failed:
              showFailure(context, s.failure);
            case null:
              break;
          }
        },
        builder: (context, s) {
          final l = context.l10n;
          final t = context.cs;
          final cubit = context.read<SirenSettingsCubit>();
          final view = s.view;
          return Scaffold(
            appBar: CsAppBar(
              title: Text(l.sirenTitle),
              actions: [
                IconButton(
                  key: const Key('siren.reload'),
                  tooltip: l.commonRetry,
                  icon: const Icon(CsIcons.arrowClockwise),
                  onPressed: s.saving || s.loading
                      ? null
                      : () => unawaited(cubit.load()),
                ),
              ],
            ),
            body: ListView(
              key: const Key('siren.list'),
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
                  CsSkeleton(height: 360, radius: t.radii.cardBr)
                else if (s.unsupported)
                  CsEmptyState(
                    key: const Key('siren.unsupported'),
                    icon: CsIcons.siren,
                    title: l.sirenUnsupported,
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
    SirenSettings s, {
    required bool editable,
  }) {
    final l = context.l10n;
    final cubit = context.read<SirenSettingsCubit>();
    final enabled = s.enabled;
    final volume = s.volume;
    final parts = <Widget>[
      CsGroup(
        children: [
          if (enabled != null)
            CsSwitchRow(
              key: const Key('siren.enabled'),
              icon: CsIcons.siren,
              title: l.sirenAlarm,
              subtitle: l.sirenAlarmHint,
              value: enabled,
              onChanged: editable
                  ? (on) => unawaited(cubit.setEnabled(on: on))
                  : null,
            ),
          if (volume != null)
            LevelSlider(
              key: const Key('siren.volume'),
              icon: CsIcons.speakerHigh,
              title: l.sirenVolume,
              level: volume,
              label: (v) => '$v',
              onChanged: editable ? (v) => unawaited(cubit.setVolume(v)) : null,
            ),
          LevelSlider(
            key: const Key('siren.plays'),
            icon: CsIcons.repeat,
            title: l.sirenPlays,
            level: s.plays,
            label: l.sirenPlaysValue,
            onChanged: editable ? (v) => unawaited(cubit.setPlays(v)) : null,
          ),
        ],
      ),
      CsFootnote(volume != null ? l.sirenVolumeHint : l.sirenPlaysHint),
      if (s.schedule.isNotEmpty) ...[
        CsSectionHeader(title: l.sirenWhen),
        CsGroup(
          children: [
            for (final x in s.schedule)
              CsRow(
                key: Key('siren.schedule.${x.kind}'),
                icon: detectionIcon(x.kind, fill: false),
                title: kindLabel(l, x.kind),
                value: sirenHoursLabel(l, x),
                onTap: editable
                    ? () async {
                        final hours = await showSirenScheduleSheet(context, x);
                        if (hours != null) {
                          await cubit.setSchedule(x.kind, hours);
                        }
                      }
                    : null,
              ),
          ],
        ),
      ] else if (!s.onCamera) ...[
        const SizedBox(height: CsSpace.s16),
        CsGroup(
          children: [
            CsRow(
              key: const Key('siren.noAlarms'),
              icon: CsIcons.calendarDots,
              title: l.sirenNoAlarms,
              showChevron: false,
            ),
          ],
        ),
      ],
      CsFootnote(l.sirenSilent),
    ];
    return [for (final (i, w) in parts.indexed) CsEntrance(index: i, child: w)];
  }
}

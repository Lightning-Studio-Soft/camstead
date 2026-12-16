import 'dart:async';

import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/detection/presentation/widgets/detection_controls.dart';
import 'package:camstead/features/light/presentation/cubit/light_settings_cubit.dart';
import 'package:camstead/features/settings/presentation/widgets/schedule_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

String lightModeLabel(AppLocalizations l, LightMode m) => switch (m) {
  LightMode.off => l.lightModeOff,
  LightMode.motion => l.lightModeMotion,
  LightMode.night => l.lightModeNight,
  LightMode.schedule => l.lightModeSchedule,
  LightMode.other => l.lightModeOther,
};

IconData lightModeIcon(LightMode m) => switch (m) {
  LightMode.off => CsIcons.handPointing,
  LightMode.motion => CsIcons.personSimpleWalk,
  LightMode.night => CsIcons.moon,
  LightMode.schedule => CsIcons.clock,
  LightMode.other => CsIcons.question,
};

/// [v] to the nearest 10 s inside [range].
int _step(int v, DetectionLevel range) =>
    ((v / 10).round() * 10).clamp(range.min, range.max);

/// "30 s" or "3 min".
String lightDuration(AppLocalizations l, int seconds) =>
    seconds >= 60 && seconds % 60 == 0
    ? l.lightMinutes(seconds ~/ 60)
    : l.lightSeconds(seconds);

/// Camera settings → Floodlight: brightness, when it turns on by itself,
/// for which detections and how long it stays on.
class LightSettingsScreen extends StatelessWidget {
  const LightSettingsScreen({required this.cameraId, super.key});
  final String cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final l = context.l10n;
      if (!hub.role.manages) {
        return Scaffold(
          appBar: CsAppBar(title: Text(l.lightTitle)),
          body: CsEmptyState(
            icon: CsIcons.lock,
            title: l.settingsControlsOwner,
          ),
        );
      }
      return BlocProvider(
        key: ValueKey(cameraId),
        create: (_) {
          final cubit = LightSettingsCubit(hub, cameraId);
          unawaited(cubit.load());
          return cubit;
        },
        child: const LightSettingsView(),
      );
    },
  );
}

class LightSettingsView extends StatelessWidget {
  const LightSettingsView({super.key});

  @override
  Widget build(BuildContext context) =>
      BlocConsumer<LightSettingsCubit, LightSettingsState>(
        listenWhen: (a, b) => a.effectId != b.effectId,
        listener: (context, s) {
          final l = context.l10n;
          switch (s.effect) {
            case LightEffect.saved:
              CsToast.show(context, l.lightSaved, kind: CsToastKind.success);
            case LightEffect.changed:
              CsToast.show(context, l.lightChanged, kind: CsToastKind.warning);
            case LightEffect.failed:
              showFailure(context, s.failure);
            case null:
              break;
          }
        },
        builder: (context, s) {
          final l = context.l10n;
          final t = context.cs;
          final cubit = context.read<LightSettingsCubit>();
          final view = s.view;
          return Scaffold(
            appBar: CsAppBar(
              title: Text(l.lightTitle),
              actions: [
                IconButton(
                  key: const Key('light.reload'),
                  tooltip: l.commonRetry,
                  icon: const Icon(CsIcons.arrowClockwise),
                  onPressed: s.saving || s.loading
                      ? null
                      : () => unawaited(cubit.load()),
                ),
              ],
            ),
            body: ListView(
              key: const Key('light.list'),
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
                    key: const Key('light.unsupported'),
                    icon: CsIcons.lightbulb,
                    title: l.lightUnsupported,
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

  Future<void> _pickTime(
    BuildContext context,
    LightWindow w, {
    required bool start,
  }) async {
    final cubit = context.read<LightSettingsCubit>();
    final picked = await showTimePicker(
      context: context,
      initialTime: parseHm(start ? w.start : w.end),
    );
    if (picked == null) return;
    await cubit.setSchedule(
      start
          ? LightWindow(start: formatHm(picked), end: w.end)
          : LightWindow(start: w.start, end: formatHm(picked)),
    );
  }

  List<Widget> _body(
    BuildContext context,
    LightSettings s, {
    required bool editable,
  }) {
    final l = context.l10n;
    final t = context.cs;
    final cubit = context.read<LightSettingsCubit>();
    final locale = Localizations.localeOf(context).toString();
    final brightness = s.brightness;
    final schedule = s.schedule;
    final duration = s.duration;
    final modes = [...s.modes, if (s.mode == LightMode.other) LightMode.other];
    final parts = <Widget>[
      if (brightness != null)
        CsGroup(
          children: [
            LevelSlider(
              key: const Key('light.brightness'),
              icon: CsIcons.sun,
              title: l.lightBrightness,
              level: brightness,
              label: l.lightPercent,
              onChanged: editable
                  ? (v) => unawaited(cubit.setBrightness(v))
                  : null,
            ),
          ],
        ),
      // No modes to choose: no empty card under a header.
      if (modes.isNotEmpty) ...[
        CsSectionHeader(title: l.lightTurnsOn),
        CsGroup(
          children: [
            for (final m in modes)
              CsRow(
                key: Key('light.mode.${m.name}'),
                icon: lightModeIcon(m),
                title: lightModeLabel(l, m),
                showChevron: false,
                trailing: s.mode == m
                    ? Icon(CsIconsBold.check, color: t.colors.primary, size: 20)
                    : null,
                onTap: editable && m != LightMode.other
                    ? () => unawaited(cubit.setMode(m))
                    : null,
              ),
          ],
        ),
      ],
      if (s.mode == LightMode.schedule && schedule != null) ...[
        const SizedBox(height: CsSpace.s16),
        CsGroup(
          children: [
            CsRow(
              key: const Key('light.from'),
              icon: CsIcons.clock,
              title: l.lightFrom,
              value: hmLabel(schedule.start, locale),
              onTap: editable
                  ? () => unawaited(_pickTime(context, schedule, start: true))
                  : null,
            ),
            CsRow(
              key: const Key('light.until'),
              icon: CsIcons.clock,
              title: l.lightUntil,
              value: hmLabel(schedule.end, locale),
              onTap: editable
                  ? () => unawaited(_pickTime(context, schedule, start: false))
                  : null,
            ),
          ],
        ),
      ],
      if (s.mode == LightMode.motion &&
          (s.triggers.isNotEmpty || duration != null)) ...[
        CsSectionHeader(title: l.lightTriggers),
        CsGroup(
          children: [
            for (final tr in s.triggers)
              CsSwitchRow(
                key: Key('light.trigger.${tr.kind}'),
                icon: detectionIcon(tr.kind, fill: false),
                title: kindLabel(l, tr.kind),
                value: tr.on,
                onChanged: editable
                    ? (on) => unawaited(cubit.setTrigger(tr.kind, on: on))
                    : null,
              ),
            if (duration != null)
              LevelSlider(
                key: const Key('light.duration'),
                icon: CsIcons.timer,
                title: l.lightStaysOn,
                level: duration,
                // In steps of 10 s.
                label: (v) => lightDuration(l, _step(v, duration)),
                onChanged: editable
                    ? (v) => unawaited(cubit.setDuration(_step(v, duration)))
                    : null,
              ),
          ],
        ),
      ],
    ];
    return [for (final (i, w) in parts.indexed) CsEntrance(index: i, child: w)];
  }
}

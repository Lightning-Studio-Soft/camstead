import 'dart:async';

import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/features/alerts/presentation/cubit/alerts_cubit.dart';
import 'package:camstead/features/alerts/presentation/screens/camera_alerts_screen.dart';
import 'package:camstead/features/alerts/presentation/widgets/camera_alerts_card.dart';
import 'package:camstead/features/alerts/presentation/widgets/phone_alerts.dart';
import 'package:camstead/features/settings/presentation/widgets/ring_sound_sheet.dart';
import 'package:camstead/features/settings/presentation/widgets/schedule_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:intl/intl.dart';

class AlertsScreen extends StatelessWidget {
  const AlertsScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<AlertsCubit>(param1: hub);
        unawaited(cubit.load());
        return cubit;
      },
      child: const AlertsView(),
    ),
  );
}

/// Settings → Alerts: what will alert this phone right now, each camera at
/// Home and in Away (a tap opens its ticks), then quiet hours, pictures and
/// the ring's sound.
class AlertsView extends StatelessWidget {
  const AlertsView({super.key, this.phoneOnly});

  /// Phone only: alerts come only in Away. Null: [phoneOnlyActive].
  final bool? phoneOnly;

  Future<void> _openCamera(
    BuildContext context,
    String cameraId, {
    required bool phoneOnly,
  }) {
    final cubit = context.read<AlertsCubit>();
    return Navigator.of(context, rootNavigator: true).push(
      csRoute<void>(
        BlocProvider.value(
          value: cubit,
          child: CameraAlertsView(cameraId: cameraId, phoneOnly: phoneOnly),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final phoneOnly = this.phoneOnly ?? phoneOnlyActive();
    return BlocConsumer<AlertsCubit, AlertsState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) {
        // A camera's page on top shows its own.
        if (!(ModalRoute.of(context)?.isCurrent ?? true)) return;
        if (s.effect == AlertsEffect.failed) showFailure(context, s.failure);
      },
      builder: (context, s) => Scaffold(
        appBar: CsAppBar(title: Text(l.alertsTitle)),
        body: PhoneAlerts(
          builder: (context, access, open) => ListView(
            key: const Key('alerts.list'),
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
              // Off here: nothing below matters until it's on.
              if (access == AlertAccess.off) ...[
                CsGroup(children: [PhoneAlertsRow(on: false, onTap: open)]),
                const SizedBox(height: CsSpace.s16),
              ],
              if (s.loading)
                CsSkeleton(height: 360, radius: t.radii.cardBr)
              else if (s.cameras.isEmpty)
                CsEmptyState.empty(
                  icon: CsIconsFill.bell,
                  title: l.alertsNoCameras,
                )
              else ...[
                if (access != AlertAccess.off) ...[
                  CsEntrance(
                    child: _RightNow(state: s, phoneOnly: phoneOnly),
                  ),
                  const SizedBox(height: CsSpace.s16),
                ],
                for (final (i, c) in s.cameras.indexed) ...[
                  if (i > 0) const SizedBox(height: CsSpace.s12),
                  CsEntrance(
                    index: i + 1,
                    child: CameraAlertsCard(
                      key: Key('alerts.camera.${c.id}'),
                      camera: c,
                      alerts: s.of(c),
                      mode: s.modeNow,
                      now: s.now,
                      picture: s.pictures[c.id],
                      awayOnly: phoneOnly,
                      onTap: () => unawaited(
                        _openCamera(context, c.id, phoneOnly: phoneOnly),
                      ),
                    ),
                  ),
                ],
                if (phoneOnly) CsFootnote(l.alertsPhoneOnly),
                CsSectionHeader(
                  title: PlatformCaps.current.desktop
                      ? l.alertsThisComputer
                      : l.alertsThisPhone,
                ),
                _ThisPhone(
                  state: s,
                  phoneRow: access == AlertAccess.on
                      ? PhoneAlertsRow(on: true, onTap: open)
                      : null,
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

/// The answer on top: which cameras would alert this phone right now.
class _RightNow extends StatelessWidget {
  const _RightNow({required this.state, required this.phoneOnly});
  final AlertsState state;
  final bool phoneOnly;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final s = state;
    final away = s.modeNow == HubMode.away;
    final total = s.cameras.length;
    final ready = phoneOnly && !away ? 0 : s.ready;
    final quiet = s.quietUntil;
    final first = ready == 0
        ? null
        : s.cameras.firstWhere((x) => s.of(x).ready(s.modeNow, s.now));
    final answer = quiet != null
        ? l.alertsQuietNow(DateFormat.jm(locale).format(quiet))
        : ready == 0
        ? l.alertsReadyNone
        : ready == 1
        ? total == 1
              ? l.alertsReadyOne(first!.name)
              : l.alertsReadyOnly(first!.name)
        : ready == total
        ? l.alertsReadyAll
        : l.alertsReadySome(ready, total);
    final rings = s.cameras.any(
      (x) => s.of(x).alerts(Detection.visitor, s.modeNow),
    );
    final helper = quiet != null
        ? (rings ? l.alertsQuietRings : l.alertsQuietNone)
        : away
        ? l.alertsReadyAway
        : l.alertsReadyHome;
    final on = ready > 0 && quiet == null;
    return MergeSemantics(
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: CsSpace.s8),
        child: Row(
          key: const Key('alerts.now'),
          children: [
            AnimatedContainer(
              duration: CsMotion.of(context, CsMotion.base),
              width: CsSpace.s48,
              height: CsSpace.s48,
              decoration: BoxDecoration(
                color: on ? c.primary : c.primaryContainer,
                shape: BoxShape.circle,
              ),
              child: Icon(
                quiet != null
                    ? CsIconsFill.moonStars
                    : on
                    ? CsIconsFill.bellRinging
                    : CsIconsFill.bellSlash,
                size: 24,
                color: on ? c.onPrimary : c.onPrimaryContainer,
              ),
            ),
            const SizedBox(width: CsSpace.s16),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(answer, style: t.text.headline),
                  const SizedBox(height: CsSpace.s2),
                  Text(helper, style: t.text.caption),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// Quiet hours, pictures, the ring's sound, and the phone's own permission
/// once it's on.
class _ThisPhone extends StatelessWidget {
  const _ThisPhone({required this.state, this.phoneRow});
  final AlertsState state;
  final Widget? phoneRow;

  Future<void> _pickTime(
    BuildContext context,
    GuestHours hours, {
    required bool start,
  }) async {
    final cubit = context.read<AlertsCubit>();
    final picked = await showTimePicker(
      context: context,
      initialTime: parseHm(start ? hours.start : hours.end),
    );
    if (picked == null) return;
    final hm = formatHm(picked);
    await (start ? cubit.setTimes(start: hm) : cubit.setTimes(end: hm));
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final cubit = context.read<AlertsCubit>();
    final quiet = state.settings.quietHours;
    final mobile = PlatformCaps.current.mobile;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsGroup(
          children: [
            CsSwitchRow(
              key: const Key('alerts.quiet'),
              icon: CsIconsFill.moonStars,
              title: l.settingsQuietHours,
              subtitle: l.settingsQuietHoursHelper,
              value: quiet != null,
              onChanged: (on) => unawaited(cubit.setQuietHours(on: on)),
            ),
            if (quiet != null) ...[
              Padding(
                padding: const EdgeInsets.all(CsSpace.s16),
                child: Align(
                  alignment: AlignmentDirectional.centerStart,
                  child: Wrap(
                    spacing: CsSpace.s8,
                    runSpacing: CsSpace.s8,
                    children: [
                      for (final d in Weekday.values)
                        CsChip(
                          key: Key('alerts.day.${d.name}'),
                          label: weekdayShort(d, locale),
                          selected: quiet.days.contains(d),
                          solid: true,
                          onTap: () => unawaited(cubit.toggleDay(d)),
                        ),
                    ],
                  ),
                ),
              ),
              CsRow(
                key: const Key('alerts.from'),
                icon: CsIconsFill.clock,
                title: l.sharingGuestFrom,
                value: hmLabel(quiet.start, locale),
                onTap: () => unawaited(_pickTime(context, quiet, start: true)),
              ),
              CsRow(
                key: const Key('alerts.to'),
                icon: CsIconsFill.clockCountdown,
                title: l.sharingGuestTo,
                value: hmLabel(quiet.end, locale),
                onTap: () => unawaited(_pickTime(context, quiet, start: false)),
              ),
            ],
          ],
        ),
        // Pictures come with push; a computer's alerts are words only
        // (ADR 0109).
        if (mobile || phoneRow != null) ...[
          const SizedBox(height: CsSpace.s16),
          CsGroup(
            children: [
              if (mobile)
                CsSwitchRow(
                  key: const Key('alerts.pictures'),
                  icon: CsIconsFill.image,
                  title: l.alertsPictures,
                  subtitle: l.alertsPicturesHelper,
                  value: state.settings.pictures,
                  onChanged: (on) => unawaited(cubit.setPictures(on: on)),
                ),
              // This phone's own ring (ADR 0119), with a doorbell.
              if (mobile && RingSoundRow.available && state.hasDoorbell)
                const RingSoundRow(),
              ?phoneRow,
            ],
          ),
        ],
      ],
    );
  }
}

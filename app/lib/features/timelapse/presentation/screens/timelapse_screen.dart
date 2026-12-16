import 'dart:async';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/timelapse_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cloud_recording/presentation/widgets/cloud_recording_labels.dart';
import 'package:camstead/features/settings/presentation/widgets/needs_hub_sheet.dart';
import 'package:camstead/features/settings/presentation/widgets/schedule_labels.dart';
import 'package:camstead/features/timelapse/presentation/cubit/timelapse_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

class TimelapseScreen extends StatelessWidget {
  const TimelapseScreen({required this.cameraId, this.cameraName, super.key});
  final String cameraId;
  final String? cameraName;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      key: ValueKey(cameraId),
      create: (_) {
        final cubit = GetIt.I<TimelapseCubit>(param1: hub, param2: cameraId);
        unawaited(cubit.load());
        return cubit;
      },
      child: TimelapseView(cameraName: cameraName, phone: phoneOnlyActive()),
    ),
  );
}

/// "1 min", "8 h", "3 days".
String spanLabel(AppLocalizations l, int minutes) {
  if (minutes < 60) return l.timelapseMinutes(minutes);
  if (minutes < 1440 || minutes % 1440 != 0) {
    return minutes % 60 == 0
        ? l.timelapseHours(minutes ~/ 60)
        : l.timelapseMinutes(minutes);
  }
  return l.timelapseDays(minutes ~/ 1440);
}

/// "10 s", "5 min".
String intervalLabel(AppLocalizations l, int seconds) =>
    seconds < 60 || seconds % 60 != 0
    ? l.timelapseSeconds(seconds)
    : l.timelapseMinutes(seconds ~/ 60);

/// "12 s", "2 min 5 s".
String playbackLabel(AppLocalizations l, Duration d) => durationLabel(l, d);

/// Camera settings → Time lapse (ADR 0039): Start / Stop, one frame every
/// so often for a while, played at a rate; every day at a time. Each change
/// is saved at once.
class TimelapseView extends StatelessWidget {
  const TimelapseView({this.cameraName, this.phone = false, super.key});
  final String? cameraName;

  /// The hub is this app's own (Phone only).
  final bool phone;

  Future<void> _pickStart(BuildContext context, String hm) async {
    final cubit = context.read<TimelapseCubit>();
    final picked = await showTimePicker(
      context: context,
      initialTime: parseHm(hm),
    );
    if (picked == null) return;
    await cubit.setDailyStart(formatHm(picked));
  }

  Widget _chips(
    BuildContext context,
    String title,
    Key key,
    List<Widget> chips,
  ) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      CsSectionHeader(title: title),
      Wrap(
        key: key,
        spacing: CsSpace.s8,
        runSpacing: CsSpace.s8,
        children: chips,
      ),
    ],
  );

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final cubit = context.read<TimelapseCubit>();
    return BlocConsumer<TimelapseCubit, TimelapseState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) {
        if (s.effect == TimelapseEffect.failed) showFailure(context, s.failure);
      },
      builder: (context, s) {
        final tl = s.timelapse;
        final set = tl?.settings;
        return Scaffold(
          appBar: CsAppBar(title: Text(l.timelapseTitle)),
          body: ListView(
            key: const Key('timelapse.list'),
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
              if (cameraName case final name?) ...[
                Text(
                  name,
                  style: t.text.caption.copyWith(color: t.colors.inkMuted),
                ),
                const SizedBox(height: CsSpace.s8),
              ],
              if (s.loading)
                CsSkeleton(height: 360, radius: t.radii.cardBr)
              else if (tl == null || set == null)
                CsEmptyState(
                  icon: CsIconsFill.warningCircle,
                  title: failureText(l, s.failure),
                  actionLabel: l.commonRetry,
                  onAction: () => unawaited(cubit.load()),
                )
              else if (!tl.available)
                CsEmptyState(
                  key: const Key('timelapse.unavailable'),
                  icon: CsIconsFill.batteryMedium,
                  title: l.timelapseUnavailable,
                )
              else ...[
                _StatusCard(timelapse: tl, locale: locale),
                if (phone) ...[
                  const SizedBox(height: CsSpace.s4),
                  CsFootnote(
                    l.timelapsePhoneNote,
                    key: const Key('timelapse.phoneNote'),
                    infoKey: const Key('timelapse.phoneNote.info'),
                    infoTooltip: l.settingsHubOnlyInfo,
                    onInfo: () =>
                        unawaited(showNeedsHub(context, HubOnly.timelapse)),
                  ),
                ],
                const SizedBox(height: CsSpace.s16),
                if (tl.running == null)
                  CsButton(
                    key: const Key('timelapse.start'),
                    label: l.timelapseStart,
                    icon: CsIcons.play,
                    loading: s.starting,
                    onPressed: s.starting
                        ? null
                        : () => unawaited(cubit.start()),
                  )
                else
                  CsButton.secondary(
                    key: const Key('timelapse.stop'),
                    label: l.timelapseStop,
                    icon: CsIcons.stop,
                    loading: s.starting,
                    onPressed: s.starting
                        ? null
                        : () => unawaited(cubit.stop()),
                  ),
                _chips(
                  context,
                  l.timelapseEvery,
                  const Key('timelapse.interval'),
                  [
                    for (final n in {
                      ...TimelapseSettings.intervals,
                      set.intervalSeconds,
                    }.toList()..sort())
                      CsChip(
                        key: Key('timelapse.interval.$n'),
                        label: intervalLabel(l, n),
                        selected: set.intervalSeconds == n,
                        onTap: () => unawaited(cubit.setInterval(n)),
                      ),
                  ],
                ),
                _chips(context, l.timelapseFor, const Key('timelapse.span'), [
                  for (final m in {
                    ...TimelapseSettings.spans,
                    set.spanMinutes,
                  }.toList()..sort())
                    CsChip(
                      key: Key('timelapse.span.$m'),
                      label: spanLabel(l, m),
                      selected: set.spanMinutes == m,
                      onTap: () => unawaited(cubit.setSpan(m)),
                    ),
                ]),
                _chips(
                  context,
                  l.timelapsePlayback,
                  const Key('timelapse.fps'),
                  [
                    for (final f in {
                      ...TimelapseSettings.rates,
                      set.fps,
                    }.toList()..sort())
                      CsChip(
                        key: Key('timelapse.fps.$f'),
                        label: l.timelapseFps(f),
                        selected: set.fps == f,
                        onTap: () => unawaited(cubit.setFps(f)),
                      ),
                  ],
                ),
                const SizedBox(height: CsSpace.s8),
                Text(
                  l.timelapseSummary(
                    l.timelapseFrames(set.frames),
                    playbackLabel(l, set.playback),
                  ),
                  key: const Key('timelapse.summary'),
                  style: t.text.caption.copyWith(color: t.colors.inkMuted),
                ),
                _chips(
                  context,
                  l.timelapseVideo,
                  const Key('timelapse.stream'),
                  [
                    for (final k in [StreamKind.sub, StreamKind.main])
                      // A single-stream camera takes Standard (HD would pause
                      // everyone's Standard): no HD to pick.
                      if (k == StreamKind.sub ||
                          tl.canHd ||
                          set.stream == StreamKind.main)
                        CsChip(
                          key: Key('timelapse.stream.${k.name}'),
                          icon: k == StreamKind.main
                              ? CsIconsFill.filmReel
                              : CsIconsFill.filmStrip,
                          label: streamLabel(l, k),
                          selected: set.stream == k,
                          onTap: k == StreamKind.main && !tl.canHd
                              ? null
                              : () => unawaited(cubit.setStream(k)),
                        ),
                  ],
                ),
                if (tl.singleStream) ...[
                  const SizedBox(height: CsSpace.s8),
                  Text(
                    l.timelapseSingleStream,
                    key: const Key('timelapse.singleStream'),
                    style: t.text.caption.copyWith(color: t.colors.inkMuted),
                  ),
                ],
                const SizedBox(height: CsSpace.s24),
                CsGroup(
                  children: [
                    CsSwitchRow(
                      key: const Key('timelapse.daily'),
                      icon: CsIconsFill.calendarDots,
                      title: l.timelapseDaily,
                      subtitle: l.timelapseDailyHint,
                      value: set.daily != null,
                      onChanged: (on) => unawaited(cubit.setDaily(on: on)),
                    ),
                    if (set.daily case final daily?)
                      CsRow(
                        key: const Key('timelapse.dailyStart'),
                        icon: CsIconsFill.clock,
                        title: l.timelapseStartsAt,
                        value: hmLabel(daily.start, locale),
                        onTap: () =>
                            unawaited(_pickStart(context, daily.start)),
                      ),
                  ],
                ),
              ],
            ],
          ),
        );
      },
    );
  }
}

/// What the time lapse does now.
class _StatusCard extends StatelessWidget {
  const _StatusCard({required this.timelapse, required this.locale});

  final Timelapse timelapse;
  final String locale;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final run = timelapse.running;
    final daily = timelapse.settings.daily;
    final (icon, color, title) = switch (run) {
      null => (CsIconsFill.timer, t.colors.inkMuted, l.timelapseIdle),
      TimelapseRun(capturing: true) => (
        CsIconsFill.record,
        t.colors.live,
        l.timelapseRunning,
      ),
      _ => (CsIconsFill.hourglassMedium, t.colors.warning, l.timelapseWaiting),
    };
    return CsCard(
      key: const Key('timelapse.status'),
      child: Row(
        children: [
          Icon(icon, color: color, size: 28),
          const SizedBox(width: CsSpace.s12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(title, style: t.text.headline),
                if (run != null)
                  Text(
                    joinDot([
                      l.timelapseFrames(run.frames),
                      l.timelapseEnds(clockTime(run.endsAt, locale)),
                    ]),
                    key: const Key('timelapse.progress'),
                    style: t.text.caption.copyWith(color: t.colors.inkMuted),
                  )
                else if (daily != null)
                  Text(
                    l.timelapseNext(hmLabel(daily.start, locale)),
                    key: const Key('timelapse.next'),
                    style: t.text.caption.copyWith(color: t.colors.inkMuted),
                  ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

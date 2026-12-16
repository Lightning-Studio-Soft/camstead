import 'dart:async';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/gallery/save_share_bar.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/clip_keys_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_clips_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/widgets/clip_keys_section.dart';
import 'package:camstead/features/cloud_recording/presentation/widgets/cloud_recording_labels.dart';
import 'package:camstead/features/events/presentation/widgets/clip_player.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:intl/intl.dart';

class CloudClipsScreen extends StatelessWidget {
  const CloudClipsScreen({required this.cameraId, this.cameraName, super.key});
  final String cameraId;
  final String? cameraName;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => MultiBlocProvider(
      key: ValueKey(cameraId),
      providers: [
        BlocProvider<CloudClipsCubit>(
          create: (_) {
            final cubit = GetIt.I<CloudClipsCubit>(
              param1: hub,
              param2: cameraId,
            );
            unawaited(cubit.load());
            return cubit;
          },
        ),
        // A clip sealed with a key this phone lacks (ADR 0035): the
        // recovery code or a key file brings it.
        BlocProvider<ClipKeysCubit>(
          create: (_) {
            final keys = GetIt.I<ClipKeysCubit>(param1: hub);
            unawaited(keys.load(prompt: false));
            return keys;
          },
        ),
      ],
      child: Builder(
        builder: (context) => ClipKeysEffects(
          onKeys: () => unawaited(context.read<CloudClipsCubit>().retry()),
          child: CloudClipsView(cameraName: cameraName),
        ),
      ),
    ),
  );
}

/// A camera's cloud clips: the days with clips, a day's clips (an hour at a
/// time on a 24/7 day), and the one playing, with Share to save or send it.
class CloudClipsView extends StatelessWidget {
  const CloudClipsView({this.cameraName, super.key});
  final String? cameraName;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final now = GetIt.I<AppClock>().now();
    final cubit = context.read<CloudClipsCubit>();
    return BlocBuilder<CloudClipsCubit, CloudClipsState>(
      builder: (context, s) {
        final day = s.day;
        final selected = s.selected;
        return Scaffold(
          appBar: CsAppBar(title: Text(cameraName ?? l.cloudRecordingClips)),
          body: ListView(
            key: const Key('cloudClips.list'),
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
              ClipRRect(
                borderRadius: t.radii.cardBr,
                child: AspectRatio(
                  aspectRatio: 16 / 9,
                  child: switch (s.source) {
                    final source? => ClipPlayer(
                      key: ValueKey(selected?.id),
                      source: source,
                    ),
                    null => ColoredBox(
                      color: t.colors.scrim,
                      child: Center(
                        child: s.progress != null
                            ? SizedBox.square(
                                dimension: 36,
                                child: CircularProgressIndicator(
                                  key: const Key('cloudClips.progress'),
                                  value: s.progress! > 0 ? s.progress : null,
                                  color: t.colors.onScrim,
                                  backgroundColor: t.colors.onScrim.withValues(
                                    alpha: 0.2,
                                  ),
                                ),
                              )
                            : Icon(
                                s.needsKey
                                    ? CsIconsFill.lockKey
                                    : CsIconsFill.cloud,
                                color: t.colors.onScrim.withValues(alpha: 0.6),
                                size: 36,
                              ),
                      ),
                    ),
                  },
                ),
              ),
              const SizedBox(height: CsSpace.s8),
              Row(
                children: [
                  Expanded(
                    child: Text(
                      selected == null
                          ? l.cloudRecordingClips
                          : joinDot([
                              clockTime(selected.startedAt, locale),
                              streamLabel(l, selected.stream),
                              durationLabel(l, selected.duration),
                            ]),
                      key: const Key('cloudClips.now'),
                      style: t.text.caption.copyWith(color: t.colors.inkMuted),
                    ),
                  ),
                ],
              ),
              // Download to Photos or the gallery, or share (2026-10-17).
              if (s.source != null)
                SaveShareBar(
                  keyPrefix: 'cloudClips',
                  onSave: cubit.saveToGallery,
                  onShare: cubit.share,
                ),
              if (s.needsKey) ...[
                const SizedBox(height: CsSpace.s8),
                const NeedsKeyCard(),
              ],
              const SizedBox(height: CsSpace.s16),
              if (s.loading)
                CsSkeleton(height: 40, radius: t.radii.buttonBr)
              else if (s.unavailable && s.days.isEmpty)
                CsEmptyState(
                  icon: CsIconsFill.cloudSlash,
                  title: l.cloudRecordingClipsUnavailable,
                  helper: l.cloudRecordingClipsUnavailableHelper,
                  actionLabel: l.commonRetry,
                  actionKey: const Key('cloudClips.retry'),
                  onAction: () => unawaited(cubit.load(atLeast: CsMotion.slow)),
                )
              else if (s.days.isEmpty)
                CsEmptyState(
                  icon: CsIconsFill.cloud,
                  title: l.cloudRecordingClipsNone,
                )
              else ...[
                SingleChildScrollView(
                  key: const Key('cloudClips.days'),
                  scrollDirection: Axis.horizontal,
                  child: Row(
                    children: [
                      for (final (i, d) in s.days.indexed) ...[
                        if (i > 0) const SizedBox(width: CsSpace.s8),
                        CsChip(
                          key: Key('cloudClips.day.${d.day}'),
                          label: _dayChip(l, d, now, locale),
                          selected: d == day,
                          onTap: () => unawaited(cubit.selectDay(d)),
                        ),
                      ],
                    ],
                  ),
                ),
                if (s.byHour) ...[
                  const SizedBox(height: CsSpace.s8),
                  SingleChildScrollView(
                    key: const Key('cloudClips.hours'),
                    scrollDirection: Axis.horizontal,
                    child: Row(
                      children: [
                        for (final (i, h) in s.hours.indexed) ...[
                          if (i > 0) const SizedBox(width: CsSpace.s8),
                          CsChip(
                            key: Key('cloudClips.hour.$h'),
                            label: DateFormat.j(locale)
                                .format(DateTime(2024, 1, 1, h)),
                            selected: h == s.hour,
                            onTap: () => cubit.selectHour(h),
                          ),
                        ],
                      ],
                    ),
                  ),
                ],
                CsSectionHeader(
                  title: s.loadingDay
                      ? l.cloudRecordingClips
                      : l.cloudRecordingClipCount(s.clips.length),
                ),
                if (s.loadingDay)
                  CsSkeleton(height: 160, radius: t.radii.cardBr)
                else if (s.clips.isEmpty)
                  CsEmptyState(
                    icon: CsIconsFill.calendarBlank,
                    title: l.cloudRecordingClipsEmptyDay,
                  )
                else
                  CsGroup(
                    children: [
                      for (final c in s.shown)
                        CsRow(
                          key: Key('cloudClips.${c.id}'),
                          icon: c == selected
                              ? CsIconsFill.playCircle
                              : CsIcons.playCircle,
                          title: clockTime(c.startedAt, locale),
                          subtitle: joinDot([
                            if (c.kind == CloudClipKind.event)
                              l.cloudRecordingKindEvent
                            else
                              l.cloudRecordingKindContinuous,
                            streamLabel(l, c.stream),
                            // "1.6 MB" stays on one line at large text.
                            formatBytes(c.sizeBytes).replaceAll(' ', '\u00a0'),
                          ]),
                          value: durationLabel(l, c.duration),
                          showChevron: false,
                          onTap: () => unawaited(cubit.play(c)),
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

  /// "Today", "Yesterday", or "Tue 6".
  static String _dayChip(
    AppLocalizations l,
    DateTime d,
    DateTime now,
    String locale,
  ) {
    final today = now.toLocal();
    if (sameDay(d, today)) return l.timeToday;
    if (sameDay(d, today.subtract(const Duration(days: 1)))) {
      return l.timeYesterday;
    }
    return DateFormat('E d', locale).format(d);
  }
}

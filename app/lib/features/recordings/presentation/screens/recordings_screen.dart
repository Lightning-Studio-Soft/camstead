import 'dart:async';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/gallery/save_share_bar.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cloud_recording/presentation/widgets/cloud_recording_labels.dart';
import 'package:camstead/features/events/presentation/widgets/clip_player.dart';
import 'package:camstead/features/recordings/presentation/cubit/recordings_cubit.dart';
import 'package:camstead/features/recordings/presentation/widgets/day_timeline.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:intl/intl.dart';

class RecordingsScreen extends StatelessWidget {
  const RecordingsScreen({required this.cameraId, this.cameraName, super.key});
  final String cameraId;
  final String? cameraName;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<RecordingsCubit>(param1: hub, param2: cameraId);
        unawaited(cubit.load());
        return cubit;
      },
      child: RecordingsView(cameraName: cameraName),
    ),
  );
}

/// A camera's SD card: days, a 24-hour timeline, and the recordings.
class RecordingsView extends StatelessWidget {
  const RecordingsView({this.cameraName, super.key});
  final String? cameraName;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final now = GetIt.I<AppClock>().now();
    final cubit = context.read<RecordingsCubit>();
    return BlocBuilder<RecordingsCubit, RecordingsState>(
      builder: (context, s) {
        final day = s.day;
        final selected = s.selected;
        return Scaffold(
          appBar: CsAppBar(title: Text(cameraName ?? l.recordingsTitle)),
          body: ListView(
            key: const Key('recordings.list'),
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
                                  key: const Key('recordings.progress'),
                                  value: s.progress! > 0 ? s.progress : null,
                                  color: t.colors.onScrim,
                                  backgroundColor: t.colors.onScrim.withValues(
                                    alpha: 0.2,
                                  ),
                                ),
                              )
                            : Icon(
                                CsIconsFill.filmStrip,
                                color: t.colors.onScrim.withValues(alpha: 0.6),
                                size: 36,
                              ),
                      ),
                    ),
                  },
                ),
              ),
              const SizedBox(height: CsSpace.s8),
              Text(
                selected == null
                    ? l.recordingsSdCard
                    : joinDot([
                        clockTime(selected.start, locale),
                        durationLabel(l, selected.duration),
                      ]),
                key: const Key('recordings.now'),
                style: t.text.caption.copyWith(color: t.colors.inkMuted),
              ),
              // Download to the gallery, or share (2026-10-17).
              if (s.source != null)
                SaveShareBar(
                  keyPrefix: 'recordings',
                  onSave: cubit.saveToGallery,
                  onShare: cubit.share,
                ),
              const SizedBox(height: CsSpace.s16),
              // The card records both streams at once: Standard or HD files.
              CsSegmented<StreamKind>(
                key: const Key('recordings.stream'),
                segments: [
                  for (final k in [StreamKind.sub, StreamKind.main])
                    CsSegment(
                      key: Key('recordings.stream.${k.name}'),
                      value: k,
                      label: streamLabel(l, k),
                    ),
                ],
                selected: s.stream,
                onChanged: (k) => unawaited(cubit.setStream(k)),
              ),
              if (s.stream == StreamKind.main) ...[
                const SizedBox(height: CsSpace.s4),
                Text(
                  l.sdCardHdSlower,
                  key: const Key('recordings.hdNote'),
                  style: t.text.caption.copyWith(color: t.colors.inkMuted),
                ),
              ],
              const SizedBox(height: CsSpace.s16),
              if (s.loading)
                CsSkeleton(height: 40, radius: t.radii.buttonBr)
              else if (s.days.isEmpty)
                CsEmptyState.empty(
                  icon: CsIconsFill.filmStrip,
                  title: l.recordingsNone,
                )
              else ...[
                // Sized by its chips, so large text isn't clipped.
                SingleChildScrollView(
                  key: const Key('recordings.days'),
                  scrollDirection: Axis.horizontal,
                  child: Row(
                    children: [
                      for (final (i, d) in s.days.indexed) ...[
                        if (i > 0) const SizedBox(width: CsSpace.s8),
                        CsChip(
                          key: Key('recordings.day.${d.day}'),
                          label: _dayChip(l, d, now, locale),
                          selected: d == day,
                          onTap: () => unawaited(cubit.selectDay(d)),
                        ),
                      ],
                    ],
                  ),
                ),
                const SizedBox(height: CsSpace.s16),
                if (day != null)
                  DayTimeline(
                    key: const Key('recordings.timeline'),
                    day: day,
                    recordings: s.recordings,
                    selected: selected,
                    onSelected: (r) => unawaited(cubit.play(r)),
                  ),
                CsSectionHeader(
                  title: s.loadingDay
                      ? l.recordingsTitle
                      : l.recordingsCount(s.recordings.length),
                ),
                if (s.loadingDay)
                  CsSkeleton(height: 160, radius: t.radii.cardBr)
                else if (s.recordings.isEmpty)
                  CsEmptyState.empty(
                    icon: CsIconsFill.calendarBlank,
                    title: l.recordingsEmptyDay,
                  )
                else
                  CsGroup(
                    children: [
                      for (final r in s.recordings)
                        CsRow(
                          key: Key('recordings.${r.id}'),
                          icon: r == selected
                              ? CsIconsFill.playCircle
                              : CsIcons.playCircle,
                          title: clockTime(r.start, locale),
                          value: durationLabel(l, r.duration),
                          showChevron: false,
                          onTap: () => unawaited(cubit.play(r)),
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

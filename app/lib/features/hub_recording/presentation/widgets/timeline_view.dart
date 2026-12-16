import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/widgets/event_picture.dart';
import 'package:camstead/features/history/presentation/widgets/clip_card.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/timeline_cubit.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/day_bar.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/day_list_sheet.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/export_sheet.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/hub_recording_labels.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/timeline_player.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:intl/intl.dart';

/// History → Timeline for one camera: its cubit, keyed by the camera.
class TimelineSection extends StatelessWidget {
  const TimelineSection({
    required this.hub,
    required this.cameraId,
    this.phone = false,
    super.key,
  });

  final HubRepository hub;
  final String cameraId;
  final bool phone;

  @override
  Widget build(BuildContext context) => BlocProvider(
    key: ValueKey('timeline.$cameraId'),
    create: (_) {
      final cubit = GetIt.I<TimelineCubit>(param1: hub, param2: cameraId);
      unawaited(cubit.load());
      return cubit;
    },
    child: TimelineView(phone: phone),
  );
}

/// One camera's day from every source (ADR 0036): pick a day, then tap or
/// drag on the day to play that moment from the best source.
class TimelineView extends StatefulWidget {
  const TimelineView({this.phone = false, this.days = 7, super.key});

  /// The hub is this app's own: its row says "This phone".
  final bool phone;

  /// Day chips back from today.
  final int days;

  @override
  State<TimelineView> createState() => _TimelineViewState();
}

class _TimelineViewState extends State<TimelineView> {
  /// One row per source instead of the combined row (finding 22).
  var _split = false;

  bool get phone => widget.phone;
  int get days => widget.days;

  static String _sourceLabel(AppLocalizations l, TimelineItem i, bool phone) =>
      switch (i) {
        TimelineContinuous() => phone ? l.timelinePhone : l.timelineHub,
        TimelineClip(:final manual) =>
          manual ? l.timelineManual : l.timelineEventClip,
        TimelineCloud() => l.timelineCloud,
        TimelineSd() => l.timelineCard,
        TimelineEvent() || TimelineGap() => '',
      };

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

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final now = GetIt.I<AppClock>().now().toLocal();
    final cubit = context.read<TimelineCubit>();
    final muted = t.text.caption.copyWith(color: t.colors.inkMuted);
    final hubLabel = !phone
        ? null
        : PlatformCaps.current.desktop
        ? l.desktopHubThisComputer
        : l.timelinePhone;
    return BlocConsumer<TimelineCubit, TimelineState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) {
        if (s.effect == TimelineEffect.failed) showFailure(context, s.failure);
      },
      builder: (context, s) {
        final tl = s.timeline;
        final sources = tl?.sources;
        final lanes = [
          TimelineLane.hub,
          if (s.loadingCard ||
              s.retryingCard ||
              sources?.sd == SourceStatus.ok ||
              sources?.sd == SourceStatus.unavailable)
            TimelineLane.card,
          if (sources?.cloud == SourceStatus.ok ||
              sources?.cloud == SourceStatus.unavailable)
            TimelineLane.cloud,
        ];
        // One row with all the video unless asked for each source's.
        final combined = !_split;
        final today = DateTime(now.year, now.month, now.day);
        final playing = s.playing;
        // The card's line: reading, busy (read again on its own), or not
        // reachable (with Retry, under the notes).
        final notes = <(Key, String)>[
          if (s.loadingCard)
            (const Key('timeline.card.reading'), l.timelineReadingCard)
          else if (s.retryingCard)
            (const Key('timeline.card.busy'), l.dayBarBusy)
          else if (s.cardUnreachable)
            (const Key('timeline.card.unreachable'), l.timelineCardUnavailable),
          if (sources?.cloud == SourceStatus.unavailable)
            (
              const Key('timeline.cloud.unreachable'),
              l.timelineCloudUnavailable,
            ),
        ];
        final videos = s.items.where(TimelineCubit.playable).toList();
        return Column(
          key: const Key('timeline.view'),
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            // Sized by its chips, so large text isn't clipped.
            SingleChildScrollView(
              key: const Key('timeline.days'),
              scrollDirection: Axis.horizontal,
              child: Row(
                children: [
                  for (var i = 0; i < days; i++) ...[
                    if (i > 0) const SizedBox(width: CsSpace.s8),
                    Builder(
                      builder: (context) {
                        final d = DateTime(
                          today.year,
                          today.month,
                          today.day - i,
                        );
                        return CsChip(
                          key: Key('timeline.day.$i'),
                          label: _dayChip(l, d, now, locale),
                          selected: sameDay(d, s.day),
                          onTap: () => unawaited(cubit.selectDay(d)),
                        );
                      },
                    ),
                  ],
                ],
              ),
            ),
            const SizedBox(height: CsSpace.s12),
            ClipRRect(
              borderRadius: t.radii.cardBr,
              child: AspectRatio(
                aspectRatio: 16 / 9,
                child: switch (s.source) {
                  final source? => TimelinePlayer(
                    key: ValueKey(
                      'timeline.player.${s.segment?.id ?? playing.hashCode}',
                    ),
                    source: source,
                    offset: s.offset,
                    onPosition: cubit.position,
                    onEnded: () => unawaited(cubit.ended()),
                  ),
                  null => ColoredBox(
                    color: t.colors.scrim,
                    child: Center(
                      child: s.progress != null
                          ? SizedBox.square(
                              dimension: 36,
                              child: CircularProgressIndicator(
                                key: const Key('timeline.progress'),
                                value: s.progress! > 0 ? s.progress : null,
                                color: t.colors.onScrim,
                                backgroundColor: t.colors.onScrim.withValues(
                                  alpha: 0.2,
                                ),
                              ),
                            )
                          : _frame(context, s) ??
                                Icon(
                                  CsIconsFill.clockCounterClockwise,
                                  color: t.colors.onScrim.withValues(
                                    alpha: 0.6,
                                  ),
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
                    switch ((s.at, playing)) {
                      (final at?, final p?) => joinDot([
                        DateFormat.jms(locale).format(at.toLocal()),
                        _sourceLabel(l, p, phone),
                      ]),
                      (final at?, null) => DateFormat.jms(
                        locale,
                      ).format(at.toLocal()),
                      _ => l.timelineTapToPlay,
                    },
                    key: const Key('timeline.now'),
                    style: muted,
                  ),
                ),
                // Export a span of the 24/7 run here (2026-10-17).
                if (cubit.exportable case final run?)
                  CsButton.ghost(
                    key: const Key('timeline.export'),
                    label: l.clipExportAction,
                    icon: CsIconsBold.export,
                    onPressed: () => unawaited(
                      showExportSheet(
                        context,
                        hub: cubit.hub,
                        cameraId: s.cameraId,
                        run: run,
                        at: s.at!,
                      ),
                    ),
                  ),
              ],
            ),
            const SizedBox(height: CsSpace.s16),
            if (s.loading)
              CsSkeleton(height: 120, radius: t.radii.cardBr)
            else if (tl == null)
              CsEmptyState(
                icon: CsIconsFill.warningCircle,
                title: failureText(l, s.failure),
                actionLabel: l.commonRetry,
                onAction: () => unawaited(cubit.refresh()),
              )
            else ...[
              DayBar(
                key: const Key('timeline.dayBar'),
                from: tl.from,
                to: tl.to,
                items: tl.items,
                lanes: lanes,
                combined: combined,
                at: s.at,
                hubLabel: hubLabel,
                onScrub: cubit.scrub,
                onPick: (at) => unawaited(cubit.playAt(at)),
                onPlayItem: (item, at) => unawaited(cubit.playItem(item, at)),
              ),
              const SizedBox(height: CsSpace.s12),
              TimelineLegend(
                lanes: lanes,
                hubLabel: hubLabel,
                combined: combined,
              ),
              for (final (key, n) in notes) ...[
                const SizedBox(height: CsSpace.s4),
                Text(n, key: key, style: muted),
              ],
              if (s.cardUnreachable || videos.isNotEmpty || lanes.length > 1)
                Wrap(
                  spacing: CsSpace.s8,
                  children: [
                    // The card or the cloud too: their own rows on demand.
                    if (lanes.length > 1)
                      CsButton.ghost(
                        key: const Key('timeline.split'),
                        label: _split ? l.timelineOneTrack : l.timelineBySource,
                        icon: _split
                            ? CsIcons.arrowsInLineVertical
                            : CsIcons.rows,
                        onPressed: () => setState(() => _split = !_split),
                      ),
                    // Every video of the day as a list: short ones are
                    // hard to hit on the bar, and a list reads well with
                    // a screen reader.
                    if (videos.isNotEmpty)
                      CsButton.ghost(
                        key: const Key('timeline.list'),
                        label: l.dayBarList,
                        icon: CsIcons.listBullets,
                        onPressed: () => unawaited(
                          showDayList(
                            context,
                            items: videos,
                            hubLabel: hubLabel,
                            onPlay: (item) => unawaited(cubit.playItem(item)),
                          ),
                        ),
                      ),
                    // Not a dead end: the card can be asked again.
                    if (s.cardUnreachable)
                      CsButton.ghost(
                        key: const Key('timeline.card.retry'),
                        label: l.commonRetry,
                        icon: CsIcons.arrowClockwise,
                        onPressed: () => unawaited(cubit.retryCard()),
                      ),
                  ],
                ),
              if (!s.hasVideo && !s.loadingCard && !s.retryingCard) ...[
                const SizedBox(height: CsSpace.s16),
                CsEmptyState(
                  icon: CsIconsFill.calendarBlank,
                  title: l.timelineNothing,
                  // Only those who can set it are told where.
                  helper: cubit.manages ? l.timelineNothingHelper : null,
                ),
              ],
              // The day's gaps, said once each (newest first).
              for (final g
                  in tl.items.whereType<TimelineGap>().toList().reversed.take(
                    3,
                  )) ...[
                const SizedBox(height: CsSpace.s4),
                Text(
                  joinDot([
                    l.commonRange(
                      clockTime(g.start, locale),
                      g.ongoing ? l.timelineNow : clockTime(g.end, locale),
                    ),
                    gapReasonLabel(l, g.reason, phone: phone),
                  ]),
                  key: Key('timeline.gap.${g.start.millisecondsSinceEpoch}'),
                  style: muted,
                ),
              ],
            ],
          ],
        );
      },
    );
  }

  /// Nothing playing: the picture of the event nearest the cursor, with its
  /// time, so the moment picked has a face before it plays.
  Widget? _frame(BuildContext context, TimelineState s) {
    final at = s.at;
    final items = s.timeline?.items;
    if (at == null || items == null) return null;
    final hub = context.read<TimelineCubit>().hub;
    final near = eventNear(items, at);
    final (String, String, DateTime, Widget)? found = switch (near) {
      final TimelineEvent e => (
        e.eventId,
        e.kind,
        e.start,
        EventPicture(
          hub: hub,
          event: HubEvent(
            id: e.eventId,
            cameraId: s.cameraId,
            kind: e.kind,
            startedAt: e.start,
            endedAt: e.endOrNull,
            hasSnapshot: true,
          ),
        ),
      ),
      // An event with a clip: the clip's picture.
      final TimelineClip c => (
        c.clipId,
        c.kinds.first,
        c.start,
        ClipThumb(
          hub: hub,
          clip: HubClip(
            id: c.clipId,
            cameraId: s.cameraId,
            startedAt: c.start,
            durationMs: c.end.difference(c.start).inMilliseconds,
            sizeBytes: 0,
            kinds: c.kinds,
            hasThumbnail: true,
          ),
        ),
      ),
      _ => null,
    };
    if (found == null) return null;
    final (id, kind, start, picture) = found;
    final locale = Localizations.localeOf(context).toString();
    final l = context.l10n;
    return Stack(
      key: Key('timeline.frame.$id'),
      fit: StackFit.expand,
      children: [
        picture,
        PositionedDirectional(
          start: CsSpace.s8,
          bottom: CsSpace.s8,
          child: CsActivityBadge(
            kind: kind,
            label: joinDot([kindLabel(l, kind), clockTime(start, locale)]),
          ),
        ),
      ],
    );
  }
}

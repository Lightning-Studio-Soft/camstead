import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/hub_recording/presentation/widgets/day_bar.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// History → Day → Show list: the day's videos, newest first, one row
/// each. The bar's short runs and clips are hard to tap; here each is a
/// whole row (and a screen reader reads them in order). A row plays its
/// video from the start.
Future<void> showDayList(
  BuildContext context, {
  required List<TimelineItem> items,
  required ValueChanged<TimelineItem> onPlay,
  String? hubLabel,
}) => showCsSheet<void>(
  context,
  title: context.l10n.dayBarListTitle,
  scrollable: true,
  builder: (ctx) => DayListBody(
    items: items,
    hubLabel: hubLabel,
    onPlay: (item) {
      Navigator.of(ctx).pop();
      onPlay(item);
    },
  ),
);

class DayListBody extends StatelessWidget {
  const DayListBody({
    required this.items,
    required this.onPlay,
    this.hubLabel,
    super.key,
  });

  /// Playable items, in any order.
  final List<TimelineItem> items;
  final ValueChanged<TimelineItem> onPlay;

  /// "This phone" in Phone only.
  final String? hubLabel;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final newest = [...items]..sort((a, b) => b.start.compareTo(a.start));
    String where(TimelineItem i) => switch (laneOf(i)) {
      TimelineLane.hub => hubLabel ?? l.timelineHub,
      TimelineLane.card => l.timelineCard,
      TimelineLane.cloud => l.timelineCloud,
      null => '',
    };
    IconData icon(TimelineItem i) => switch (i) {
      TimelineContinuous() => CsIconsFill.hardDrives,
      TimelineClip() => CsIconsFill.filmStrip,
      TimelineSd() => CsIconsFill.simCard,
      TimelineCloud() => CsIconsFill.cloud,
      TimelineEvent() || TimelineGap() => CsIcons.circle,
    };
    return CsGroup(
      key: const Key('timeline.list.rows'),
      children: [
        for (final (n, i) in newest.indexed)
          CsRow(
            key: Key('timeline.list.$n'),
            icon: icon(i),
            title: dayItemName(l, i),
            subtitle: joinDot([
              clockTime(i.start, locale),
              dayItemLength(l, i),
              where(i),
            ]),
            onTap: () => onPlay(i),
          ),
      ],
    );
  }
}

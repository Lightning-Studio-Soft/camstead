import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:equatable/equatable.dart';

/// One row of the History timeline: a clip card, or a compact row for an
/// event that has no video.
sealed class HistoryItem extends Equatable {
  const HistoryItem();
  String get id;
  DateTime get at;
}

final class ClipItem extends HistoryItem {
  const ClipItem(this.clip);
  final HubClip clip;

  @override
  String get id => 'clip:${clip.id}';

  @override
  DateTime get at => clip.startedAt;

  @override
  List<Object?> get props => [clip];
}

final class EventItem extends HistoryItem {
  const EventItem(this.event);
  final HubEvent event;

  @override
  String get id => 'event:${event.id}';

  @override
  DateTime get at => event.startedAt;

  @override
  List<Object?> get props => [event];
}

/// Clips and video-less events, each paged on its own (`nextBefore`), shown
/// as one newest-first timeline.
///
/// The two lists are only complete down to a horizon: the newer of the
/// oldest loaded item of each source that still has pages. Items older than
/// that wait (they would otherwise jump around as pages arrive), and
/// [nextSource] says which source to page next.
class HistoryFeed extends Equatable {
  const HistoryFeed({
    this.clips = const [],
    this.clipsNext,
    this.events = const [],
    this.eventsNext,
  });

  final List<HubClip> clips;
  final String? clipsNext;

  /// Every loaded event; those with a clip are shown inside its card.
  final List<HubEvent> events;
  final String? eventsNext;

  bool get hasMore => clipsNext != null || eventsNext != null;

  DateTime? get _horizon {
    DateTime? h;
    if (clipsNext != null && clips.isNotEmpty) h = clips.last.startedAt;
    if (eventsNext != null && events.isNotEmpty) {
      final t = events.last.startedAt;
      if (h == null || t.isAfter(h)) h = t;
    }
    return h;
  }

  /// Which source to page next: the one whose oldest item is the horizon.
  HistorySource? get nextSource {
    if (!hasMore) return null;
    if (clipsNext == null) return HistorySource.events;
    if (eventsNext == null) return HistorySource.clips;
    final c = clips.isEmpty ? null : clips.last.startedAt;
    final e = events.isEmpty ? null : events.last.startedAt;
    if (c == null) return HistorySource.clips;
    if (e == null) return HistorySource.events;
    return c.isAfter(e) ? HistorySource.clips : HistorySource.events;
  }

  List<HistoryItem> get items {
    final horizon = _horizon;
    final all = <HistoryItem>[
      for (final c in clips) ClipItem(c),
      for (final e in events)
        if (e.clipId == null) EventItem(e),
    ]..sort((a, b) => b.at.compareTo(a.at));
    if (horizon == null) return all;
    return [
      for (final i in all)
        if (!i.at.isBefore(horizon)) i,
    ];
  }

  /// The events that belong to [clip] (their kinds, for the card).
  List<HubEvent> eventsOf(HubClip clip) => [
    for (final e in events)
      if (e.clipId == clip.id) e,
  ];

  HistoryFeed copyWith({
    List<HubClip>? clips,
    String? clipsNext,
    bool clearClipsNext = false,
    List<HubEvent>? events,
    String? eventsNext,
    bool clearEventsNext = false,
  }) => HistoryFeed(
    clips: clips ?? this.clips,
    clipsNext: clearClipsNext ? null : (clipsNext ?? this.clipsNext),
    events: events ?? this.events,
    eventsNext: clearEventsNext ? null : (eventsNext ?? this.eventsNext),
  );

  @override
  List<Object?> get props => [clips, clipsNext, events, eventsNext];
}

enum HistorySource { clips, events }

/// Items grouped by local calendar day, newest first.
List<(DateTime day, List<HistoryItem> items)> groupItemsByDay(
  List<HistoryItem> items,
) {
  final out = <(DateTime, List<HistoryItem>)>[];
  for (final i in items) {
    final l = i.at.toLocal();
    final day = DateTime(l.year, l.month, l.day);
    if (out.isNotEmpty && out.last.$1 == day) {
      out.last.$2.add(i);
    } else {
      out.add((day, [i]));
    }
  }
  return out;
}

/// "0:14", "1:05": a clip's length for its badge.
String clipDurationLabel(int ms) {
  final s = (ms / 1000).round();
  return '${s ~/ 60}:${(s % 60).toString().padLeft(2, '0')}';
}

import 'package:camstead/core/api/dto/hub_dto.dart';

/// The Events tab's filter chips.
enum EventFilter {
  all(null),
  people(Detection.person),
  pets(Detection.pet),
  crying(Detection.cry),
  sounds(Detection.sound),
  motion(Detection.motion);

  EventFilter(this.kind);

  /// The `kind` query parameter (null: every kind).
  final String? kind;

  bool matches(HubEvent e) => kind == null || e.kind == kind;
}

/// Events grouped by local calendar day, newest day first, keeping the
/// order inside each day.
List<(DateTime day, List<HubEvent> events)> groupByDay(List<HubEvent> events) {
  final out = <(DateTime, List<HubEvent>)>[];
  for (final e in events) {
    final l = e.startedAt.toLocal();
    final day = DateTime(l.year, l.month, l.day);
    if (out.isNotEmpty && out.last.$1 == day) {
      out.last.$2.add(e);
    } else {
      out.add((day, [e]));
    }
  }
  return out;
}

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/features/events/domain/event_filter.dart';
import 'package:flutter_test/flutter_test.dart';

HubEvent e(String id, DateTime at, [String kind = 'motion']) => HubEvent(
  id: id,
  cameraId: 'c',
  kind: kind,
  startedAt: at,
  hasSnapshot: false,
);

void main() {
  test('groups by local day, newest first, around midnight', () {
    final late = DateTime(2026, 10, 4, 23, 59, 59);
    final early = DateTime(2026, 10, 5, 0, 0, 1);
    final groups = groupByDay([
      e('3', early),
      e('2', late),
      e('1', late.subtract(const Duration(hours: 5))),
    ]);
    expect(groups.map((g) => g.$1), [
      DateTime(2026, 10, 5),
      DateTime(2026, 10, 4),
    ]);
    expect(groups.last.$2.map((x) => x.id), ['2', '1']);
  });

  test('filters map to the contract kinds', () {
    expect(EventFilter.all.kind, isNull);
    expect(EventFilter.people.kind, 'person');
    expect(EventFilter.pets.kind, 'pet');
    expect(EventFilter.motion.kind, 'motion');
    final now = DateTime.utc(2026);
    expect(EventFilter.people.matches(e('1', now, 'person')), isTrue);
    expect(EventFilter.people.matches(e('1', now, 'pet')), isFalse);
    expect(EventFilter.all.matches(e('1', now, 'cry')), isTrue);
  });
}

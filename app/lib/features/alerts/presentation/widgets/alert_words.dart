import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:intl/intl.dart';

/// A kind as what alerts about it: "Rings", "People", "Cars".
String alertKindLabel(AppLocalizations l, String kind) => switch (kind) {
  Detection.visitor => l.alertsKindRings,
  Detection.person => l.kindPeople,
  Detection.vehicle => l.alertsKindCars,
  Detection.pet => l.kindPets,
  Detection.cry => l.kindCry,
  Detection.sound => l.alertsKindSounds,
  _ => l.alertsKindMotion,
};

/// "Rings, people, cars", or "Nothing".
String alertKindsLine(AppLocalizations l, List<String> kinds) {
  if (kinds.isEmpty) return l.alertsNothing;
  final words = [for (final k in kinds) alertKindLabel(l, k)];
  return [
    words.first,
    for (final w in words.skip(1)) w.toLowerCase(),
  ].join(', ');
}

/// "4:30 PM"; with its day when it's more than a day away.
String untilLabel(DateTime until, DateTime now, String locale) {
  final at = until.toLocal();
  final time = DateFormat.jm(locale);
  return until.difference(now) > const Duration(hours: 24)
      ? time.addPattern('E', ' ').format(at)
      : time.format(at);
}

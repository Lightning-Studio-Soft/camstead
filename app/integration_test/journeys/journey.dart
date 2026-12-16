import 'walk.dart';

/// A bug a journey is known to hit, so `make journeys` stays a gate for
/// everything else. The journey must fail with [reason] in its message: any
/// other failure counts. Once it passes, the run fails and says to take the
/// mark off.
class KnownBug {
  const KnownBug(this.what, {required this.reason});
  final String what;
  final String reason;
}

class Journey {
  const Journey(
    this.id,
    this.body, {
    required this.area,
    this.known,
    this.hubInside = false,
    this.minutes = 4,
  });

  /// `area-what`: its name in the report, in USER_FLOWS.md and for `ONLY=`.
  final String id;
  final String area;
  final Future<void> Function(Walk w) body;
  final KnownBug? known;

  /// Phone only: the hub library in the app. Its ports are fixed, so these
  /// run one at a time.
  final bool hubInside;
  final int minutes;
}

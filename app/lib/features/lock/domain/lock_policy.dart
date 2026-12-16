import 'package:camstead/features/lock/domain/lock_settings.dart';
import 'package:equatable/equatable.dart';

/// When the app locks, and how long a wrong PIN or pattern waits.
abstract final class LockPolicy {
  /// Wrong attempts allowed before the first wait.
  static const freeAttempts = 5;
  static const firstWait = Duration(seconds: 30);
  static const maxWait = Duration(hours: 1);

  /// Lock again on return after [away] in the background. A clock that
  /// went backwards counts as long enough.
  static bool lockOnReturn(Duration away, LockAfter after) =>
      away.isNegative || away >= after.duration;

  /// The wait after [failures] wrong attempts in a row: none for the first
  /// four, 30 s after the fifth, doubling after each further one, at most
  /// an hour.
  static Duration waitAfter(int failures) {
    if (failures < freeAttempts) return Duration.zero;
    final doublings = failures - freeAttempts;
    // 30 s × 2^7 is past the cap already; stop before shifting further.
    if (doublings >= 7) return maxWait;
    final wait = firstWait * (1 << doublings);
    return wait > maxWait ? maxWait : wait;
  }
}

/// Wrong attempts in a row and the end of the current wait. Kept in secure
/// storage so restarting the app doesn't reset them.
class LockAttempts extends Equatable {
  const LockAttempts({this.failures = 0, this.until});

  factory LockAttempts.fromJson(Map<String, dynamic> j) => LockAttempts(
    failures: (j['failures'] as num?)?.toInt() ?? 0,
    until: switch (j['until']) {
      final String s => DateTime.tryParse(s),
      _ => null,
    },
  );

  final int failures;
  final DateTime? until;

  /// One more wrong attempt at [now].
  LockAttempts failed(DateTime now) {
    final f = failures + 1;
    final wait = LockPolicy.waitAfter(f);
    return LockAttempts(
      failures: f,
      until: wait == Duration.zero ? null : now.add(wait),
    );
  }

  /// Time left to wait at [now] (zero when free to try).
  Duration remaining(DateTime now) {
    final u = until;
    if (u == null) return Duration.zero;
    final left = u.difference(now);
    if (left <= Duration.zero) return Duration.zero;
    final cap = LockPolicy.waitAfter(failures);
    return left > cap ? cap : left;
  }

  bool waiting(DateTime now) => remaining(now) > Duration.zero;

  /// With the end of the wait no further than one wait from [now] (the
  /// clock was set back while waiting).
  LockAttempts normalized(DateTime now) {
    final u = until;
    if (u == null) return this;
    final cap = LockPolicy.waitAfter(failures);
    return u.difference(now) > cap
        ? LockAttempts(failures: failures, until: now.add(cap))
        : this;
  }

  Map<String, dynamic> toJson() => {
    'failures': failures,
    if (until != null) 'until': until!.toUtc().toIso8601String(),
  };

  @override
  List<Object?> get props => [failures, until];
}

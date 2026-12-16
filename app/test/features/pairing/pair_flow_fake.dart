import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:camstead/features/pairing/domain/pending_pair.dart';

import '../../helpers/fakes.dart';
import 'pair_link_test.dart' show link;

/// A request the fake waits on (ADR 0107): asked an hour before [testNow].
PendingPair pendingPair({DateTime? expiresAt, bool away = false}) =>
    PendingPair(
      link: link(),
      requestId: '0192a8f0-0000-7000-8000-0000000000f1',
      token: 'phone-made-token',
      expiresAt: expiresAt ?? testNow.add(const Duration(hours: 23)),
      hub: HubInfo(
        id: PairLink.parse(link()).hubId,
        name: 'Home',
        version: '0.1.0',
        time: testNow,
        cameraCount: 2,
        mode: HubMode.home,
        publicKey: 'Zm9vYmFyYmF6cXV4Zm9vYmFyYmF6cXV4Zm9vYmFyYmE',
      ),
    ).at(away ? null : PairLink.parse(link()).addresses.first);

/// The pair screen's flow in memory: [start] answers what the test says;
/// `status` answers the statuses given, in turn, then pending.
class FakePairFlow implements PairFlow {
  FakePairFlow({
    Future<Result<PairStep>> Function(PairLink link)? start,
    this.saved,
    List<Result<PairRequestStatus>> statuses = const [],
    this.paired,
    this.pinned = false,
  }) : _start = start,
       _statuses = [...statuses];

  /// Pairs at once with what [pair] answers (no request).
  factory FakePairFlow.direct(
    Future<Result<PairedHub>> Function(PairLink link) pair,
  ) => FakePairFlow(
    start: (l) async => (await pair(l)).map<PairStep>(PairedNow.new),
  );

  final Future<Result<PairStep>> Function(PairLink link)? _start;
  final List<Result<PairRequestStatus>> _statuses;

  /// What [complete] pairs as.
  final PairedHub? paired;

  /// The phone has the link's hub pinned to another certificate.
  final bool pinned;

  @override
  bool pinnedElsewhere(PairLink link) => pinned;

  /// The request kept on the phone.
  PendingPair? saved;
  final waits = <Duration>[];
  int cancelled = 0;
  int completed = 0;

  @override
  Future<Result<PairStep>> start(PairLink link) async {
    final r = await (_start ?? (_) async => throw StateError('no start'))(link);
    if (r case Ok(value: Waiting(:final pending))) saved = pending;
    return r;
  }

  @override
  Future<PendingPair?> pending() async => saved;

  @override
  Future<Result<PairRequestStatus>> status(
    PendingPair pending, {
    Duration wait = Duration.zero,
  }) async {
    waits.add(wait);
    return _statuses.isEmpty
        ? const Ok(PairRequestStatus(state: PairRequestState.pending))
        : _statuses.removeAt(0);
  }

  @override
  Future<Result<PairedHub>> complete(
    PendingPair pending,
    PairRequestStatus status,
  ) async {
    completed++;
    saved = null;
    final hub = paired;
    return hub == null
        ? const Err(AppFailure(FailureKind.unknown, code: 'bad_answer'))
        : Ok(hub);
  }

  @override
  Future<void> cancel(PendingPair pending) async {
    cancelled++;
    saved = null;
  }

  @override
  Future<void> forget() async => saved = null;
}

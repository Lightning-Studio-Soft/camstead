import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/account/presentation/cubit/terms_cubit.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:camstead/features/pairing/domain/pending_pair.dart';
import 'package:clock/clock.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum PairStage {
  /// Scanning / waiting for a pasted link.
  idle,

  /// A link opened from outside the app waits for Pair ([PairingCubit.offer]):
  /// nothing has reached the hub yet.
  confirming,
  connecting,

  /// An owner or admin must let this phone in (ADR 0107).
  waiting,
  paired,
  failed,
}

/// Failures a request ends with (ADR 0107): words in `failureText`.
const pairDenied = AppFailure(FailureKind.forbidden, code: 'pair_denied');
const pairExpired = AppFailure(FailureKind.notFound, code: 'pair_expired');

class PairingState extends Equatable {
  const PairingState({
    this.stage = PairStage.idle,
    this.link,
    this.hubName,
    this.failure,
    this.pending,
  });

  final PairStage stage;
  final PairLink? link;

  /// The paired hub's name (after success), else the link's.
  final String? hubName;
  final AppFailure? failure;

  /// The request this phone waits on ([PairStage.waiting]).
  final PendingPair? pending;

  bool get busy => stage == PairStage.connecting || stage == PairStage.paired;

  @override
  List<Object?> get props => [stage, link, hubName, failure, pending];
}

/// Pair screen: a scanned or pasted link → connecting → paired / failed;
/// or, on a hub that has an owner, waiting for an owner or admin to let
/// this phone in (ADR 0107). The request is kept across launches: [resume]
/// picks it up.
///
/// While waiting it asks where the request stands: at home a long poll
/// ([longPoll]) on the hub, away from home through the rendezvous; each
/// check starts at least [pollEvery] after the last one started. When the
/// cubit closes still waiting, [onLeave] hands the request to the
/// background check (once a minute).
class PairingCubit extends Cubit<PairingState> {
  PairingCubit(
    this._flow, {
    Clock clock = const Clock(),
    Future<void> Function(Duration)? delay,
    this.onWait,
    this.onLeave,
    this.longPoll = const Duration(seconds: 25),
    this.pollEvery = const Duration(seconds: 10),
    this.agreeFirst = agreeToTermsBeforeSetup,
  }) : _clock = clock,
       _delay = delay ?? Future<void>.delayed,
       super(const PairingState());

  final PairFlow _flow;
  final Clock _clock;
  final Future<void> Function(Duration) _delay;

  /// This screen waits on the request itself (the background check pauses).
  final void Function()? onWait;

  /// Closed while still waiting.
  final void Function()? onLeave;
  final Duration longPoll;
  final Duration pollEvery;

  /// The terms, agreed before the first pairing ("Before you start"):
  /// false leaves the screen as it was.
  final Future<bool> Function() agreeFirst;
  var _agreeing = false;

  /// Bumped to stop a running check loop.
  var _watch = 0;

  /// A request this phone made before (another launch, or the screen was
  /// left): wait on it again.
  Future<void> resume() async {
    if (state.stage != PairStage.idle) return;
    final pending = await _flow.pending();
    if (isClosed || pending == null || state.stage != PairStage.idle) return;
    _waitOn(pending);
  }

  /// A QR code was read or a link pasted. Ignored while busy or showing a
  /// failure (the user dismisses it first).
  Future<void> submit(String raw) async {
    if (state.stage != PairStage.idle) return;
    final link = _parse(raw);
    if (link != null) await _connect(link);
  }

  /// A camstead://pair link opened from outside the app (any web page, QR
  /// code or app can open one): shows what it names and waits for
  /// [confirm]. Nothing is sent to the hub before then. A link naming a
  /// hub this phone has pinned to another certificate fails at once
  /// ([hubPinnedElsewhere]).
  void offer(String raw) {
    if (state.stage != PairStage.idle) return;
    final link = _parse(raw);
    if (link == null) return;
    if (_flow.pinnedElsewhere(link)) {
      _fail(hubPinnedElsewhere, link: link);
      return;
    }
    emit(
      PairingState(
        stage: PairStage.confirming,
        link: link,
        hubName: link.hubName,
      ),
    );
  }

  /// Pair tapped on an offered link.
  Future<void> confirm() async {
    final link = state.link;
    if (state.stage != PairStage.confirming || link == null) return;
    await _connect(link);
  }

  /// The link, or null after showing it isn't one.
  PairLink? _parse(String raw) {
    try {
      return PairLink.parse(raw);
    } on PairLinkException {
      emit(
        const PairingState(
          stage: PairStage.failed,
          failure: AppFailure(FailureKind.invalidLink),
        ),
      );
      return null;
    }
  }

  Future<void> _connect(PairLink link) async {
    if (_agreeing) return;
    _agreeing = true;
    final agreed = await agreeFirst();
    _agreeing = false;
    if (!agreed || isClosed) return;
    emit(
      PairingState(
        stage: PairStage.connecting,
        link: link,
        hubName: link.hubName,
      ),
    );
    final r = await _flow.start(link);
    if (isClosed) return;
    switch (r) {
      case Ok(value: PairedNow(:final hub)):
        emit(
          PairingState(stage: PairStage.paired, link: link, hubName: hub.name),
        );
      case Ok(value: Waiting(:final pending)):
        _waitOn(pending);
      case Err(:final failure):
        _fail(failure, link: link);
    }
  }

  void _waitOn(PendingPair pending) {
    emit(
      PairingState(
        stage: PairStage.waiting,
        hubName: pending.hub.name,
        pending: pending,
      ),
    );
    onWait?.call();
    unawaited(_check(pending, ++_watch));
  }

  /// Asks where [pending] stands until it's answered, expires, or the
  /// waiting stops.
  Future<void> _check(PendingPair pending, int watch) async {
    bool still() =>
        !isClosed && _watch == watch && state.stage == PairStage.waiting;
    while (still()) {
      if (!_clock.now().isBefore(pending.expiresAt)) {
        await _flow.forget();
        if (still()) _fail(pairExpired);
        return;
      }
      final started = _clock.now();
      final r = await _flow.status(pending, wait: longPoll);
      if (!still()) return;
      switch (r) {
        case Ok(value: final s) when s.state == PairRequestState.approved:
          final done = await _flow.complete(pending, s);
          if (!still()) return;
          switch (done) {
            case Ok(value: final hub):
              emit(PairingState(stage: PairStage.paired, hubName: hub.name));
            case Err(:final failure):
              _fail(failure);
          }
          return;
        case Ok(value: final s) when s.state == PairRequestState.denied:
          await _flow.forget();
          if (still()) _fail(pairDenied);
          return;
        case Ok(value: final s) when s.state.closed:
          await _flow.forget();
          if (still()) _fail(pairExpired);
          return;
        // The hub forgot it (a day after it closed).
        case Err(:final failure) when failure.kind == FailureKind.notFound:
          await _flow.forget();
          if (still()) _fail(pairExpired);
          return;
        // Pending, or the hub didn't answer: ask again.
        case Ok() || Err():
          break;
      }
      final spent = _clock.now().difference(started);
      if (spent < pollEvery) await _delay(pollEvery - spent);
    }
  }

  void _fail(AppFailure failure, {PairLink? link}) => emit(
    PairingState(
      stage: PairStage.failed,
      link: link,
      hubName: link?.hubName ?? state.hubName,
      failure: failure,
    ),
  );

  /// This phone stops waiting: the hub forgets the request too.
  Future<void> cancel() async {
    final pending = state.pending;
    if (state.stage != PairStage.waiting || pending == null) return;
    _watch++;
    emit(const PairingState());
    await _flow.cancel(pending);
  }

  /// Tries the same link again.
  Future<void> retry() async {
    final link = state.link;
    if (link == null || state.stage != PairStage.failed) return reset();
    await _connect(link);
  }

  /// Back to scanning.
  void reset() => emit(const PairingState());

  @override
  Future<void> close() {
    _watch++;
    if (state.stage == PairStage.waiting) onLeave?.call();
    return super.close();
  }
}

import 'dart:async';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/nearby_hubs.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/domain/homes_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum AskHomeStep {
  /// Reading the account's requests, then looking on the network.
  looking,

  /// [AskHomeState.hubs] answered here.
  found,

  /// No hub on this network.
  nothing,

  /// Asked: the owner hasn't answered.
  waiting,

  /// Approved: pairing with the invite.
  joining,

  /// Approved, but the hub didn't answer yet.
  approved,
}

enum AskHomeEffect { joined, denied, failed }

class AskHomeState extends Equatable {
  const AskHomeState({
    this.step = AskHomeStep.looking,
    this.hubs = const [],
    this.asking,
    this.closed = const {},
    this.request,
    this.effect,
    this.effectId = 0,
    this.effectFailure,
  });

  final AskHomeStep step;
  final List<NearbyHub> hubs;

  /// The hub being asked about.
  final String? asking;

  /// Hubs nobody can be asked about: not linked to an account.
  final Set<String> closed;

  /// What the owner was asked.
  final OutgoingJoinRequest? request;

  final AskHomeEffect? effect;
  final int effectId;
  final AppFailure? effectFailure;

  AskHomeState copyWith({
    AskHomeStep? step,
    List<NearbyHub>? hubs,
    String? Function()? asking,
    Set<String>? closed,
    OutgoingJoinRequest? Function()? request,
    AskHomeEffect? effect,
    AppFailure? effectFailure,
  }) => AskHomeState(
    step: step ?? this.step,
    hubs: hubs ?? this.hubs,
    asking: asking == null ? this.asking : asking(),
    closed: closed ?? this.closed,
    request: request == null ? this.request : request(),
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
    effectFailure: effectFailure,
  );

  @override
  List<Object?> get props => [
    step,
    hubs,
    asking,
    closed,
    request,
    effect,
    effectId,
    effectFailure,
  ];
}

/// Looks for hubs once, on the phone's /24 or on what is `wider` around it
/// (`NearbyHubFinder.find`).
typedef FindHubs = Future<List<NearbyHub>> Function(
  Set<String> except, {
  required bool wider,
});

/// Signed in, and no hub knows this account (contracts/homes.md §2a): finds
/// the home on this network, asks its owner, waits for the answer and joins
/// by itself. A request made earlier is picked up where it was.
class AskHomeCubit extends Cubit<AskHomeState> {
  AskHomeCubit({
    required HomesRepository homes,
    required FindHubs find,
    required Iterable<String> Function() pairedIds,
    required Future<String> Function() publicKey,
    required Future<String> Function() deviceName,
    required Future<String?> Function(String sealed, String requestId)
    openInvite,
    required Future<Result<PairedHub>> Function(PairLink link) pair,
  }) : _homes = homes,
       _find = find,
       _pairedIds = pairedIds,
       _publicKey = publicKey,
       _deviceName = deviceName,
       _openInvite = openInvite,
       _pair = pair,
       super(const AskHomeState());

  final HomesRepository _homes;
  final FindHubs _find;
  final Iterable<String> Function() _pairedIds;
  final Future<String> Function() _publicKey;
  final Future<String> Function() _deviceName;
  final Future<String?> Function(String sealed, String requestId) _openInvite;
  final Future<Result<PairedHub>> Function(PairLink link) _pair;

  /// The first look only makes an iPhone ask to use the local network:
  /// nothing answers until the person says yes, so it looks again. Every
  /// second look is the wider one.
  static const looks = 4;
  static const lookEvery = Duration(seconds: 2);

  /// How often the owner's answer is read while this shows.
  static const pollEvery = Duration(seconds: 5);

  Timer? _poll;
  var _checking = false;

  /// The newest start or look: an older one still running stops.
  var _run = 0;

  /// Picks up a request made earlier, else looks for the home, [times] over.
  Future<void> start({int times = looks}) async {
    final run = _begin();
    final r = await _homes.joinRequests();
    if (_stale(run)) return;
    final mine = [
      for (final o in r.valueOrNull?.outgoing ?? const <OutgoingJoinRequest>[])
        if (o.home) o,
    ];
    final approved = mine
        .where((o) => o.state == JoinState.approved && o.invite != null)
        .firstOrNull;
    if (approved != null) return await join(approved);
    final pending = mine.where((o) => o.state == JoinState.pending).firstOrNull;
    if (pending != null) return _wait(pending);
    await _look(run, times);
  }

  /// Looks for hubs on this network again.
  Future<void> look() => _look(_begin(), looks);

  int _begin() {
    _poll?.cancel();
    emit(
      state.copyWith(
        step: AskHomeStep.looking,
        request: () => null,
        asking: () => null,
      ),
    );
    return ++_run;
  }

  bool _stale(int run) => isClosed || run != _run;

  Future<void> _look(int run, int times) async {
    for (var i = 0; i < times; i++) {
      if (i > 0) await Future<void>.delayed(lookEvery);
      if (_stale(run)) return;
      final hubs = await _find(_pairedIds().toSet(), wider: i.isOdd);
      if (_stale(run)) return;
      if (hubs.isNotEmpty) {
        emit(state.copyWith(step: AskHomeStep.found, hubs: hubs));
        return;
      }
    }
    if (_stale(run)) return;
    emit(state.copyWith(step: AskHomeStep.nothing, hubs: const []));
  }

  /// Asks [hub]'s owner to let this person in.
  Future<void> ask(NearbyHub hub) async {
    if (state.asking != null || state.step != AskHomeStep.found) return;
    final run = _run;
    emit(state.copyWith(asking: () => hub.id));
    final r = await _homes.askToJoin(
      JoinRequestCreate.home(
        hubId: hub.id,
        publicKey: await _publicKey(),
        deviceName: await _deviceName(),
      ),
    );
    if (_stale(run)) return;
    switch (r) {
      case Ok(:final value):
        _wait(value);
      // Nobody linked that hub to an account: only an invite works.
      case Err(:final failure) when failure.kind == FailureKind.notFound:
        emit(
          state.copyWith(asking: () => null, closed: {...state.closed, hub.id}),
        );
      case Err(:final failure):
        emit(
          state.copyWith(
            asking: () => null,
            effect: AskHomeEffect.failed,
            effectFailure: failure,
          ),
        );
    }
  }

  void _wait(OutgoingJoinRequest request) {
    emit(
      state.copyWith(
        step: AskHomeStep.waiting,
        asking: () => null,
        request: () => request,
      ),
    );
    _poll?.cancel();
    _poll = Timer.periodic(pollEvery, (_) => unawaited(_check()));
  }

  Future<void> _check() async {
    final request = state.request;
    if (_checking || request == null) return;
    final run = _run;
    _checking = true;
    final r = await _homes.joinRequests();
    _checking = false;
    if (_stale(run) || state.step != AskHomeStep.waiting) return;
    // Offline for a moment: the next one tells.
    if (r case Ok(:final value)) {
      final now = value.outgoing.where((o) => o.id == request.id).firstOrNull;
      switch (now?.state) {
        case JoinState.pending:
          break;
        case JoinState.approved when now!.invite != null:
          await join(now);
        case JoinState.denied:
          emit(state.copyWith(effect: AskHomeEffect.denied));
          await look();
        // Expired, or the owner removed it.
        case _:
          await look();
      }
    }
  }

  /// Pairs with the approved [request]'s invite, then removes the request.
  Future<void> join(OutgoingJoinRequest request) async {
    final sealed = request.invite;
    if (state.step == AskHomeStep.joining || sealed == null) return;
    _poll?.cancel();
    final run = ++_run;
    emit(
      state.copyWith(
        step: AskHomeStep.joining,
        asking: () => null,
        request: () => request,
      ),
    );
    final uri = await _openInvite(sealed, request.id);
    final link = uri == null ? null : PairLink.tryParse(uri);
    if (_stale(run)) return;
    // Sealed to a key this phone no longer has (it was set up again): ask
    // again.
    if (link == null) {
      await _homes.deleteJoin(request.id);
      if (!_stale(run)) await look();
      return;
    }
    final r = await _pair(link);
    if (r.isOk) await _homes.deleteJoin(request.id);
    if (_stale(run)) return;
    emit(
      state.copyWith(
        step: r.isOk ? AskHomeStep.joining : AskHomeStep.approved,
        effect: r.isOk ? AskHomeEffect.joined : AskHomeEffect.failed,
        effectFailure: r.failureOrNull,
      ),
    );
  }

  /// Takes the request back, and looks again.
  Future<void> cancel() async {
    final request = state.request;
    if (request == null || state.step == AskHomeStep.joining) return;
    final run = _begin();
    await _homes.deleteJoin(request.id);
    if (!_stale(run)) await _look(run, looks);
  }

  @override
  Future<void> close() {
    _poll?.cancel();
    return super.close();
  }
}

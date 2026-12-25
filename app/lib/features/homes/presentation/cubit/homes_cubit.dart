import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/features/homes/data/rejoin_repository.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/domain/homes_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum HomesEffect { rejoined, failed }

class HomesState extends Equatable {
  const HomesState({
    this.loading = false,
    this.homes,
    this.failure,
    this.paired = const {},
    this.rejoining,
    this.notHome = const {},
    this.incoming = 0,
    this.effect,
    this.effectId = 0,
    this.effectFailure,
    this.rejoinedAs,
  });

  final bool loading;

  /// The account's homes; null until loaded.
  final List<Home>? homes;

  /// Why the list didn't load.
  final AppFailure? failure;

  /// Hubs already paired with this phone.
  final Set<String> paired;

  /// The hub being rejoined.
  final String? rejoining;

  /// Hubs that didn't answer on the home network (away from home).
  final Set<String> notHome;

  /// Join requests waiting for this account's answer.
  final int incoming;

  final HomesEffect? effect;
  final int effectId;
  final AppFailure? effectFailure;

  /// What this phone is on the home it just rejoined.
  final HubRole? rejoinedAs;

  /// The account's homes this phone isn't paired with.
  List<Home> get elsewhere => [
    for (final h in homes ?? const <Home>[])
      if (!paired.contains(h.hubId)) h,
  ];

  HomesState copyWith({
    bool? loading,
    List<Home>? homes,
    AppFailure? Function()? failure,
    Set<String>? paired,
    String? Function()? rejoining,
    Set<String>? notHome,
    int? incoming,
    HomesEffect? effect,
    AppFailure? effectFailure,
    HubRole? rejoinedAs,
  }) => HomesState(
    loading: loading ?? this.loading,
    homes: homes ?? this.homes,
    failure: failure == null ? this.failure : failure(),
    paired: paired ?? this.paired,
    rejoining: rejoining == null ? this.rejoining : rejoining(),
    notHome: notHome ?? this.notHome,
    incoming: incoming ?? this.incoming,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
    effectFailure: effectFailure,
    rejoinedAs: rejoinedAs ?? this.rejoinedAs,
  );

  @override
  List<Object?> get props => [
    loading,
    homes,
    failure,
    paired,
    rejoining,
    notHome,
    incoming,
    effect,
    effectId,
    effectFailure,
    rejoinedAs,
  ];
}

/// The signed-in account's homes (contracts/homes.md §1–§2): which are on
/// this phone, and rejoining the others from the home network.
class HomesCubit extends Cubit<HomesState> {
  HomesCubit({
    required HomesRepository homes,
    required Future<Result<PairedHub>> Function(Home home) rejoin,
    required Iterable<String> Function() pairedIds,
  }) : _homes = homes,
       _rejoin = rejoin,
       _pairedIds = pairedIds,
       super(const HomesState());

  final HomesRepository _homes;
  final Future<Result<PairedHub>> Function(Home home) _rejoin;
  final Iterable<String> Function() _pairedIds;

  /// The homes, and how many join requests wait.
  Future<void> load() async {
    emit(state.copyWith(loading: true, paired: _pairedIds().toSet()));
    final results = await (_homes.homes(), _homes.joinRequests()).wait;
    if (isClosed) return;
    final (homes, requests) = results;
    emit(
      state.copyWith(
        loading: false,
        homes: homes.valueOrNull,
        failure: () => homes.failureOrNull,
        paired: _pairedIds().toSet(),
        incoming: requests.valueOrNull?.pendingIncoming ?? state.incoming,
      ),
    );
  }

  /// Rejoins [home]: as owner with the account it's linked to, else as what
  /// the person's phone there is (ADR 0126). Away from home it says so (and the home can
  /// be tried again); a refusal or another failure is an effect.
  Future<void> rejoin(Home home) async {
    if (state.rejoining != null) return;
    emit(
      state.copyWith(
        rejoining: () => home.hubId,
        notHome: {...state.notHome}..remove(home.hubId),
      ),
    );
    final r = await _rejoin(home);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(
          state.copyWith(
            rejoining: () => null,
            paired: {...state.paired, home.hubId},
            effect: HomesEffect.rejoined,
            rejoinedAs: value.role,
          ),
        );
      case Err(:final failure)
          when failure.code == RejoinRepository.notHome.code:
        emit(
          state.copyWith(
            rejoining: () => null,
            notHome: {...state.notHome, home.hubId},
          ),
        );
      case Err(:final failure):
        emit(
          state.copyWith(
            rejoining: () => null,
            effect: HomesEffect.failed,
            effectFailure: failure,
          ),
        );
    }
  }

  /// Signed out: nothing to show.
  void clear() => emit(const HomesState());
}

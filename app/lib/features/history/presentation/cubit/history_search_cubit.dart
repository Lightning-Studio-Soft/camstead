import 'package:bloc/bloc.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';

enum HistorySearchStatus { idle, loading, done, failed }

class HistorySearchState extends Equatable {
  const HistorySearchState({
    this.query = '',
    this.status = HistorySearchStatus.idle,
    this.result,
    this.failure,
  });

  /// The words searched for; empty: History shows its feed.
  final String query;
  final HistorySearchStatus status;
  final EventSearch? result;
  final AppFailure? failure;

  bool get active => query.isNotEmpty;

  @override
  List<Object?> get props => [query, status, result, failure];
}

/// History's search: events by what their picture shows (ADR 0113). With
/// the hub's search model they're ranked by picture, else by the AI's
/// words.
class HistorySearchCubit extends Cubit<HistorySearchState> {
  HistorySearchCubit(HubRepository hub)
    : _hub = hub,
      super(const HistorySearchState());

  final HubRepository _hub;
  var _generation = 0;

  Future<void> search(String words, {String? cameraId}) async {
    final q = words.trim();
    if (q.isEmpty) return clear();
    final gen = ++_generation;
    emit(
      HistorySearchState(
        query: q,
        status: HistorySearchStatus.loading,
        result: state.query == q ? state.result : null,
      ),
    );
    final r = await _hub.searchEvents(q, cameraId: cameraId);
    // A newer search or a clear won.
    if (isClosed || gen != _generation) return;
    emit(
      r.when(
        ok: (found) => HistorySearchState(
          query: q,
          status: HistorySearchStatus.done,
          result: found,
        ),
        err: (f) => HistorySearchState(
          query: q,
          status: HistorySearchStatus.failed,
          failure: f,
        ),
      ),
    );
  }

  void clear() {
    _generation++;
    emit(const HistorySearchState());
  }
}

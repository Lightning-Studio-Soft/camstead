import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

class ActivityState extends Equatable {
  const ActivityState({
    this.loading = true,
    this.entries = const [],
    this.nextBefore,
    this.loadingMore = false,
    this.failure,
  });

  final bool loading;
  final List<AuditEntry> entries;
  final String? nextBefore;
  final bool loadingMore;
  final AppFailure? failure;

  bool get hasMore => nextBefore != null;

  ActivityState copyWith({
    bool? loading,
    List<AuditEntry>? entries,
    String? nextBefore,
    bool clearNext = false,
    bool? loadingMore,
    AppFailure? failure,
  }) => ActivityState(
    loading: loading ?? this.loading,
    entries: entries ?? this.entries,
    nextBefore: clearNext ? null : (nextBefore ?? this.nextBefore),
    loadingMore: loadingMore ?? this.loadingMore,
    failure: failure ?? this.failure,
  );

  @override
  List<Object?> get props => [
    loading,
    entries,
    nextBefore,
    loadingMore,
    failure,
  ];
}

/// Settings → Hub → Activity (owner): who did what, newest first.
class ActivityCubit extends Cubit<ActivityState> {
  ActivityCubit(HubRepository hub) : _hub = hub, super(const ActivityState());

  final HubRepository _hub;
  static const pageSize = 50;

  Future<void> load() async {
    final r = await _hub.audit(limit: pageSize);
    if (isClosed) return;
    emit(
      ActivityState(
        loading: false,
        entries: r.valueOrNull?.entries ?? const [],
        nextBefore: r.valueOrNull?.nextBefore,
        failure: r.failureOrNull,
      ),
    );
  }

  Future<void> loadMore() async {
    final before = state.nextBefore;
    if (before == null || state.loadingMore) return;
    emit(state.copyWith(loadingMore: true));
    final r = await _hub.audit(before: before, limit: pageSize);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(
          state.copyWith(
            loadingMore: false,
            entries: [...state.entries, ...value.entries],
            nextBefore: value.nextBefore,
            clearNext: value.nextBefore == null,
          ),
        );
      case Err(:final failure):
        emit(state.copyWith(loadingMore: false, failure: failure));
    }
  }
}

import 'dart:async';

import 'package:bloc/bloc.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/kept_reads.dart';
import 'package:equatable/equatable.dart';

enum LocalAiLoad { loading, ready, failed }

class LocalAiState extends Equatable {
  const LocalAiState({
    this.load = LocalAiLoad.loading,
    this.status,
    this.saving = const {},
    this.failure,
    this.effectId = 0,
  });

  final LocalAiLoad load;
  final AiStatus? status;

  /// Tasks whose switch is on its way to the hub.
  final Set<String> saving;

  /// The last failure: the page's on load, a toast's on a switch.
  final AppFailure? failure;

  /// Bumped when a switch fails (the page shows a toast).
  final int effectId;

  LocalAiState copyWith({
    LocalAiLoad? load,
    AiStatus? status,
    Set<String>? saving,
    AppFailure? failure,
    int? effectId,
  }) => LocalAiState(
    load: load ?? this.load,
    status: status ?? this.status,
    saving: saving ?? this.saving,
    failure: failure ?? this.failure,
    effectId: effectId ?? this.effectId,
  );

  @override
  List<Object?> get props => [load, status, saving, failure, effectId];
}

/// Settings → AI on this hub (ADR 0113): what the hub's machine affords and
/// each task's switch. While a model downloads, the page asks again every
/// [pollEvery].
class LocalAiCubit extends Cubit<LocalAiState>
    with ReloadsKeptReads<LocalAiState> {
  LocalAiCubit(HubRepository hub, {this.pollEvery = const Duration(seconds: 1)})
    : _hub = hub,
      super(const LocalAiState()) {
    reloadOnRefresh(_hub, load);
  }

  final HubRepository _hub;
  final Duration pollEvery;
  Timer? _poll;

  Future<void> load() async {
    final r = await _hub.ai();
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(load: LocalAiLoad.ready, status: value));
        _pollWhileDownloading(value);
      case Err(:final failure):
        // A status already shown stays; the next poll tries again.
        final shown = state.status;
        if (shown == null) {
          emit(state.copyWith(load: LocalAiLoad.failed, failure: failure));
        } else {
          _pollWhileDownloading(shown);
        }
    }
  }

  /// Turns [task] on (the hub downloads its model) or off (it deletes it).
  Future<void> setTask(String task, {required bool on}) async {
    final current = state.status;
    if (current == null || state.saving.contains(task)) return;
    // Shown at once; the hub's answer replaces it.
    emit(
      state.copyWith(
        saving: {...state.saving, task},
        status: current.copyWith(
          tasks: [
            for (final t in current.tasks)
              if (t.task == task) t.copyWith(on: on) else t,
          ],
        ),
      ),
    );
    final r = await _hub.setAi(AiPatch.task(task, on: on));
    if (isClosed) return;
    final saving = {...state.saving}..remove(task);
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(status: value, saving: saving));
        _pollWhileDownloading(value);
      case Err(:final failure):
        emit(
          state.copyWith(
            status: current,
            saving: saving,
            failure: failure,
            effectId: state.effectId + 1,
          ),
        );
    }
  }

  void _pollWhileDownloading(AiStatus status) {
    _poll?.cancel();
    _poll = null;
    if (!status.downloading || isClosed) return;
    _poll = Timer(pollEvery, () => unawaited(load()));
  }

  @override
  Future<void> close() {
    _poll?.cancel();
    return super.close();
  }
}

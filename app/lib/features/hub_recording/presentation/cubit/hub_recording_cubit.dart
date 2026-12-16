import 'dart:async';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum HubRecordingEffect { failed }

class HubRecordingState extends Equatable {
  const HubRecordingState({
    this.loading = true,
    this.saving = false,
    this.recording,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;
  final bool saving;
  final LocalRecording? recording;
  final AppFailure? failure;
  final HubRecordingEffect? effect;
  final int effectId;

  LocalRecordingPlan? get plan => recording?.plan;

  /// 24/7 and schedules are possible (not a battery camera).
  bool get canContinuous => recording?.continuous ?? true;

  /// HD can be chosen: a camera that serves one stream at a time records
  /// Standard (it follows HD while someone watches HD).
  bool get canHd =>
      (recording?.streams.contains(StreamKind.main) ?? false) &&
      !(recording?.singleStream ?? false);

  HubRecordingState copyWith({
    bool? loading,
    bool? saving,
    LocalRecording? recording,
    AppFailure? failure,
    bool clearFailure = false,
    HubRecordingEffect? effect,
  }) => HubRecordingState(
    loading: loading ?? this.loading,
    saving: saving ?? this.saving,
    recording: recording ?? this.recording,
    failure: clearFailure ? null : (failure ?? this.failure),
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    loading,
    saving,
    recording,
    failure,
    effect,
    effectId,
  ];
}

/// A camera's recording to the hub (ADR 0036): off, events, 24/7 or a
/// schedule, the stream and the days kept. Each change is saved at once;
/// a refused one comes back as it was. While 24/7 or a schedule is on, its
/// status is read again every [refreshEvery] (null: never): capturing,
/// waiting, the minutes kept. A save's own answer can predate the change
/// (a fresh 24/7 reads "not recording" until the hub starts it).
class HubRecordingCubit extends Cubit<HubRecordingState> {
  HubRecordingCubit(
    HubRepository hub, {
    required this.cameraId,
    this.refreshEvery,
  }) : _hub = hub,
       super(const HubRecordingState());

  /// What the screen uses (the module passes it; tests opt in).
  static const whileRecording = Duration(seconds: 5);

  final HubRepository _hub;
  final String cameraId;
  final Duration? refreshEvery;
  var _generation = 0;

  /// Bumped by every read and write but the refresh's own, so a refresh
  /// still on its way never overwrites what came after it.
  var _epoch = 0;
  Timer? _refresh;

  Future<void> load() async {
    _epoch++;
    // Retry after a failure shows the skeleton again, not a stuck error.
    if (state.recording == null && !state.loading) {
      emit(state.copyWith(loading: true));
    }
    final r = await _hub.localRecording(cameraId);
    if (isClosed) return;
    emit(
      r.when(
        ok: (v) =>
            state.copyWith(loading: false, recording: v, clearFailure: true),
        err: (f) => state.copyWith(loading: false, failure: f),
      ),
    );
    _follow();
  }

  /// Refreshes while video is wanted around the clock or on a schedule.
  void _follow() {
    final every = refreshEvery;
    final continuous = state.plan?.record.isContinuous ?? false;
    if (every == null || isClosed || !continuous) {
      _refresh?.cancel();
      _refresh = null;
      return;
    }
    _refresh ??= Timer.periodic(every, (_) => unawaited(_refreshNow()));
  }

  Future<void> _refreshNow() async {
    if (state.saving) return;
    final epoch = _epoch;
    final r = await _hub.localRecording(cameraId);
    if (isClosed || epoch != _epoch || state.saving) return;
    if (r.valueOrNull case final value?) {
      emit(state.copyWith(recording: value));
      _follow();
    }
  }

  @override
  Future<void> close() {
    _refresh?.cancel();
    return super.close();
  }

  /// [schedule] comes with [LocalRecord.schedule] when there's none yet.
  Future<void> setRecord(LocalRecord record, {RecordSchedule? schedule}) {
    final plan = state.plan;
    if (plan == null) return Future.value();
    final next = plan.copyWith(
      record: record,
      schedule: record == LocalRecord.schedule
          ? (schedule ?? plan.schedule)
          : null,
      clearSchedule: record != LocalRecord.schedule,
      // A single-stream camera records Standard.
      stream: state.canHd ? null : StreamKind.sub,
    );
    if (record == LocalRecord.schedule && next.schedule == null) {
      return Future.value();
    }
    return _save(next);
  }

  Future<void> setSchedule(RecordSchedule schedule) => _save(
    (state.plan ?? const LocalRecordingPlan()).copyWith(
      record: LocalRecord.schedule,
      schedule: schedule,
    ),
  );

  Future<void> setStream(StreamKind stream) {
    final plan = state.plan;
    if (plan == null || (stream == StreamKind.main && !state.canHd)) {
      return Future.value();
    }
    return _save(plan.copyWith(stream: stream));
  }

  Future<void> setRetention(int days) {
    final plan = state.plan;
    if (plan == null) return Future.value();
    return _save(plan.copyWith(retentionDays: days));
  }

  /// The camera's sound in the hub's video of it (2026-10-17).
  Future<void> setAudio({required bool on}) {
    final plan = state.plan;
    if (plan == null || state.recording?.audio == null) return Future.value();
    return _save(plan.copyWith(audio: on));
  }

  Future<void> _save(LocalRecordingPlan next) async {
    final before = state.recording;
    if (before == null || next == before.plan) return;
    final gen = ++_generation;
    _epoch++;
    emit(state.copyWith(saving: true, recording: before.copyWith(plan: next)));
    final r = await _hub.setLocalRecording(cameraId, next);
    if (isClosed || gen != _generation) return;
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(saving: false, recording: value));
        _follow();
      case Err(:final failure):
        emit(
          state.copyWith(
            saving: false,
            recording: before,
            failure: failure,
            effect: HubRecordingEffect.failed,
          ),
        );
    }
  }
}

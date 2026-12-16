import 'package:camstead/core/api/dto/clip_export_dto.dart';
import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum SdScheduleEffect { saved, changed, failed }

class SdScheduleState extends Equatable {
  const SdScheduleState({
    this.loading = true,
    this.schedule,
    this.edits = const [],
    this.saving = false,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;

  /// As the camera has it (last read).
  final SdSchedule? schedule;

  /// Weeks changed and not saved yet.
  final List<AlarmWeek> edits;
  final bool saving;
  final AppFailure? failure;
  final SdScheduleEffect? effect;
  final int effectId;

  bool get dirty => edits.isNotEmpty;
  bool get busy => loading || saving;

  /// No card, or a card without schedules.
  bool get unsupported =>
      schedule == null && failure?.kind == FailureKind.unsupported;

  /// What the screen shows: the camera's weeks with the edits.
  List<AlarmWeek> get weeks =>
      schedule == null ? const [] : weeksWith(schedule!.schedule, edits);

  SdScheduleState _with({
    bool? loading,
    SdSchedule? schedule,
    List<AlarmWeek>? edits,
    bool? saving,
    AppFailure? failure,
    bool clearFailure = false,
    SdScheduleEffect? effect,
  }) => SdScheduleState(
    loading: loading ?? this.loading,
    schedule: schedule ?? this.schedule,
    edits: edits ?? this.edits,
    saving: saving ?? this.saving,
    failure: clearFailure ? null : failure ?? this.failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    loading,
    schedule,
    edits,
    saving,
    failure,
    effect,
    effectId,
  ];
}

/// Camera settings → Recording → Card schedule (2026-10-17): when the
/// camera records to its card, hour by hour, for each trigger. Changes wait
/// for Save; a failed save reloads what the camera has and keeps the edits
/// (a stale one says the settings changed). Owners and admins.
class SdScheduleCubit extends Cubit<SdScheduleState> {
  SdScheduleCubit(this.hub, this.cameraId) : super(const SdScheduleState());

  final HubRepository hub;
  final String cameraId;

  bool get canEdit => hub.role.manages;

  Future<void> load() async {
    if (state.saving) return;
    emit(state._with(loading: true));
    final read = await hub.sdSchedule(cameraId);
    if (isClosed) return;
    emit(
      SdScheduleState(
        loading: false,
        schedule: read.valueOrNull,
        edits: state.edits,
        failure: read.failureOrNull,
        effectId: state.effectId,
      ),
    );
  }

  /// A week from the editor. Back to what the camera has, it's no edit.
  void setWeek(AlarmWeek week) {
    final s = state.schedule;
    if (s == null || state.busy || !canEdit) return;
    final same = s.weekOf(week.trigger)?.hours == week.hours;
    emit(
      state._with(
        edits: [
          for (final w in state.edits)
            if (w.trigger != week.trigger) w,
          if (!same) week,
        ],
      ),
    );
  }

  void discard() => emit(state._with(edits: const []));

  Future<void> save() async {
    final s = state.schedule;
    if (s == null || !state.dirty || state.busy || !canEdit) return;
    final edits = state.edits;
    emit(state._with(saving: true, clearFailure: true));
    final written = await hub.setSdSchedule(
      cameraId,
      SdSchedulePatch(revision: s.revision, schedule: edits),
    );
    if (isClosed) return;
    if (written.valueOrNull case final next?) {
      emit(
        SdScheduleState(
          loading: false,
          schedule: next,
          effect: SdScheduleEffect.saved,
          effectId: state.effectId + 1,
        ),
      );
      return;
    }
    // It may have landed: read what the camera has now, never write again.
    final failure = written.failureOrNull!;
    final fresh = await hub.sdSchedule(cameraId);
    if (isClosed) return;
    final now = fresh.valueOrNull ?? s;
    emit(
      SdScheduleState(
        loading: false,
        schedule: now,
        edits: [
          for (final w in edits)
            if (now.weekOf(w.trigger)?.hours != w.hours) w,
        ],
        failure: failure,
        effect: failure.code == 'setting_changed'
            ? SdScheduleEffect.changed
            : SdScheduleEffect.failed,
        effectId: state.effectId + 1,
      ),
    );
  }
}

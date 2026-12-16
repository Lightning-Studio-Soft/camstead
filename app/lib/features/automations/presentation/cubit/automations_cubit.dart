import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum AutomationsEffect { failed }

class AutomationsState extends Equatable {
  const AutomationsState({
    this.loading = true,
    this.list,
    this.cameras = const [],
    this.timeZone = 'UTC',
    this.pending = const {},
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;
  final AutomationList? list;

  /// For the rules' summaries ("Person · Porch").
  final List<Camera> cameras;

  /// This phone's zone: templates' hours are set in it.
  final String timeZone;

  /// Rules whose switch is being saved.
  final Set<String> pending;
  final AppFailure? failure;
  final AutomationsEffect? effect;
  final int effectId;

  List<Automation> get automations => list?.automations ?? const [];

  AutomationsState copyWith({
    bool? loading,
    AutomationList? list,
    List<Camera>? cameras,
    String? timeZone,
    Set<String>? pending,
    AppFailure? failure,
    bool clearFailure = false,
    AutomationsEffect? effect,
  }) => AutomationsState(
    loading: loading ?? this.loading,
    list: list ?? this.list,
    cameras: cameras ?? this.cameras,
    timeZone: timeZone ?? this.timeZone,
    pending: pending ?? this.pending,
    failure: clearFailure ? null : (failure ?? this.failure),
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    loading,
    list,
    cameras,
    timeZone,
    pending,
    failure,
    effect,
    effectId,
  ];
}

/// Settings → Automations (ADR 0038): the hub's rules, each with its switch
/// (saved at once; a refused one comes back as it was) and its last run.
class AutomationsCubit extends Cubit<AutomationsState> {
  AutomationsCubit(HubRepository hub, {required LocalTimeZone timeZone})
    : _hub = hub,
      _timeZone = timeZone,
      super(const AutomationsState());

  final HubRepository _hub;
  final LocalTimeZone _timeZone;

  Future<void> load() async {
    final (list, cameras, zone) = (
      await _hub.automations(),
      await _hub.cameras(),
      await _timeZone.name(),
    );
    if (isClosed) return;
    emit(
      list.when(
        ok: (v) => state.copyWith(
          loading: false,
          list: v,
          cameras: cameras.valueOrNull ?? state.cameras,
          timeZone: zone,
          clearFailure: true,
        ),
        err: (f) => state.copyWith(loading: false, failure: f, timeZone: zone),
      ),
    );
  }

  /// A rule the editor saved or deleted: read the list again.
  Future<void> reload() => load();

  Future<void> setEnabled(String id, {required bool enabled}) async {
    final list = state.list;
    if (list == null || state.pending.contains(id)) return;
    final before = list.automations.where((a) => a.id == id).firstOrNull;
    if (before == null || before.enabled == enabled) return;
    emit(
      state.copyWith(
        list: _replace(list, before.copyWith(enabled: enabled)),
        pending: {...state.pending, id},
      ),
    );
    final r = await _hub.setAutomationEnabled(id, enabled: enabled);
    if (isClosed) return;
    final current = state.list ?? list;
    final pending = {...state.pending}..remove(id);
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(list: _replace(current, value), pending: pending));
      case Err(:final failure):
        emit(
          state.copyWith(
            list: _replace(current, before),
            pending: pending,
            failure: failure,
            effect: AutomationsEffect.failed,
          ),
        );
    }
  }

  static AutomationList _replace(AutomationList list, Automation a) =>
      list.copyWith(
        automations: [
          for (final x in list.automations)
            if (x.id == a.id) a else x,
        ],
      );
}

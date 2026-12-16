import 'package:camstead/core/api/dto/camera_rules_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum CameraRulesEffect { switched, failed }

class CameraRulesState extends Equatable {
  const CameraRulesState({
    this.loading = true,
    this.rules,
    this.pending = const {},
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;

  /// As the camera last answered; null until read (or when reading failed).
  final CameraRules? rules;

  /// Rules whose switch is on its way to the camera.
  final Set<int> pending;
  final AppFailure? failure;
  final CameraRulesEffect? effect;
  final int effectId;

  CameraRulesState copyWith({
    bool? loading,
    CameraRules? rules,
    bool clearRules = false,
    Set<int>? pending,
    AppFailure? failure,
    bool clearFailure = false,
    CameraRulesEffect? effect,
  }) => CameraRulesState(
    loading: loading ?? this.loading,
    rules: clearRules ? null : rules ?? this.rules,
    pending: pending ?? this.pending,
    failure: clearFailure ? null : failure ?? this.failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    loading,
    rules,
    pending,
    failure,
    effect,
    effectId,
  ];
}

/// Camera settings → Camera's own rules (ADR 0042): the rules the camera
/// keeps itself, read fresh from it, each with its switch. A switch shows
/// as pending until the camera answers; a failed one reloads to learn what
/// the camera has, and is never sent again by itself. Owners switch,
/// admins only read.
class CameraRulesCubit extends Cubit<CameraRulesState> {
  CameraRulesCubit(HubRepository hub, this.cameraId)
    : _hub = hub,
      super(const CameraRulesState());

  final HubRepository _hub;
  final String cameraId;

  /// Only the owner switches them (the hub agrees).
  bool get canSwitch => _hub.role == HubRole.owner;

  Future<void> load() async {
    emit(state.copyWith(loading: true));
    final r = await _hub.cameraRules(cameraId);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(loading: false, rules: value, clearFailure: true));
      case Err(:final failure):
        emit(
          state.copyWith(loading: false, clearRules: true, failure: failure),
        );
    }
  }

  Future<void> setEnabled(int ruleId, {required bool enabled}) async {
    if (!canSwitch || state.pending.contains(ruleId)) return;
    final rule = state.rules?.rules.where((x) => x.id == ruleId).firstOrNull;
    if (rule == null || rule.enabled == enabled) return;
    emit(state.copyWith(pending: {...state.pending, ruleId}));
    final r = await _hub.setCameraRule(cameraId, ruleId, enabled: enabled);
    if (isClosed) return;
    final pending = {...state.pending}..remove(ruleId);
    switch (r) {
      case Ok(:final value):
        emit(
          state.copyWith(
            rules: value,
            pending: pending,
            effect: CameraRulesEffect.switched,
          ),
        );
      case Err(:final failure):
        emit(
          state.copyWith(
            pending: pending,
            failure: failure,
            effect: CameraRulesEffect.failed,
          ),
        );
        // It may have reached the camera: read what it has.
        await load();
    }
  }
}

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum AwayAccessEffect { saved, failed }

class AwayAccessState extends Equatable {
  const AwayAccessState({
    this.loading = true,
    this.settings,
    this.mode = CloudMode.camstead,
    this.url = '',
    this.saving = false,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;

  /// What the hub has now.
  final CloudSettings? settings;

  /// The choice on screen: what the hub has once chosen, Camstead cloud on a
  /// fresh hub (ADR 0014).
  final CloudMode mode;

  /// The owner's own helper, for [CloudMode.custom].
  final String url;
  final bool saving;
  final AppFailure? failure;
  final AwayAccessEffect? effect;
  final int effectId;

  bool get locked => settings?.locked ?? false;

  /// A choice that can be saved: a helper address for "your own helper".
  bool get canSave =>
      !loading &&
      !saving &&
      !locked &&
      (mode != CloudMode.custom || url.trim().isNotEmpty);

  AwayAccessState copyWith({
    bool? loading,
    CloudSettings? settings,
    CloudMode? mode,
    String? url,
    bool? saving,
    AppFailure? failure,
    AwayAccessEffect? effect,
  }) => AwayAccessState(
    loading: loading ?? this.loading,
    settings: settings ?? this.settings,
    mode: mode ?? this.mode,
    url: url ?? this.url,
    saving: saving ?? this.saving,
    failure: failure ?? this.failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    loading,
    settings,
    mode,
    url,
    saving,
    failure,
    effect,
    effectId,
  ];
}

/// "Away from home": Camstead cloud, home only, or the owner's own helper.
/// Shown once after pairing a hub as its owner, and in Settings → Hub.
class AwayAccessCubit extends Cubit<AwayAccessState> {
  AwayAccessCubit(this._hub) : super(const AwayAccessState());

  final HubRepository _hub;

  Future<void> load() async {
    final r = await _hub.cloudSettings();
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(
          state.copyWith(
            loading: false,
            settings: value,
            mode: value.chosen || value.locked
                ? value.mode
                : CloudMode.camstead,
            url: value.mode == CloudMode.custom ? value.url : '',
          ),
        );
      case Err(:final failure):
        emit(state.copyWith(loading: false, failure: failure));
    }
  }

  void choose(CloudMode mode) {
    if (state.locked) return;
    emit(state.copyWith(mode: mode));
  }

  void setUrl(String url) {
    if (state.locked) return;
    emit(state.copyWith(url: url.trim(), mode: CloudMode.custom));
  }

  /// Saves the choice; true when the hub took it.
  Future<bool> save() async {
    if (!state.canSave) return false;
    emit(state.copyWith(saving: true));
    final r = await _hub.setCloud(
      CloudRequest(
        mode: state.mode,
        url: state.mode == CloudMode.custom ? state.url : null,
      ),
    );
    if (isClosed) return r.isOk;
    switch (r) {
      case Ok(:final value):
        emit(
          state.copyWith(
            saving: false,
            settings: value,
            effect: AwayAccessEffect.saved,
          ),
        );
        return true;
      case Err(:final failure):
        emit(
          state.copyWith(
            saving: false,
            failure: failure,
            effect: AwayAccessEffect.failed,
          ),
        );
        return false;
    }
  }
}

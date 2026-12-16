import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum CloudAlertsEffect { on, failed }

/// What the row says under "Away alerts".
enum CloudAlertsSummary { off, armed, home, noPhone, failed, unsupported }

class CloudAlertsState extends Equatable {
  const CloudAlertsState({
    this.alerts,
    this.busy = false,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final CloudAlerts? alerts;
  final bool busy;
  final AppFailure? failure;
  final CloudAlertsEffect? effect;
  final int effectId;

  bool get enabled => alerts?.enabled ?? false;

  /// The most useful thing to say about every camera at once: a problem
  /// first, then whether they're quiet at home.
  CloudAlertsSummary get summary {
    final a = alerts;
    if (a == null || !a.enabled) return CloudAlertsSummary.off;
    final states = {for (final c in a.cameras) c.state};
    if (states.contains(CloudAlertState.noPhone)) {
      return CloudAlertsSummary.noPhone;
    }
    if (states.contains(CloudAlertState.failed)) {
      return CloudAlertsSummary.failed;
    }
    if (states.isEmpty ||
        states.every((s) => s == CloudAlertState.unsupported)) {
      return CloudAlertsSummary.unsupported;
    }
    if (states.contains(CloudAlertState.home)) return CloudAlertsSummary.home;
    return CloudAlertsSummary.armed;
  }

  CloudAlertsState copyWith({
    CloudAlerts? alerts,
    bool? busy,
    AppFailure? failure,
    CloudAlertsEffect? effect,
  }) => CloudAlertsState(
    alerts: alerts ?? this.alerts,
    busy: busy ?? this.busy,
    failure: failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [alerts, busy, failure, effect, effectId];
}

/// Settings → Hub on the hub inside the app ("Phone only"): "Away alerts"
/// (ADR 0018). The hub runs only while the app does, so each camera posts
/// its own alerts to Camstead cloud, which pushes them to this phone.
class CloudAlertsCubit extends Cubit<CloudAlertsState> {
  CloudAlertsCubit(this._hub) : super(const CloudAlertsState());

  final HubRepository _hub;

  Future<void> load() async {
    final r = await _hub.cloudAlerts();
    if (isClosed) return;
    if (r case Ok(:final value)) emit(state.copyWith(alerts: value));
  }

  Future<void> setEnabled({required bool enabled}) async {
    if (state.busy) return;
    emit(state.copyWith(busy: true));
    final r = await _hub.setCloudAlerts(enabled: enabled);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(
          state.copyWith(
            alerts: value,
            busy: false,
            effect: enabled ? CloudAlertsEffect.on : null,
          ),
        );
      case Err(:final failure):
        emit(
          state.copyWith(
            busy: false,
            failure: failure,
            effect: CloudAlertsEffect.failed,
          ),
        );
    }
  }
}

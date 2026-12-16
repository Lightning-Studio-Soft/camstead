import 'dart:async';

import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Where the alerts sheet is.
enum AlertsStage {
  /// Reading the phone's permission.
  loading,

  /// Says why, before the system asks ("Know when someone comes").
  explain,

  /// The system's prompt is up, then Away is switched on.
  asking,

  /// The phone refused: only its settings can turn alerts on now.
  blocked,

  /// Allowed, and something can alert in the home's mode: "Send test", or "One more step" while the hub
  /// has no cloud ([AlertsSetupState.noCloud]).
  on,
}

enum AlertsEffect { testSent, testNotSent, failed }

class AlertsSetupState extends Equatable {
  const AlertsSetupState({
    this.stage = AlertsStage.loading,
    this.sending = false,
    this.noCloud = false,
    this.turnsAway = false,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final AlertsStage stage;
  final bool sending;

  /// The hub has no cloud (Away from home not chosen): no alert can reach a
  /// phone until it has, so the sheet offers that instead of a test.
  final bool noCloud;

  /// "Turn on" also sets the home to Away: it's at Home, where no camera
  /// alerts this phone.
  final bool turnsAway;
  final AppFailure? failure;
  final AlertsEffect? effect;
  final int effectId;

  AlertsSetupState copyWith({
    AlertsStage? stage,
    bool? sending,
    bool? noCloud,
    bool? turnsAway,
    AppFailure? failure,
  }) => AlertsSetupState(
    stage: stage ?? this.stage,
    sending: sending ?? this.sending,
    noCloud: noCloud ?? this.noCloud,
    turnsAway: turnsAway ?? this.turnsAway,
    failure: failure ?? this.failure,
    effectId: effectId,
  );

  AlertsSetupState withEffect(AlertsEffect e, {AppFailure? failure}) =>
      AlertsSetupState(
        stage: stage,
        noCloud: noCloud,
        turnsAway: turnsAway,
        failure: failure ?? this.failure,
        effect: e,
        effectId: effectId + 1,
      );

  @override
  List<Object?> get props => [
    stage,
    sending,
    noCloud,
    turnsAway,
    failure,
    effect,
    effectId,
  ];
}

/// The setup guide's "Turn on alerts" (2026-12-04): explain first,
/// then the system's prompt, then Away if the home is at Home and nothing
/// alerts there, then a test alert so the person sees one arrive. Settings → Alerts opens the
/// same sheet.
class AlertsSetupCubit extends Cubit<AlertsSetupState> {
  /// Sends a test alert once on (phones). A computer's alerts come over
  /// its open connection, not push: nothing to test there.
  final bool tests;

  /// Checks the hub has a cloud: phones with a hub at home (not the demo,
  /// not the hub inside this app, whose alerts go another way: ADR 0018).
  final bool checksCloud;

  AlertsSetupCubit({
    required HubRepository hub,
    required AlertPermission permission,
    this.retryAfter = const Duration(seconds: 3),
    this.tests = true,
    this.checksCloud = false,
  }) : _hub = hub,
       _permission = permission,
       super(const AlertsSetupState());

  final HubRepository _hub;
  final AlertPermission _permission;

  /// The phone registers its push address with the hub just after alerts
  /// are allowed: a test with none yet is tried once more after this.
  final Duration retryAfter;

  HubMode? _mode;

  /// A camera alerts this phone with the home at Home (a doorbell's rings).
  bool _alertsAtHome = false;

  bool get _controls => _hub.role.controls;

  /// Nothing can alert until the home is in Away.
  bool get _needsAway => _controls && _mode != HubMode.away && !_alertsAtHome;

  Future<bool> _readAlertsAtHome() async {
    final settings = (await _hub.notificationSettings()).valueOrNull;
    // An older hub has no choice a mode: Away, as before.
    if (settings == null || !settings.perMode) return false;
    final cameras = (await _hub.cameras()).valueOrNull ?? const [];
    return cameras.any(
      (c) => settings.alertsFor(c).on(HubMode.home).isNotEmpty,
    );
  }

  /// Only the owner and admins choose Away from home.
  bool get manages => _hub.role.manages;

  /// True when the hub says it has no cloud; a failed read says nothing.
  Future<bool> _noCloud() async {
    if (!checksCloud) return false;
    final info = (await _hub.hub()).valueOrNull;
    return info != null && info.helperUrl == null;
  }

  Future<void> load({HubMode? mode}) async {
    _mode = mode;
    if (_controls && _mode == null) {
      _mode = (await _hub.mode()).valueOrNull?.mode;
      if (isClosed) return;
    }
    if (_controls && _mode != HubMode.away) {
      _alertsAtHome = await _readAlertsAtHome();
    }
    final access = await _permission.status();
    final noCloud = await _noCloud();
    if (isClosed) return;
    emit(
      state.copyWith(
        stage: _stageFor(access),
        noCloud: noCloud,
        turnsAway: _needsAway,
      ),
    );
  }

  AlertsStage _stageFor(AlertAccess access) =>
      access != AlertAccess.off && !_needsAway
      ? AlertsStage.on
      : AlertsStage.explain;

  /// "Turn on": the system's prompt, then Away where it takes it, then a
  /// test alert.
  Future<void> turnOn() async {
    emit(state.copyWith(stage: AlertsStage.asking));
    var access = await _permission.status();
    if (access == AlertAccess.off) access = await _permission.request();
    if (isClosed) return;
    if (access == AlertAccess.off) {
      emit(state.copyWith(stage: AlertsStage.blocked));
      return;
    }
    if (_needsAway) {
      final r = await _hub.setMode(HubMode.away);
      if (isClosed) return;
      if (r case Err(:final failure)) {
        emit(
          state
              .copyWith(stage: AlertsStage.explain)
              .withEffect(AlertsEffect.failed, failure: failure),
        );
        return;
      }
      _mode = HubMode.away;
    }
    emit(state.copyWith(stage: AlertsStage.on));
    if (tests && !state.noCloud) await sendTest();
  }

  /// Back from the system's settings: allowed now?
  Future<void> recheck() async {
    final access = await _permission.status();
    if (isClosed) return;
    if (access != AlertAccess.off && state.stage == AlertsStage.blocked) {
      await turnOn();
    }
  }

  Future<void> openSettings() => _permission.openSettings();

  Future<void> sendTest() async {
    if (state.sending) return;
    emit(state.copyWith(sending: true));
    var r = await _hub.sendTestAlert();
    if (r case Ok(value: 0)) {
      await Future<void>.delayed(retryAfter);
      if (isClosed) return;
      r = await _hub.sendTestAlert();
    }
    if (isClosed) return;
    // None took it: the cloud may have been turned off since the sheet
    // opened.
    final noCloud = r.valueOrNull == 0 && await _noCloud();
    if (isClosed) return;
    final done = state.copyWith(sending: false, noCloud: noCloud);
    if (noCloud) {
      emit(done);
      return;
    }
    emit(switch (r) {
      Ok(value: > 0) => done.withEffect(AlertsEffect.testSent),
      Ok() => done.withEffect(AlertsEffect.testNotSent),
      Err(:final failure) => done.withEffect(
        AlertsEffect.failed,
        failure: failure,
      ),
    });
  }
}

import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/wifi_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// What a write ended with, shown once (`effect` + `effectId`).
enum CameraWifiEffect { failed, changed }

class CameraWifiState extends Equatable {
  const CameraWifiState({
    this.loading = true,
    this.wifi,
    this.failure,
    this.networks,
    this.scanning = false,
    this.scanFailure,
    this.trying,
    this.locating = false,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;

  /// As the hub last answered; null until read (or when reading failed).
  final CameraWifi? wifi;
  final AppFailure? failure;

  /// What the camera saw at the last scan.
  final List<WifiNetwork>? networks;
  final bool scanning;
  final AppFailure? scanFailure;

  /// The network a switch is on its way to (the camera's own test can
  /// take a minute). Never its password.
  final String? trying;

  /// The hub is asked to look for a lost camera.
  final bool locating;
  final CameraWifiEffect? effect;
  final int effectId;

  /// The camera has nothing of the kind here.
  bool get unsupported =>
      wifi == null && failure?.kind == FailureKind.unsupported;

  /// A switch is going: nothing else may start.
  bool get busy =>
      trying != null || locating || (wifi?.change?.state.going ?? false);

  CameraWifiState copyWith({
    bool? loading,
    CameraWifi? wifi,
    AppFailure? failure,
    bool clearFailure = false,
    List<WifiNetwork>? networks,
    bool? scanning,
    AppFailure? scanFailure,
    bool clearScanFailure = false,
    String? trying,
    bool clearTrying = false,
    bool? locating,
    CameraWifiEffect? effect,
  }) => CameraWifiState(
    loading: loading ?? this.loading,
    wifi: wifi ?? this.wifi,
    failure: clearFailure ? null : failure ?? this.failure,
    networks: networks ?? this.networks,
    scanning: scanning ?? this.scanning,
    scanFailure: clearScanFailure ? null : scanFailure ?? this.scanFailure,
    trying: clearTrying ? null : trying ?? this.trying,
    locating: locating ?? this.locating,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    loading,
    wifi,
    failure,
    networks,
    scanning,
    scanFailure,
    trying,
    locating,
    effect,
    effectId,
  ];
}

/// Camera settings → Network → Wi-Fi (ADR 0045): the network the camera
/// is on and its signal, the networks it sees, and a switch. A switch shows
/// as trying until the hub answers, then the page reads again every
/// [pollEvery] while the hub looks for the camera on its new network. A
/// failed one reloads and is never sent again by itself. The password goes
/// straight to the hub: it's never kept here. Owners switch, admins read.
class CameraWifiCubit extends Cubit<CameraWifiState> {
  CameraWifiCubit(
    this.hub,
    this.cameraId, {
    this.pollEvery = const Duration(seconds: 2),
  }) : super(const CameraWifiState());

  final HubRepository hub;
  final String cameraId;

  /// How often the page reads again while a switch is going (null: never,
  /// for tests that step it by hand).
  final Duration? pollEvery;

  Timer? _poll;

  /// Reads after a Find, while the camera is still lost.
  int _findReads = 0;

  /// Only the owner switches it (the hub agrees).
  bool get canEdit => hub.role == HubRole.owner;

  Future<void> load() async {
    final r = await hub.cameraWifi(cameraId);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(loading: false, wifi: value, clearFailure: true));
        _schedule(value);
      case Err(:final failure):
        emit(state.copyWith(loading: false, failure: failure));
        // A read between networks may fail: keep looking while it's going.
        if (state.wifi case final w?) _schedule(w);
    }
  }

  void _schedule(CameraWifi w) {
    _poll?.cancel();
    final every = pollEvery;
    final state = w.change?.state;
    final finding = state == WifiChangeState.lost && _findReads > 0;
    if (finding) _findReads--;
    if (every == null || !(state?.going ?? false) && !finding) return;
    _poll = Timer(every, () => unawaited(load()));
  }

  Future<void> scan() async {
    if (state.scanning || !(state.wifi?.canScan ?? false)) return;
    emit(state.copyWith(scanning: true, clearScanFailure: true));
    final r = await hub.cameraWifiNetworks(cameraId);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(scanning: false, networks: value.networks));
      case Err(:final failure):
        emit(state.copyWith(scanning: false, scanFailure: failure));
    }
  }

  /// Switches the camera to [ssid]. Returns whether the hub took it.
  Future<bool> change(String ssid, String password) async {
    final w = state.wifi;
    if (!canEdit || w == null || state.busy || state.loading) return false;
    if (WifiChange.problem(ssid, password) != null) return false;
    emit(state.copyWith(trying: ssid));
    final r = await hub.changeCameraWifi(
      cameraId,
      WifiChange(revision: w.revision, ssid: ssid, password: password),
    );
    if (isClosed) return false;
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(clearTrying: true, wifi: value));
        _schedule(value);
        return true;
      case Err(:final failure):
        emit(
          state.copyWith(
            clearTrying: true,
            failure: failure,
            effect: failure.code == 'setting_changed'
                ? CameraWifiEffect.changed
                : CameraWifiEffect.failed,
          ),
        );
        // It may have reached the camera: read what it has.
        await load();
        return false;
    }
  }

  /// The hub looks for a lost camera now; the page reads again a while.
  Future<void> locate() async {
    if (state.locating) return;
    emit(state.copyWith(locating: true));
    final r = await hub.locateCamera(cameraId);
    if (isClosed) return;
    if (r case Err(:final failure)) {
      emit(
        state.copyWith(
          locating: false,
          failure: failure,
          effect: CameraWifiEffect.failed,
        ),
      );
      return;
    }
    emit(state.copyWith(locating: false));
    _findReads = 30;
    await load();
  }

  @override
  Future<void> close() {
    _poll?.cancel();
    return super.close();
  }
}

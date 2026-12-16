import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/features/cameras/domain/camera_wifi_setup.dart';
import 'package:camstead/features/cameras/domain/phone_wifi.dart';
import 'package:camstead/features/cameras/provisioning/reolink_ble.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Scan the sticker, take the Wi-Fi, hand it over Bluetooth (ADR 0031) or
/// show a QR code to the lens (ADR 0030), then wait for the camera on the
/// network and add it.

enum NewCameraStep { sticker, wifi, provisioning, code, joining }

/// Reading the phone's own Wi-Fi name for the Wi-Fi step.
enum WifiCheck { idle, checking, found, denied, blocked, unknown }

/// Waiting for the camera on the network: finding it, then adding it.
enum JoinStage { looking, adding }

/// Why it stopped waiting.
enum JoinProblem {
  /// No new camera showed up in time.
  notFound,

  /// The hub (this phone's, in Phone only) didn't answer.
  hubUnreachable,
}

/// How New camera ended, for Add camera.
sealed class NewCameraResult {
  const NewCameraResult();
}

/// It joined and was added with its factory login.
class NewCameraAdded extends NewCameraResult {
  const NewCameraAdded(this.camera);
  final Camera camera;
}

/// It's on the network at [host] but needs a login or a choice of
/// channels: Add camera takes it from there.
class NewCameraFound extends NewCameraResult {
  const NewCameraFound(this.host);
  final String host;
}

class NewCameraState extends Equatable {
  const NewCameraState({
    this.step = NewCameraStep.sticker,
    this.uid,
    this.code,
    this.ssid = '',
    this.qr,
    this.problem,
    this.bleStage,
    this.bleOutcome,
    this.bleBusy = false,
    this.detectedSsid,
    this.wifiCheck = WifiCheck.idle,
    this.typingSsid = false,
    this.joinStage = JoinStage.looking,
    this.joinProblem,
    this.added,
    this.foundHost,
  });

  final NewCameraStep step;

  /// The full UID a sticker scan returned, if any (Bluetooth needs it).
  final String? uid;

  /// The sticker's 4-character camera code (for the QR fallback).
  final String? code;
  final String ssid;
  final WifiQr? qr;
  final WifiQrProblem? problem;

  /// Bluetooth progress and result, on the provisioning step.
  final BleStage? bleStage;
  final BleOutcome? bleOutcome;
  final bool bleBusy;

  /// The network this phone is on, read on the Wi-Fi step (never the
  /// password: no app can read that).
  final String? detectedSsid;
  final WifiCheck wifiCheck;

  /// The owner chose to type the network instead.
  final bool typingSsid;

  /// Waiting for it on the network (the joining step).
  final JoinStage joinStage;
  final JoinProblem? joinProblem;

  /// Added: the screen hands it to Add camera.
  final Camera? added;

  /// Found, but it needs a login or a choice: Add camera goes on.
  final String? foundHost;

  /// Bluetooth can be tried: a full UID was scanned and the build has a
  /// provisioner.
  bool get canBluetooth => uid != null;

  /// The Wi-Fi step shows the phone's network rather than a name field.
  bool get usesDetectedSsid =>
      wifiCheck == WifiCheck.found && detectedSsid != null && !typingSsid;

  NewCameraState copyWith({
    NewCameraStep? step,
    String? uid,
    String? code,
    String? ssid,
    WifiQr? qr,
    WifiQrProblem? problem,
    BleStage? bleStage,
    BleOutcome? bleOutcome,
    bool? bleBusy,
    String? detectedSsid,
    WifiCheck? wifiCheck,
    bool? typingSsid,
    JoinStage? joinStage,
    JoinProblem? joinProblem,
    Camera? added,
    String? foundHost,
    bool clearProblem = false,
    bool clearQr = false,
    bool clearBle = false,
    bool clearOutcome = false,
    bool clearJoinProblem = false,
  }) => NewCameraState(
    step: step ?? this.step,
    uid: uid ?? this.uid,
    code: code ?? this.code,
    ssid: ssid ?? this.ssid,
    qr: clearQr ? null : (qr ?? this.qr),
    problem: clearProblem ? null : (problem ?? this.problem),
    bleStage: clearBle ? null : (bleStage ?? this.bleStage),
    bleOutcome: clearBle || clearOutcome
        ? null
        : (bleOutcome ?? this.bleOutcome),
    bleBusy: bleBusy ?? this.bleBusy,
    detectedSsid: detectedSsid ?? this.detectedSsid,
    wifiCheck: wifiCheck ?? this.wifiCheck,
    typingSsid: typingSsid ?? this.typingSsid,
    joinStage: joinStage ?? this.joinStage,
    joinProblem: clearJoinProblem ? null : (joinProblem ?? this.joinProblem),
    added: added ?? this.added,
    foundHost: foundHost ?? this.foundHost,
  );

  @override
  List<Object?> get props => [
    step,
    uid,
    code,
    ssid,
    qr,
    problem,
    bleStage,
    bleOutcome,
    bleBusy,
    detectedSsid,
    wifiCheck,
    typingSsid,
    joinStage,
    joinProblem,
    added,
    foundHost,
  ];
}

/// A camera that isn't on the Wi-Fi yet. The Wi-Fi password lives only in
/// this cubit's transient field and in the code it hands the camera; it's
/// never logged or saved.
class NewCameraCubit extends Cubit<NewCameraState> {
  NewCameraCubit({
    required CameraWifiSetup setup,
    CameraBleSetup? ble,
    PhoneWifi? phoneWifi,
    HubRepository? hub,
    this.pollEvery = const Duration(seconds: 4),
    this.joinTries = 36,
  }) : _setup = setup,
       _ble = ble,
       _phoneWifi = phoneWifi,
       _hub = hub,
       super(const NewCameraState());

  final CameraWifiSetup _setup;
  final CameraBleSetup? _ble;
  final PhoneWifi? _phoneWifi;

  /// The hub that adds it (this phone's own, in Phone only).
  final HubRepository? _hub;

  /// How often to look for it on the network, and how many times (about
  /// two and a half minutes: a fresh camera can take a while to join).
  final Duration pollEvery;
  final int joinTries;

  /// Bumped to drop a search that's no longer wanted (back, look again).
  var _joinRun = 0;

  /// Kept for a Bluetooth retry; cleared when the flow leaves.
  ({String ssid, String password, String country})? _wifi;

  /// What a scan of the sticker returned, or its last 4 typed by hand. Then
  /// the Wi-Fi step reads the phone's own network.
  void useSticker(String scannedOrTyped) {
    if (state.step != NewCameraStep.sticker) return;
    try {
      // The hub library checks the code (a placeholder network, no QR kept).
      final qr = _setup.reolink(ssid: 'x', password: '', code: scannedOrTyped);
      final trimmed = scannedOrTyped.trim().toUpperCase();
      // A full UID (not just the 4 typed), with a provisioner, lets us find
      // the camera over Bluetooth.
      final uid = _ble != null && RegExp(r'^[A-Z0-9]{8,32}$').hasMatch(trimmed)
          ? trimmed
          : null;
      emit(
        state.copyWith(
          step: NewCameraStep.wifi,
          uid: uid,
          code: qr.code,
          clearProblem: true,
        ),
      );
      unawaited(detectWifi());
    } on WifiQrException catch (e) {
      emit(state.copyWith(problem: e.problem));
    }
  }

  /// Fill the network in from the phone's Wi-Fi (asks for location the
  /// first time). Without it, the name field shows.
  Future<void> detectWifi() async {
    final phone = _phoneWifi;
    if (phone == null || state.wifiCheck == WifiCheck.checking) return;
    emit(state.copyWith(wifiCheck: WifiCheck.checking));
    final reading = await phone.current();
    // Back to the sticker meanwhile: this answer is for a flow that's gone.
    if (isClosed || state.step != NewCameraStep.wifi) return;
    final ssid = reading.ssid;
    emit(
      ssid != null
          ? state.copyWith(
              wifiCheck: WifiCheck.found,
              detectedSsid: ssid,
              typingSsid: false,
            )
          : state.copyWith(
              wifiCheck: switch (reading.problem!) {
                PhoneWifiProblem.denied => WifiCheck.denied,
                PhoneWifiProblem.blocked => WifiCheck.blocked,
                PhoneWifiProblem.unknown ||
                PhoneWifiProblem.unavailable => WifiCheck.unknown,
              },
            ),
    );
  }

  /// Type the network instead of the phone's.
  void typeSsid() => emit(state.copyWith(typingSsid: true));

  /// Location is off for the app: open its Settings page. Back from there,
  /// "Detect" asks again.
  Future<void> openWifiSettings() async {
    await _phoneWifi?.openSettings();
    if (!isClosed && state.wifiCheck == WifiCheck.blocked) {
      emit(state.copyWith(wifiCheck: WifiCheck.denied));
    }
  }

  /// From the Wi-Fi step: set the camera up. Bluetooth when it's available
  /// (a full UID and a provisioner), otherwise straight to the QR code.
  Future<void> submit({
    required String ssid,
    required String password,
    required String country,
  }) async {
    if (!state.canBluetooth || _ble == null) {
      makeCode(ssid: ssid, password: password);
      return;
    }
    _wifi = (ssid: ssid, password: password, country: country);
    // Build the QR too, so "Show a QR code instead" works without retyping;
    // ignore if this network can't be a QR (BLE is more permissive).
    WifiQr? qr;
    try {
      qr = _setup.reolink(ssid: ssid, password: password, code: state.code!);
    } on WifiQrException {
      qr = null;
    }
    emit(
      state.copyWith(
        step: NewCameraStep.provisioning,
        ssid: ssid,
        qr: qr,
        bleBusy: true,
        bleStage: BleStage.scanning,
        clearProblem: true,
      ),
    );
    await _runBluetooth();
  }

  /// Try Bluetooth again after it didn't find or reach the camera.
  Future<void> retryBluetooth() async {
    if (state.bleBusy || _wifi == null) return;
    emit(
      state.copyWith(
        bleBusy: true,
        bleStage: BleStage.scanning,
        clearOutcome: true,
      ),
    );
    await _runBluetooth();
  }

  Future<void> _runBluetooth() async {
    final ble = _ble!;
    final wifi = _wifi!;
    final outcome = await ble.run(
      uid: state.uid!,
      ssid: wifi.ssid,
      password: wifi.password,
      country: wifi.country,
      onStage: (s) {
        if (!isClosed) emit(state.copyWith(bleStage: s));
      },
    );
    if (isClosed) return;
    emit(state.copyWith(bleBusy: false, bleOutcome: outcome));
    // It's on the Wi-Fi, or may be (it hung up first): find it there.
    if (outcome == BleOutcome.joined || outcome == BleOutcome.noAnswer) {
      await _join();
    }
  }

  /// The QR for this network (the fallback, or the only path without a UID).
  void makeCode({required String ssid, required String password}) {
    final code = state.code;
    if (code == null) return;
    try {
      final qr = _setup.reolink(ssid: ssid, password: password, code: code);
      emit(
        state.copyWith(
          step: NewCameraStep.code,
          ssid: ssid,
          qr: qr,
          clearProblem: true,
        ),
      );
    } on WifiQrException catch (e) {
      emit(state.copyWith(ssid: ssid, problem: e.problem));
    }
  }

  /// Show the QR code instead of Bluetooth (same Wi-Fi, no retyping).
  void showQrInstead() {
    final wifi = _wifi;
    if (wifi == null) return;
    makeCode(ssid: wifi.ssid, password: wifi.password);
  }

  /// After the QR code ("Find it"): look for the camera on the network.
  Future<void> findCamera() => _join();

  /// It didn't show up: look again.
  Future<void> lookAgain() => _join();

  /// Waits for the camera on the home network and adds it with its factory
  /// login (admin, no password): a camera that takes it was just reset, so
  /// it's the new one. Each Reolink not on the hub yet is tried once.
  Future<void> _join() async {
    final hub = _hub;
    final run = ++_joinRun;
    emit(
      state.copyWith(
        step: NewCameraStep.joining,
        joinStage: JoinStage.looking,
        clearJoinProblem: true,
      ),
    );
    if (hub == null) {
      emit(state.copyWith(joinProblem: JoinProblem.hubUnreachable));
      return;
    }
    final tried = <String>{};
    var offline = false;
    for (var i = 0; i < joinTries; i++) {
      if (i > 0) await Future<void>.delayed(pollEvery);
      if (isClosed || run != _joinRun) return;
      final found = await hub.discover();
      if (isClosed || run != _joinRun) return;
      offline = found.failureOrNull?.kind == FailureKind.offline;
      for (final d in found.valueOrNull ?? const <DiscoveredDevice>[]) {
        if (d.brand != 'reolink' || d.added || !tried.add(d.host)) continue;
        emit(state.copyWith(joinStage: JoinStage.adding));
        final r = await hub.addCamera(
          AddCameraRequest(
            host: d.host,
            username: 'admin',
            password: '',
            name: d.name,
            brand: d.brand,
          ),
        );
        if (isClosed || run != _joinRun) return;
        switch (r) {
          case Ok(:final value):
            emit(state.copyWith(added: value));
            return;
          case Err(:final failure)
              when failure.code == 'claimed' ||
                  failure.code == 'choose_channel':
            emit(state.copyWith(foundHost: d.host));
            return;
          case Err(:final failure):
            Log.i('new-camera', 'not the new one: ${failure.kind.name}');
            emit(state.copyWith(joinStage: JoinStage.looking));
        }
      }
    }
    if (isClosed || run != _joinRun) return;
    emit(
      state.copyWith(
        joinProblem: offline
            ? JoinProblem.hubUnreachable
            : JoinProblem.notFound,
      ),
    );
  }

  /// One step back (a search in progress stops). The phone's network stays
  /// known going back to Wi-Fi.
  void back() {
    _joinRun++;
    emit(switch (state.step) {
      NewCameraStep.code ||
      NewCameraStep.provisioning ||
      NewCameraStep.joining => state.copyWith(
        step: NewCameraStep.wifi,
        joinStage: JoinStage.looking,
        clearQr: true,
        clearProblem: true,
        clearBle: true,
        clearJoinProblem: true,
      ),
      NewCameraStep.wifi || NewCameraStep.sticker => const NewCameraState(),
    });
  }
}

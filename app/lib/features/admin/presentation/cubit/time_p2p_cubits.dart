import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Camera time from the hub, and the maker's cloud connection offered off
/// with "Secure this camera" (2026-10-17, ADR 0043).

enum HubTimeEffect { saved, failed }

class HubTimeState extends Equatable {
  const HubTimeState({
    this.loading = true,
    this.time,
    this.names = const {},
    this.phoneZone,
    this.busy = false,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;
  final HubTime? time;

  /// Each camera's name, by id.
  final Map<String, String> names;
  final String? phoneZone;

  /// A write is out: controls wait.
  final bool busy;
  final AppFailure? failure;
  final HubTimeEffect? effect;
  final int effectId;

  /// An older hub without it.
  bool get unsupported =>
      time == null && failure?.kind == FailureKind.unsupported;

  @override
  List<Object?> get props => [
    loading,
    time,
    names,
    phoneZone,
    busy,
    failure,
    effect,
    effectId,
  ];
}

/// Settings → Hub → Camera time: the switch, the hub's zone and each
/// camera's last check. Owners change them, admins read. A failed write
/// reloads (it may have been taken) and is never repeated.
class HubTimeCubit extends Cubit<HubTimeState> {
  HubTimeCubit(this.hub, {LocalTimeZone? timeZone})
    : _zone = timeZone ?? const LocalTimeZone(),
      super(const HubTimeState());

  final HubRepository hub;
  final LocalTimeZone _zone;

  bool get canEdit => hub.role == HubRole.owner;

  Future<(Result<HubTime>, Map<String, String>)> _read() async {
    final timeF = hub.hubTime();
    final camerasF = hub.cameras();
    final time = await timeF;
    final cameras = await camerasF;
    return (
      time,
      {for (final c in cameras.valueOrNull ?? const <Camera>[]) c.id: c.name},
    );
  }

  Future<void> load() async {
    if (state.busy) return;
    final zoneF = _zone.name();
    final (time, names) = await _read();
    final zone = await zoneF;
    if (isClosed) return;
    emit(
      HubTimeState(
        loading: false,
        time: time.valueOrNull ?? state.time,
        names: names.isEmpty ? state.names : names,
        phoneZone: zone,
        failure: time.failureOrNull,
        effectId: state.effectId,
      ),
    );
  }

  Future<bool> _write(HubTimePatch patch) async {
    if (state.busy || state.loading || !canEdit) return false;
    emit(
      HubTimeState(
        loading: false,
        time: state.time,
        names: state.names,
        phoneZone: state.phoneZone,
        busy: true,
        effectId: state.effectId,
      ),
    );
    final r = await hub.setHubTime(patch);
    if (isClosed) return false;
    if (r case Ok(:final value)) {
      emit(
        HubTimeState(
          loading: false,
          time: value,
          names: state.names,
          phoneZone: state.phoneZone,
          effect: HubTimeEffect.saved,
          effectId: state.effectId + 1,
        ),
      );
      return true;
    }
    final (fresh, _) = await _read();
    if (isClosed) return false;
    emit(
      HubTimeState(
        loading: false,
        time: fresh.valueOrNull ?? state.time,
        names: state.names,
        phoneZone: state.phoneZone,
        failure: r.failureOrNull,
        effect: HubTimeEffect.failed,
        effectId: state.effectId + 1,
      ),
    );
    return false;
  }

  /// Cameras follow the hub's zone, or keep what they have.
  Future<bool> setSync({required bool on}) {
    if (state.time?.syncCameras == on) return Future.value(false);
    return _write(HubTimePatch(syncCameras: on));
  }

  /// The hub's zone becomes this phone's.
  Future<bool> usePhoneZone() {
    final zone = state.phoneZone;
    if (zone == null || zone.isEmpty || zone == state.time?.timeZone) {
      return Future.value(false);
    }
    return _write(HubTimePatch(timeZone: zone));
  }
}

// ------------------------------------------------- Reolink cloud with Secure

class CloudOfferState extends Equatable {
  const CloudOfferState({
    this.cloudOn,
    this.turnOff = false,
    this.busy = false,
    this.done = false,
    this.failure,
  });

  /// The camera's cloud connection (Reolink's P2P): null until read, or
  /// when it has none.
  final bool? cloudOn;

  /// Secure turns it off too, when the owner ticks it (unticked by
  /// default, the owner 2026-10-18: Reolink's app keeps working away).
  final bool turnOff;
  final bool busy;

  /// Turned off after Secure.
  final bool done;
  final AppFailure? failure;

  /// "Secure this camera" offers it.
  bool get offered => cloudOn ?? false;

  CloudOfferState copyWith({
    bool? cloudOn,
    bool? turnOff,
    bool? busy,
    bool? done,
    AppFailure? failure,
  }) => CloudOfferState(
    cloudOn: cloudOn ?? this.cloudOn,
    turnOff: turnOff ?? this.turnOff,
    busy: busy ?? this.busy,
    done: done ?? this.done,
    failure: failure,
  );

  @override
  List<Object?> get props => [cloudOn, turnOff, busy, done, failure];
}

/// With "Secure this camera", the offer to turn off the camera's cloud
/// connection when it's on. The password goes first; this follows it.
class CloudOfferCubit extends Cubit<CloudOfferState> {
  CloudOfferCubit(this.hub, this.cameraId) : super(const CloudOfferState());

  final HubRepository hub;
  final String cameraId;

  /// Only the owner secures a camera.
  Future<void> load() async {
    if (hub.role != HubRole.owner) return;
    final r = await hub.cameraNetwork(cameraId);
    if (isClosed) return;
    emit(state.copyWith(cloudOn: r.valueOrNull?.p2p));
  }

  void choose({required bool turnOff}) {
    if (state.busy || state.done) return;
    emit(state.copyWith(turnOff: turnOff));
  }

  /// After Secure worked: turns it off when chosen. Reads the network
  /// first (its revision), never repeats a failed write.
  Future<bool> afterSecure() async {
    if (!state.offered || !state.turnOff || state.busy || state.done) {
      return false;
    }
    emit(state.copyWith(busy: true));
    final read = await hub.cameraNetwork(cameraId);
    if (isClosed) return false;
    final n = read.valueOrNull;
    if (n == null || n.p2p != true) {
      emit(
        state.copyWith(
          busy: false,
          cloudOn: n?.p2p,
          done: n?.p2p == false,
          failure: read.failureOrNull,
        ),
      );
      return n?.p2p == false;
    }
    final r = await hub.setCameraNetwork(
      cameraId,
      NetworkPatch(revision: n.revision, p2p: false),
    );
    if (isClosed) return false;
    emit(
      r.isOk
          ? state.copyWith(busy: false, cloudOn: false, done: true)
          : state.copyWith(busy: false, failure: r.failureOrNull),
    );
    return r.isOk;
  }
}

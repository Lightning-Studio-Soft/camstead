import 'dart:typed_data';

import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/admin/presentation/cubit/admin_cubit.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

export 'package:camstead/features/admin/presentation/cubit/admin_cubit.dart';

/// Camera settings → Users: the camera's own users, a new one, new
/// passwords, deletes, and "Secure this camera". The hub's login and the
/// last admin are never offered for deletion.
class CameraUsersCubit extends AdminCubit<CameraUsers> {
  CameraUsersCubit(super.hub, super.cameraId);

  @override
  Future<Result<CameraUsers>> read() => hub.cameraUsers(cameraId);

  Future<bool> add(NewCameraUser user) => write<CameraUsers>(
    () => hub.addCameraUser(cameraId, user),
    done: AdminEffect.userAdded,
    apply: (u) => u,
  );

  Future<bool> setPassword(String name, String password) => write<void>(
    () => hub.setCameraUserPassword(cameraId, name, password),
    done: AdminEffect.passwordSaved,
    apply: (_) => state.value,
  );

  Future<bool> delete(String name) => write<CameraUsers>(
    () => hub.deleteCameraUser(cameraId, name),
    done: AdminEffect.userDeleted,
    apply: (u) => u,
  );

  /// A strong password the hub makes, sets, checks and keeps.
  Future<bool> secure() => write<CameraUsers>(
    () => hub.secureCamera(cameraId),
    done: AdminEffect.secured,
    apply: (u) => u,
  );
}

enum SecureStep { offered, securing, secured, failed }

/// "Secure this camera" right after it was added with its factory login.
class SecureCameraCubit extends Cubit<(SecureStep, AppFailure?)> {
  SecureCameraCubit(this.hub, this.cameraId)
    : super((SecureStep.offered, null));

  final HubRepository hub;
  final String cameraId;

  Future<void> secure() async {
    if (state.$1 == SecureStep.securing || state.$1 == SecureStep.secured) {
      return;
    }
    emit((SecureStep.securing, null));
    final r = await hub.secureCamera(cameraId);
    if (isClosed) return;
    emit(switch (r) {
      Ok() => (SecureStep.secured, null),
      Err(:final failure) => (SecureStep.failed, failure),
    });
  }
}

/// Camera settings → Time: zone, summer time, formats, the clock.
class CameraTimeCubit extends AdminCubit<CameraTime> {
  CameraTimeCubit(super.hub, super.cameraId, {LocalTimeZone? timeZone})
    : _zone = timeZone ?? const LocalTimeZone();

  final LocalTimeZone _zone;
  String? _phoneZone;

  /// The phone's IANA zone (read once).
  String? get phoneZone => _phoneZone;

  @override
  Future<Result<CameraTime>> read() async {
    _phoneZone ??= await _zone.name();
    return await hub.cameraTime(cameraId);
  }

  Future<bool> _set(CameraTimePatch Function(CameraTime t) patch) {
    final t = state.value;
    if (t == null) return Future.value(false);
    return write<CameraTime>(
      () => hub.setCameraTime(cameraId, patch(t)),
      done: AdminEffect.saved,
      apply: (t) => t,
    );
  }

  /// The phone's zone, its summer time included.
  Future<bool> usePhoneZone() async {
    final zone = _phoneZone ?? await _zone.name();
    return await _set((t) => CameraTimePatch(revision: t.revision, zone: zone));
  }

  Future<bool> setOffset(int minutes) => _set(
    (t) => CameraTimePatch(revision: t.revision, utcOffsetMinutes: minutes),
  );

  Future<bool> setSummerTime({required bool on}) {
    final dst = state.value?.dst;
    if (dst == null || dst.enabled == on) return Future.value(false);
    return _set(
      (t) => CameraTimePatch(
        revision: t.revision,
        dst: dst.copyWith(enabled: on),
      ),
    );
  }

  Future<bool> setHourFormat(CameraHourFormat f) {
    if (state.value?.hourFormat == f) return Future.value(false);
    return _set((t) => CameraTimePatch(revision: t.revision, hourFormat: f));
  }

  Future<bool> setDateFormat(CameraDateFormat f) {
    if (state.value?.dateFormat == f) return Future.value(false);
    return _set((t) => CameraTimePatch(revision: t.revision, dateFormat: f));
  }

  /// The camera's clock from the hub's.
  Future<bool> sync() => write<CameraTime>(
    () => hub.syncCameraTime(cameraId),
    done: AdminEffect.synced,
    apply: (t) => t,
  );
}

/// Camera settings → Firmware: its version, an online check, a file.
class FirmwareCubit extends AdminCubit<Firmware> {
  FirmwareCubit(super.hub, super.cameraId);

  @override
  Future<Result<Firmware>> read() => hub.firmware(cameraId);

  /// The camera asks its maker's servers; nothing is installed.
  Future<bool> check() => write<FirmwareCheck>(
    () => hub.checkFirmware(cameraId),
    done: AdminEffect.checked,
  );

  /// The extension the camera takes, or null.
  bool takes(String name) {
    final f = state.value;
    if (f == null || !f.upload) return false;
    final dot = name.lastIndexOf('.');
    if (dot <= 0) return false;
    return f.fileTypes.contains(name.substring(dot + 1).toLowerCase());
  }

  Future<bool> install(String name, Uint8List file) => write<Firmware>(
    () => hub.installFirmware(cameraId, name, file),
    done: AdminEffect.installing,
    apply: (f) => f,
  );
}

/// Camera settings → Network: address, DNS, services, UPnP. A new address
/// moves the camera; the hub follows it.
class NetworkCubit extends AdminCubit<NetworkSettings> {
  NetworkCubit(super.hub, super.cameraId);

  @override
  Future<Result<NetworkSettings>> read() => hub.cameraNetwork(cameraId);

  Future<bool> _set(NetworkPatch Function(NetworkSettings n) patch) {
    final n = state.value;
    if (n == null) return Future.value(false);
    final p = patch(n);
    return write<NetworkSettings>(
      () => hub.setCameraNetwork(cameraId, p),
      done: p.moves ? AdminEffect.following : AdminEffect.saved,
      apply: (n) => n,
    );
  }

  Future<bool> useDhcp() => _set(
    (n) => NetworkPatch(
      revision: n.revision,
      mode: AddressMode.dhcp,
      dnsAuto: true,
    ),
  );

  /// A fixed address (DNS by hand, as a fixed address needs).
  Future<bool> setStatic({
    required String address,
    required String mask,
    required String gateway,
  }) => _set(
    (n) => NetworkPatch(
      revision: n.revision,
      mode: AddressMode.static,
      address: address.trim(),
      mask: mask.trim(),
      gateway: gateway.trim(),
      dnsAuto: false,
      dnsPrimary: n.dnsAuto ? gateway.trim() : null,
    ),
  );

  Future<bool> setDnsAuto({required bool on}) {
    final n = state.value;
    if (n == null || n.dnsAuto == on) return Future.value(false);
    return _set((n) => NetworkPatch(revision: n.revision, dnsAuto: on));
  }

  Future<bool> setDns({String? primary, String? secondary}) => _set(
    (n) => NetworkPatch(
      revision: n.revision,
      dnsAuto: false,
      dnsPrimary: primary?.trim(),
      dnsSecondary: secondary?.trim(),
    ),
  );

  Future<bool> setService(ServiceKind kind, {bool? enabled, int? port}) => _set(
    (n) => NetworkPatch(
      revision: n.revision,
      services: [ServicePatch(kind: kind, enabled: enabled, port: port)],
    ),
  );

  /// UPnP only ever goes off here.
  Future<bool> upnpOff() =>
      _set((n) => NetworkPatch(revision: n.revision, upnp: false));

  // ---- Reolink's cloud connection (2026-10-17, ADR 0043): the owner's
  // switch, either way; off is recommended.
  Future<bool> setP2p({required bool on}) {
    final n = state.value;
    if (n == null || n.p2p == null || n.p2p == on) return Future.value(false);
    return _set((n) => NetworkPatch(revision: n.revision, p2p: on));
  }

  /// The hub looks for the camera now.
  Future<bool> locate() => write<NetworkMove>(
    () => hub.locateCamera(cameraId),
    done: AdminEffect.following,
  );

  /// A port the owner may give [kind]: in range, no other service's.
  bool portFree(ServiceKind kind, int port) {
    final n = state.value;
    if (n == null || port < 1 || port > 65535) return false;
    return !n.services.any((s) => s.kind != kind && s.port == port);
  }
}

/// Camera settings → Restart and reset.
class RestartCubit extends AdminCubit<bool> {
  RestartCubit(super.hub, super.cameraId);

  /// Nothing to read: the page is two actions.
  @override
  Future<Result<bool>> read() async => const Ok(true);

  Future<bool> restart() => write<void>(
    () => hub.restartCamera(cameraId),
    done: AdminEffect.restarting,
    apply: (_) => true,
  );

  /// Factory settings; the hub removes the camera.
  Future<bool> reset() => write<void>(
    () => hub.factoryResetCamera(cameraId),
    done: AdminEffect.reset,
    apply: (_) => true,
  );
}

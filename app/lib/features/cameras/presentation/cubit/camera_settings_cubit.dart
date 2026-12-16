import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/cameras/domain/camera_organizer.dart';
import 'package:camstead/features/cameras/presentation/cubit/cloud_sign_in_cubit.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

class CameraSettingsState extends Equatable {
  const CameraSettingsState({
    this.loading = true,
    this.camera,
    this.groups = const [],
    this.failure,
    this.removed = false,
    this.codecBusy = false,
    this.codecSwitched = false,
    this.cloudBusy = false,
    this.picture,
  });

  final bool loading;
  final Camera? camera;

  /// Every group on the hub (to pick from); [inGroups] are this camera's.
  final List<Group> groups;
  final AppFailure? failure;

  /// Removed: the screen leaves.
  final bool removed;

  /// The switch to H.264 is on its way to the camera (ADR 0051).
  final bool codecBusy;

  /// The camera sends H.264 now. The hub sends the camera again once its
  /// streams start again; until then the row stays gone.
  final bool codecSwitched;

  /// Video through the maker's cloud is being switched (ADR 0061).
  final bool cloudBusy;

  /// Its picture now, for the top of the page (none until read, or when
  /// it can't give one).
  final Uint8List? picture;

  /// The camera's H.265 can switch to H.264.
  bool get offersCodecSwitch =>
      !codecSwitched && (camera?.capabilities.codecSwitch ?? false);

  List<Group> get inGroups => [
    for (final g in groups)
      if (camera != null && g.cameraIds.contains(camera!.id)) g,
  ];

  CameraSettingsState copyWith({
    bool? loading,
    Camera? camera,
    List<Group>? groups,
    AppFailure? failure,
    bool clearFailure = false,
    bool? removed,
    bool? codecBusy,
    bool? codecSwitched,
    bool? cloudBusy,
    Uint8List? picture,
  }) => CameraSettingsState(
    loading: loading ?? this.loading,
    camera: camera ?? this.camera,
    groups: groups ?? this.groups,
    failure: clearFailure ? null : (failure ?? this.failure),
    removed: removed ?? this.removed,
    codecBusy: codecBusy ?? this.codecBusy,
    codecSwitched: codecSwitched ?? this.codecSwitched,
    cloudBusy: cloudBusy ?? this.cloudBusy,
    picture: picture ?? this.picture,
  );

  @override
  List<Object?> get props => [
    loading,
    camera,
    groups,
    failure,
    removed,
    codecBusy,
    codecSwitched,
    cloudBusy,
    picture,
  ];
}

/// One camera's settings: its name and groups here, the camera's own
/// settings and cloud recording a tap away, and removing it.
class CameraSettingsCubit extends Cubit<CameraSettingsState> {
  CameraSettingsCubit(this._hub, this.cameraId, {Camera? initial})
    : super(CameraSettingsState(camera: initial, loading: initial == null));

  final HubRepository _hub;
  final String cameraId;

  CameraOrganizer get _organizer => CameraOrganizer(_hub);
  HubRole get role => _hub.role;
  bool get isDemo => _hub.isDemo;

  Future<void> load() async {
    final cameraF = _hub.camera(cameraId);
    final groupsF = _hub.groups();
    final camera = await cameraF;
    final groups = await groupsF;
    if (isClosed) return;
    emit(
      state.copyWith(
        loading: false,
        camera: camera.valueOrNull,
        groups: groups.valueOrNull,
        failure: camera.failureOrNull,
        clearFailure: camera.isOk,
      ),
    );
  }

  /// Its picture for the top of the page: only from a camera that's on,
  /// can give one, may be watched here and isn't woken by it (a battery
  /// camera).
  Future<void> loadPicture() async {
    final c = state.camera;
    if (c == null ||
        !c.isOnline ||
        !c.capabilities.snapshot ||
        c.capabilities.battery ||
        !_hub.permissionsOn(cameraId).live) {
      return;
    }
    final r = await _hub.snapshot(cameraId);
    if (isClosed) return;
    if (r.valueOrNull case final bytes?) emit(state.copyWith(picture: bytes));
  }

  Future<AppFailure?> rename(String name) async {
    final r = await _organizer.rename(cameraId, name);
    if (isClosed) return r.failureOrNull;
    if (r case Ok(:final value)) emit(state.copyWith(camera: value));
    return r.failureOrNull;
  }

  Future<AppFailure?> setGroups(Set<String> groupIds) async {
    final r = await _organizer.setGroups(cameraId, groupIds, state.groups);
    await _reloadGroups();
    return r.failureOrNull;
  }

  Future<Result<Group>> createGroup(String name) async {
    final r = await _organizer.createGroup(name, cameraIds: [cameraId]);
    if (r.isOk) await _reloadGroups();
    return r;
  }

  Future<AppFailure?> remove() async {
    final r = await _organizer.remove(cameraId);
    if (!isClosed && r.isOk) emit(state.copyWith(removed: true));
    return r.failureOrNull;
  }

  /// Switches the camera's H.265 encoders to H.264 (the owner's, ADR
  /// 0051), then reads the camera again. Never sent twice at once. A
  /// failed switch may still have reached the camera: the row stays, and
  /// the hub's next read says.
  Future<AppFailure?> switchToH264() async {
    if (state.codecBusy) return null;
    emit(state.copyWith(codecBusy: true));
    final r = await _hub.setVideoCodec(cameraId);
    if (isClosed) return r.failureOrNull;
    emit(state.copyWith(codecBusy: false, codecSwitched: r.isOk));
    if (r.isOk) await load();
    return r.failureOrNull;
  }

  /// Video through the maker's cloud (Ring, ADR 0061), owners and admins:
  /// the switch moves at once and comes back if the hub refuses.
  Future<AppFailure?> setCloudVideo({required bool on}) async {
    final camera = state.camera;
    if (state.cloudBusy || camera == null || camera.cloudVideo == null) {
      return null;
    }
    emit(
      state.copyWith(
        cloudBusy: true,
        camera: camera.copyWith(
          cloudVideo: on ? CloudVideo.on : CloudVideo.off,
        ),
      ),
    );
    final r = await _hub.setCloudVideo(cameraId, on: on);
    if (isClosed) return r.failureOrNull;
    emit(state.copyWith(cloudBusy: false, camera: r.valueOrNull ?? camera));
    return r.failureOrNull;
  }

  /// Signing a Ring camera in to its account again (ADR 0061).
  CloudSignInCubit cloudSignIn() =>
      CloudSignInCubit(hub: _hub, cameraId: cameraId);

  /// The camera as the hub has it now (after signing in again).
  void cameraChanged(Camera camera) {
    if (!isClosed) emit(state.copyWith(camera: camera));
  }

  Future<void> _reloadGroups() async {
    final g = await _hub.groups();
    if (!isClosed && g.isOk) emit(state.copyWith(groups: g.valueOrNull));
  }
}

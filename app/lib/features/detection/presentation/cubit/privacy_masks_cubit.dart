import 'dart:async';
import 'dart:math' as math;

import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_zones_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum MasksEffect { saved, changed, failed }

/// A corner of an area, dragged to resize it.
enum MaskCorner { topLeft, topRight, bottomLeft, bottomRight }

/// The smallest side an area gets in the editor (5 % of the picture).
const minMaskSide = 0.05;

class PrivacyMasksState extends Equatable {
  const PrivacyMasksState({
    this.loading = true,
    this.saving = false,
    this.masks,
    this.areas = const [],
    this.enabled = false,
    this.selected,
    this.failure,
    this.camera,
    this.picture,
    this.refreshingPicture = false,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;
  final bool saving;

  /// What the camera has.
  final PrivacyMasks? masks;

  /// The areas being edited, and whether masks are on.
  final List<MaskArea> areas;
  final bool enabled;

  /// The area being moved or resized.
  final int? selected;
  final AppFailure? failure;
  final Camera? camera;
  final Uint8List? picture;

  /// The picture is being taken again after a save: the camera's own
  /// result replaces the one the areas were drawn on.
  final bool refreshingPicture;
  final MasksEffect? effect;
  final int effectId;

  bool get unsupported =>
      masks == null && failure?.kind == FailureKind.unsupported;

  bool get dirty =>
      masks != null &&
      (enabled != masks!.enabled || !listEquals(areas, masks!.areas));

  bool get full => masks != null && areas.length >= masks!.maxAreas;

  double get aspect {
    final streams = camera?.streams ?? const <StreamInfo>[];
    final sub = streams.where((s) => s.id == 'sub').firstOrNull;
    return (sub ?? streams.firstOrNull)?.aspectRatio ?? 16 / 9;
  }

  PrivacyMasksState copyWith({
    bool? loading,
    bool? saving,
    List<MaskArea>? areas,
    bool? enabled,
    int? Function()? selected,
    Uint8List? picture,
    bool? refreshingPicture,
    bool keepEffect = false,
  }) => PrivacyMasksState(
    loading: loading ?? this.loading,
    saving: saving ?? this.saving,
    masks: masks,
    areas: areas ?? this.areas,
    enabled: enabled ?? this.enabled,
    selected: selected == null ? this.selected : selected(),
    failure: failure,
    camera: camera,
    picture: picture ?? this.picture,
    refreshingPicture: refreshingPicture ?? this.refreshingPicture,
    // A save's effect stays while its picture comes (the same effectId:
    // shown once).
    effect: keepEffect ? effect : null,
    effectId: effectId,
  );

  @override
  List<Object?> get props => [
    loading,
    saving,
    masks,
    areas,
    enabled,
    selected,
    failure,
    camera,
    picture,
    refreshingPicture,
    effect,
    effectId,
  ];
}

/// Privacy masks: rectangles blacked out of the picture, added, moved,
/// resized and removed over the camera's latest picture, then saved
/// together. Only the owner edits; a failed save reloads what the camera
/// has. After a save (a removal too) the picture is taken again, so the
/// page shows the camera's own result.
class PrivacyMasksCubit extends Cubit<PrivacyMasksState> {
  PrivacyMasksCubit(
    this.hub,
    this.cameraId, {
    this.onHub = false,
    this.pictureAfterSave = const [
      Duration(milliseconds: 2500),
      Duration(seconds: 4),
    ],
  }) : super(const PrivacyMasksState());

  final HubRepository hub;
  final String cameraId;

  /// The hub's own privacy zones (ADR 0112) instead of the camera's masks:
  /// the hub blacks out its pictures; the video itself still holds them.
  final bool onHub;
  HubZones? _zones;

  Future<Result<PrivacyMasks>> _read() async {
    if (!onHub) return await hub.privacyMasks(cameraId);
    final read = await hub.hubZones(cameraId);
    if (read.valueOrNull case final z?) _zones = z;
    return read.map((z) => z.privacyAsMasks());
  }

  Future<Result<PrivacyMasks>> _write(PrivacyMasksPatch patch) async {
    if (!onHub) return await hub.setPrivacyMasks(cameraId, patch);
    final zones = _zones;
    if (zones == null) return const Err(AppFailure(FailureKind.unknown));
    final written = await hub.setHubZones(cameraId, zones.privacyPatch(patch));
    if (written.valueOrNull case final z?) _zones = z;
    return written.map((z) => z.privacyAsMasks());
  }

  /// When to take the picture again after a save, one wait after the
  /// other. The camera blacks out a new mask a moment after it answers,
  /// and the hub serves a snapshot from its cache for 2 s: the first wait
  /// covers both, the second catches a slow camera.
  final List<Duration> pictureAfterSave;

  /// Which save the pictures being taken follow (a newer one takes over).
  var _pictures = 0;

  bool get canEdit => hub.role == HubRole.owner;

  Future<void> load() async {
    if (state.saving) return;
    emit(state.copyWith(loading: true));
    final results = await Future.wait([
      _read(),
      if (state.camera == null) hub.camera(cameraId),
    ]);
    if (isClosed) return;
    final read = results.first as Result<PrivacyMasks>;
    final camera = results.length > 1
        ? (results[1] as Result<Camera>).valueOrNull
        : state.camera;
    _show(read.valueOrNull, failure: read.failureOrNull, camera: camera);
    if (state.picture == null && camera != null && read.isOk) {
      unawaited(_loadPicture(camera));
    }
  }

  /// The camera's picture again after a write: what it shows now, masks
  /// and all. The old picture stays until a new one comes.
  Future<void> _refreshPicture() async {
    final camera = state.camera;
    if (camera == null || !camera.capabilities.snapshot || !camera.isOnline) {
      return;
    }
    final token = ++_pictures;
    emit(state.copyWith(refreshingPicture: true, keepEffect: true));
    for (final wait in pictureAfterSave) {
      if (wait > Duration.zero) await Future<void>.delayed(wait);
      if (isClosed || token != _pictures) return;
      final picture = await hub.snapshot(cameraId);
      if (isClosed || token != _pictures) return;
      if (picture.valueOrNull case final bytes?) {
        emit(state.copyWith(picture: bytes, keepEffect: true));
      }
    }
    emit(state.copyWith(refreshingPicture: false, keepEffect: true));
  }

  void _show(
    PrivacyMasks? masks, {
    AppFailure? failure,
    Camera? camera,
    MasksEffect? effect,
  }) => emit(
    PrivacyMasksState(
      loading: false,
      masks: masks ?? state.masks,
      areas: (masks ?? state.masks)?.areas ?? const [],
      enabled: (masks ?? state.masks)?.enabled ?? false,
      failure: failure,
      camera: camera ?? state.camera,
      picture: state.picture,
      refreshingPicture: state.refreshingPicture,
      effect: effect,
      effectId: effect == null ? state.effectId : state.effectId + 1,
    ),
  );

  Future<void> _loadPicture(Camera camera) async {
    if (!camera.capabilities.snapshot || !camera.isOnline) return;
    final picture = await hub.snapshot(cameraId);
    if (isClosed) return;
    if (picture.valueOrNull case final bytes?) {
      emit(state.copyWith(picture: bytes));
    }
  }

  bool get _editable => canEdit && !state.loading && !state.saving;

  void setEnabled({required bool on}) {
    if (_editable) emit(state.copyWith(enabled: on));
  }

  /// A new area in the middle, selected; masks come on with it.
  void add() {
    if (!_editable || state.full || state.masks == null) return;
    const area = MaskArea(x: 0.35, y: 0.35, width: 0.3, height: 0.3);
    final areas = [...state.areas, area];
    emit(
      state.copyWith(
        areas: areas,
        enabled: true,
        selected: () => areas.length - 1,
      ),
    );
  }

  void select(int? index) {
    if (!canEdit) return;
    emit(state.copyWith(selected: () => index));
  }

  void remove() {
    final i = state.selected;
    if (!_editable || i == null || i >= state.areas.length) return;
    emit(
      state.copyWith(
        areas: [...state.areas]..removeAt(i),
        selected: () => null,
      ),
    );
  }

  /// Moves area [index] by fractions of the picture, kept inside it.
  void move(int index, double dx, double dy) {
    if (!_editable || index >= state.areas.length) return;
    final a = state.areas[index];
    _replace(
      index,
      a.copyWith(
        x: (a.x + dx).clamp(0, 1 - a.width),
        y: (a.y + dy).clamp(0, 1 - a.height),
      ),
    );
  }

  /// Drags [corner] of area [index]; the opposite corner stays put.
  void resize(int index, MaskCorner corner, double dx, double dy) {
    if (!_editable || index >= state.areas.length) return;
    final a = state.areas[index];
    var (left, top, right, bottom) = (a.x, a.y, a.x + a.width, a.y + a.height);
    final west =
        corner == MaskCorner.topLeft || corner == MaskCorner.bottomLeft;
    final north = corner == MaskCorner.topLeft || corner == MaskCorner.topRight;
    if (west) {
      left = (left + dx).clamp(0, right - minMaskSide);
    } else {
      right = (right + dx).clamp(left + minMaskSide, 1);
    }
    if (north) {
      top = (top + dy).clamp(0, bottom - minMaskSide);
    } else {
      bottom = (bottom + dy).clamp(top + minMaskSide, 1);
    }
    _replace(
      index,
      MaskArea(
        x: left,
        y: top,
        width: math.max(minMaskSide, right - left),
        height: math.max(minMaskSide, bottom - top),
      ),
    );
  }

  void _replace(int index, MaskArea area) {
    final areas = [...state.areas];
    areas[index] = area;
    emit(state.copyWith(areas: areas, selected: () => index));
  }

  /// Puts the editor back to what the camera has.
  void discard() => _show(state.masks);

  Future<void> save() async {
    final masks = state.masks;
    if (!_editable || masks == null || !state.dirty) return;
    emit(state.copyWith(saving: true));
    final written = await _write(
      PrivacyMasksPatch(
        revision: masks.revision,
        enabled: state.enabled,
        areas: state.areas,
      ),
    );
    if (isClosed) return;
    if (written.valueOrNull case final saved?) {
      _show(saved, effect: MasksEffect.saved);
      unawaited(_refreshPicture());
      return;
    }
    // The write may have reached the camera: show what it has now.
    final failure = written.failureOrNull!;
    final fresh = await _read();
    if (isClosed) return;
    _show(
      fresh.valueOrNull,
      failure: failure,
      effect: failure.code == 'setting_changed'
          ? MasksEffect.changed
          : MasksEffect.failed,
    );
    // The write may have landed after all: the picture shows what it did.
    if (fresh.valueOrNull case final now? when now != masks) {
      unawaited(_refreshPicture());
    }
  }
}

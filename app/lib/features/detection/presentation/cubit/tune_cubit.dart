import 'dart:async';

import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_zones_dto.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/detection/data/tune_log.dart';
import 'package:camstead/features/detection/domain/zone_area.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// The guide's steps, in order. One the camera can't do is left out.
enum TuneStep { kinds, area, sensitivity, done }

enum TuneEffect {
  /// Changed elsewhere meanwhile: the guide shows the latest.
  changed,
  failed,
}

class TuneState extends Equatable {
  const TuneState({
    this.loading = true,
    this.saving = false,
    this.step,
    this.camera,
    this.picture,
    this.settings,
    this.hubStatus,
    this.failure,
    this.kinds = const {},
    this.areas = const {},
    this.unpicked = const {},
    this.sensitivity = const {},
    this.describes,
    this.describe,
    this.saved = false,
    this.effect,
    this.effectFailure,
    this.unsaved = const [],
    this.effectId = 0,
  });

  final bool loading;

  /// The step's answers are on their way to the camera or the hub.
  final bool saving;

  /// Null until loaded, or when the camera has nothing to tune.
  final TuneStep? step;
  final Camera? camera;

  /// A fresh picture, under the area.
  final Uint8List? picture;

  /// The camera's own settings, or the hub's motion zone in their shape.
  final DetectionSettings? settings;

  /// How the hub watches this camera; null when the camera does it itself.
  final HubZonesStatus? hubStatus;

  /// Why nothing could be loaded.
  final AppFailure? failure;

  // What the owner changed on each step and hasn't confirmed yet.
  final Map<String, bool> kinds;

  /// The area step's draft of each kind painted.
  final Map<String, DetectionZone> areas;

  /// The kinds the area isn't for at the moment. A new one starts picked.
  final Set<String> unpicked;
  final Map<String, int> sensitivity;

  /// What Cloud AI describes on this camera now; null while the home
  /// doesn't use Cloud AI, or on a hub without the choice: it isn't asked.
  final AiDescribe? describes;

  /// The other choice picked, not confirmed yet.
  final AiDescribe? describe;

  AiDescribe? get shownDescribe => describe ?? describes;

  /// Some step was confirmed with a change.
  final bool saved;
  final TuneEffect? effect;
  final AppFailure? effectFailure;

  /// The kinds [TuneEffect.failed] left without their new area.
  final List<String> unsaved;
  final int effectId;

  bool get onHub => hubStatus != null;

  /// The kinds with a switch of their own. The hub's motion zone is a
  /// filter, not a kind: it has none.
  List<DetectionType> get switchable => onHub
      ? const []
      : [
          for (final t in settings?.types ?? const <DetectionType>[])
            if (t.enabled != null) t,
        ];

  /// The kinds that count now. The hub's zone starts counting with the
  /// first change the guide makes to it, unless it can't watch the camera.
  List<DetectionType> get counting => [
    for (final t in settings?.types ?? const <DetectionType>[])
      if (onHub ? hubStatus!.motion != HubMotionBy.unavailable : !t.off) t,
  ];

  List<DetectionType> get withZone => [
    for (final t in counting)
      if (t.zone != null) t,
  ];

  List<DetectionType> get withSensitivity => [
    for (final t in counting)
      if (t.sensitivity case final l? when l.max > l.min) t,
  ];

  /// The steps this camera can do, [TuneStep.done] last.
  List<TuneStep> get steps => [
    if (switchable.isNotEmpty || describes != null) TuneStep.kinds,
    if (withZone.isNotEmpty) TuneStep.area,
    if (withSensitivity.isNotEmpty) TuneStep.sensitivity,
    TuneStep.done,
  ];

  /// The kinds the area is for now: at least one.
  List<DetectionType> get picked {
    final on = [
      for (final t in withZone)
        if (!unpicked.contains(t.kind)) t,
    ];
    return on.isEmpty ? withZone : on;
  }

  bool isPicked(DetectionType t) => picked.contains(t);

  /// Where [t] looks: what was painted for it, else what the camera has.
  DetectionZone areaOf(DetectionType t) => areas[t.kind] ?? t.zone!;

  /// Where any of the picked kinds looks.
  DetectionZone? get shownArea => unionOf(picked.map(areaOf));

  bool _painted(DetectionType t) => areaOf(t) != t.zone;

  /// Painted until nothing was left: such a kind would miss everything.
  List<DetectionType> get emptied => [
    for (final t in withZone)
      if (_painted(t) && areaOf(t).count == 0) t,
  ];

  bool kindOn(DetectionType t) => kinds[t.kind] ?? !t.off;

  DetectionLevel levelOf(DetectionType t) {
    final l = t.sensitivity!;
    return DetectionLevel(
      value: sensitivity[t.kind] ?? l.value,
      min: l.min,
      max: l.max,
    );
  }

  /// The step shown has an answer that isn't saved.
  bool get dirty => switch (step) {
    TuneStep.kinds =>
      switchable.any((t) => kindOn(t) == t.off) || describesOther,
    TuneStep.area => withZone.any(_painted),
    TuneStep.sensitivity => withSensitivity.any(
      (t) => levelOf(t).value != t.sensitivity!.value,
    ),
    TuneStep.done || null => false,
  };

  bool get describesOther => describe != null && describe != describes;

  bool get canConfirm =>
      !saving && !(step == TuneStep.area && emptied.isNotEmpty);

  bool get first => step == null || step == steps.first;

  /// The picture's width over its height (the sub stream's; 16:9 without
  /// one).
  double get aspect {
    final streams = camera?.streams ?? const <StreamInfo>[];
    final sub = streams.where((s) => s.id == 'sub').firstOrNull;
    return (sub ?? streams.firstOrNull)?.aspectRatio ?? 16 / 9;
  }

  TuneState copyWith({
    bool? loading,
    bool? saving,
    TuneStep? step,
    Camera? camera,
    Uint8List? picture,
    DetectionSettings? settings,
    HubZonesStatus? hubStatus,
    Map<String, bool>? kinds,
    Map<String, DetectionZone>? areas,
    Set<String>? unpicked,
    Map<String, int>? sensitivity,
    AiDescribe? describes,
    AiDescribe? describe,
    bool clearDescribe = false,
    bool? saved,
    TuneEffect? effect,
    AppFailure? effectFailure,
    List<String> unsaved = const [],
  }) => TuneState(
    loading: loading ?? this.loading,
    saving: saving ?? this.saving,
    step: step ?? this.step,
    camera: camera ?? this.camera,
    picture: picture ?? this.picture,
    settings: settings ?? this.settings,
    hubStatus: hubStatus ?? this.hubStatus,
    failure: failure,
    kinds: kinds ?? this.kinds,
    areas: areas ?? this.areas,
    unpicked: unpicked ?? this.unpicked,
    sensitivity: sensitivity ?? this.sensitivity,
    describes: describes ?? this.describes,
    describe: clearDescribe ? null : (describe ?? this.describe),
    saved: saved ?? this.saved,
    effect: effect,
    effectFailure: effectFailure,
    unsaved: unsaved,
    effectId: effect != null ? effectId + 1 : effectId,
  );

  @override
  List<Object?> get props => [
    loading,
    saving,
    step,
    camera,
    picture,
    settings,
    hubStatus,
    failure,
    kinds,
    areas,
    unpicked,
    sensitivity,
    describes,
    describe,
    saved,
    effect,
    effectFailure,
    unsaved,
    effectId,
  ];
}

/// "Tune this camera" (ADR 0123 §6): what matters, the area and the
/// sensitivity, over the camera's own settings where its driver has them
/// and the hub's motion zone otherwise (ADR 0112). A step writes only when
/// it's confirmed with a change; Skip and Back write nothing. Needs no
/// account and no internet.
class TuneCubit extends Cubit<TuneState> {
  TuneCubit(this.hub, this.cameraId, {this.log}) : super(const TuneState());

  /// Remembers when it was tuned, for the day before and after.
  final TuneLog? log;

  final HubRepository hub;
  final String cameraId;
  HubZones? _zones;

  bool get canEdit => hub.role == HubRole.owner;

  Future<void> load() async {
    emit(const TuneState());
    final read = await hub.camera(cameraId);
    if (isClosed) return;
    final camera = read.valueOrNull;
    if (camera == null) {
      emit(TuneState(loading: false, failure: read.failureOrNull));
      return;
    }
    final (settings, describes) = await (_read(camera), _describes()).wait;
    if (isClosed) return;
    final next = TuneState(
      loading: false,
      camera: camera,
      settings: settings.valueOrNull,
      hubStatus: _zones?.status,
      failure: settings.failureOrNull,
      describes: describes,
    );
    final first = next.steps.first;
    // A camera that didn't answer says so; one without settings of its own
    // may still have the AI's choice.
    final unanswered = switch (next.failure?.kind) {
      null || FailureKind.unsupported || FailureKind.notFound => false,
      _ => true,
    };
    if (first == TuneStep.done || unanswered) {
      emit(next);
      return;
    }
    emit(next.copyWith(step: first));
    if (next.withZone.isNotEmpty || next.switchable.isNotEmpty) {
      unawaited(_loadPicture(camera));
    }
  }

  /// Only while Cloud AI is on in the hub and looks at this camera. The hub
  /// answers both: no account and no internet needed.
  Future<AiDescribe?> _describes() async {
    final (cloud, camera) = await (hub.cloudAi(), hub.cameraAi(cameraId)).wait;
    final ai = camera.valueOrNull;
    return (cloud.valueOrNull?.on ?? false) && (ai?.on ?? false)
        ? ai!.describe
        : null;
  }

  /// The camera's settings, or the hub's where the driver has none.
  Future<Result<DetectionSettings>> _read(Camera camera) async {
    if (camera.capabilities.detectionSettings && _zones == null) {
      final own = await hub.detection(cameraId);
      if (own.failureOrNull?.kind != FailureKind.unsupported) return own;
    }
    final read = await hub.hubZones(cameraId);
    if (read.valueOrNull case final z?) _zones = z;
    return read.map((z) => z.motionAsDetection());
  }

  Future<Result<DetectionSettings>> _write(DetectionPatch patch) async {
    final zones = _zones;
    if (zones == null) return await hub.setDetection(cameraId, patch);
    final written = await hub.setHubZones(cameraId, zones.motionPatch(patch));
    if (written.valueOrNull case final z?) _zones = z;
    return written.map((z) => z.motionAsDetection());
  }

  Future<void> _loadPicture(Camera camera) async {
    if (!camera.capabilities.snapshot || !camera.isOnline) return;
    final picture = await hub.snapshot(cameraId);
    if (isClosed) return;
    if (picture.valueOrNull case final bytes?) {
      emit(state.copyWith(picture: bytes));
    }
  }

  void setKind(String kind, {required bool on}) {
    if (state.saving) return;
    emit(state.copyWith(kinds: {...state.kinds, kind: on}));
  }

  void setDescribe(AiDescribe describe) {
    if (state.saving) return;
    emit(state.copyWith(describe: describe));
  }

  /// Whether the area is for [kind] too. One stays picked: switching the last
  /// one off does nothing.
  void pick(String kind, {required bool on}) {
    final s = state;
    if (s.saving) return;
    final kinds = [for (final t in s.picked) t.kind];
    if (!on && kinds.length == 1 && kinds.single == kind) return;
    emit(
      s.copyWith(
        unpicked: {
          for (final t in s.withZone)
            if (t.kind == kind ? !on : !kinds.contains(t.kind)) t.kind,
        },
      ),
    );
  }

  /// Paints each picked kind's own area, or erases from it. Positions are in
  /// the cells of the area shown; a kind's grid may be another.
  void stroke(
    double fromCol,
    double fromRow,
    double toCol,
    double toRow,
    double radiusCols,
    double radiusRows, {
    bool erase = false,
  }) {
    final shown = state.shownArea;
    if (shown == null) return;
    _paint((z) {
      final x = z.cols / shown.cols;
      final y = z.rows / shown.rows;
      return z.stroked(
        from: (fromCol * x, fromRow * y),
        to: (toCol * x, toRow * y),
        radius: (radiusCols * x, radiusRows * y),
        on: !erase,
      );
    });
  }

  /// The whole picture for the picked kinds, or none of it.
  void fill({required bool on}) =>
      _paint((z) => DetectionZone.filled(z.cols, z.rows, on: on));

  void _paint(DetectionZone Function(DetectionZone z) change) {
    final s = state;
    if (s.saving) return;
    final areas = {
      ...s.areas,
      for (final t in s.picked) t.kind: change(s.areaOf(t)),
    };
    if (!mapEquals(areas, s.areas)) emit(s.copyWith(areas: areas));
  }

  void setSensitivity(String kind, int value) {
    if (state.saving) return;
    emit(state.copyWith(sensitivity: {...state.sensitivity, kind: value}));
  }

  /// On to the next step without saving this one's answer.
  void skip() {
    if (state.saving) return;
    emit(_after(_dropped(state)));
  }

  /// To the step before; false on the first one (the page closes).
  bool back() {
    final s = state;
    if (s.first || s.saving) return false;
    final steps = s.steps;
    emit(s.copyWith(step: steps[steps.indexOf(s.step!) - 1]));
    return true;
  }

  /// Saves this step's answer, if it changed anything, then goes on. A
  /// write that fails is never sent again by itself: the guide stays on the
  /// step with what the camera has now and what isn't saved yet. One kind's
  /// area failing doesn't keep the others from theirs.
  Future<void> confirm() async {
    final s = state;
    if (!canEdit || s.loading || s.step == null || !s.canConfirm) return;
    if (!s.dirty) {
      skip();
      return;
    }
    final changes = _changes(s);
    emit(s.copyWith(saving: true));
    var settings = s.settings ?? const DetectionSettings(types: []);
    final sent = <String>{};
    final failures = <String, AppFailure>{};
    // Each kind is a write of its own, against the revision the last answer
    // gave. Confirmed is confirmed: leaving the page doesn't stop it.
    for (final MapEntry(key: kind, value: patchOf) in changes.entries) {
      final t = settings.type(kind);
      if (t == null) continue;
      final written = await _write(patchOf(t));
      if (written.valueOrNull case final next?) {
        settings = next;
        sent.add(kind);
        continue;
      }
      final failure = failures[kind] = written.failureOrNull!;
      if (s.step != TuneStep.area || _forAll.contains(failure.kind)) break;
    }
    if (sent.isNotEmpty) await log?.tuned(cameraId);
    if (failures.isNotEmpty) {
      await _failed(
        settings,
        failures,
        sent: sent,
        unsaved: s.step != TuneStep.area
            ? const []
            : [
                for (final kind in changes.keys)
                  if (!sent.contains(kind)) kind,
              ],
      );
      return;
    }
    var describes = s.describes;
    if (s.step == TuneStep.kinds && s.describesOther) {
      final written = await hub.setCameraAi(
        cameraId,
        on: true,
        describe: s.describe,
      );
      if (written.failureOrNull case final failure?) {
        await _failed(settings, {'': failure}, sent: sent);
        return;
      }
      describes = written.valueOrNull?.describe;
    }
    if (isClosed) return;
    final saved = state.copyWith(
      saving: false,
      settings: s.settings == null ? null : settings,
      hubStatus: _zones?.status,
      describes: describes,
      saved: true,
    );
    emit(_after(_dropped(saved)));
  }

  /// Failures every other kind would meet too: the rest aren't tried.
  static const Set<FailureKind> _forAll = {
    FailureKind.offline,
    FailureKind.unauthorized,
    FailureKind.forbidden,
    FailureKind.cameraOffline,
    FailureKind.cameraAuthFailed,
  };

  static bool _changed(AppFailure? f) => f?.code == 'setting_changed';

  Future<void> _failed(
    DetectionSettings last,
    Map<String, AppFailure> failures, {
    required Set<String> sent,
    List<String> unsaved = const [],
  }) async {
    if (isClosed) return;
    final (fresh, describes) = await (_read(state.camera!), _describes()).wait;
    if (isClosed) return;
    final changed = failures.values.every(_changed);
    final s = state.copyWith(
      saving: false,
      settings: fresh.valueOrNull ?? last,
      hubStatus: _zones?.status,
      describes: describes,
      saved: state.saved || sent.isNotEmpty,
      // Saved, or changed elsewhere: the camera's own shows.
      areas: {
        for (final MapEntry(:key, :value) in state.areas.entries)
          if (!sent.contains(key) && !_changed(failures[key])) key: value,
      },
    );
    emit(
      (changed && s.step != TuneStep.area ? _dropped(s) : s).copyWith(
        effect: changed ? TuneEffect.changed : TuneEffect.failed,
        effectFailure: failures.values.firstWhere(
          (f) => changed || !_changed(f),
        ),
        unsaved: unsaved,
      ),
    );
  }

  /// What the step shown changes, by kind.
  Map<String, DetectionPatch Function(DetectionType t)> _changes(TuneState s) {
    // The hub's zone counts only while it's on.
    final enabled = s.onHub ? true : null;
    return switch (s.step) {
      TuneStep.kinds => {
        for (final t in s.switchable)
          if (s.kindOn(t) == t.off)
            t.kind: (t) => DetectionPatch(
              kind: t.kind,
              revision: t.revision,
              enabled: s.kindOn(t),
            ),
      },
      TuneStep.area => {
        for (final t in s.withZone)
          if (s.areaOf(t) != t.zone)
            t.kind: (t) => DetectionPatch(
              kind: t.kind,
              revision: t.revision,
              enabled: enabled,
              zone: s.areaOf(t).cells,
            ),
      },
      TuneStep.sensitivity => {
        for (final t in s.withSensitivity)
          if (s.levelOf(t).value != t.sensitivity!.value)
            t.kind: (t) => DetectionPatch(
              kind: t.kind,
              revision: t.revision,
              enabled: enabled,
              sensitivity: s.levelOf(t).value,
            ),
      },
      TuneStep.done || null => const {},
    };
  }

  /// [s] without the step shown's unsaved answer.
  static TuneState _dropped(TuneState s) => switch (s.step) {
    TuneStep.kinds => s.copyWith(kinds: const {}, clearDescribe: true),
    TuneStep.area => s.copyWith(areas: const {}, unpicked: const {}),
    TuneStep.sensitivity => s.copyWith(sensitivity: const {}),
    TuneStep.done || null => s,
  };

  /// [s] on the step after the one shown, among those it can do now: kinds
  /// just switched off have no area or sensitivity.
  static TuneState _after(TuneState s) => s.copyWith(
    step: s.steps.firstWhere(
      (n) => n.index > (s.step?.index ?? -1),
      orElse: () => TuneStep.done,
    ),
  );
}

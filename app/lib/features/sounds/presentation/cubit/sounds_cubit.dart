import 'package:camstead/core/api/dto/media_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum SoundsEffect { saved, changed, failed }

class SoundsState extends Equatable {
  const SoundsState({
    this.loading = true,
    this.sounds,
    this.pending,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;
  final CameraSounds? sounds;

  /// The write that's out: shown until the hub answers.
  final SoundsPatch? pending;
  final AppFailure? failure;
  final SoundsEffect? effect;
  final int effectId;

  bool get saving => pending != null;

  /// No sound settings on this camera.
  bool get unsupported =>
      sounds == null && failure?.kind == FailureKind.unsupported;

  /// As the screen shows it: with the write that's out.
  CameraSounds? get view {
    final s = sounds;
    final p = pending;
    return s == null || p == null ? s : s.applied(p);
  }

  @override
  List<Object?> get props => [
    loading,
    sounds,
    pending,
    failure,
    effect,
    effectId,
  ];
}

/// Camera settings → Sounds: the camera's volumes, a doorbell's button
/// sound, a Home Hub's tunes and the doorbell's chimes. Each change is
/// written on its own, with only what changed; nothing plays a sound. A
/// failed write reloads, never repeats.
class SoundsCubit extends Cubit<SoundsState> {
  SoundsCubit(this.hub, this.cameraId) : super(const SoundsState());

  final HubRepository hub;
  final String cameraId;

  bool get canEdit => hub.role.manages;

  Future<void> load() async {
    if (state.saving) return;
    final r = await hub.cameraSounds(cameraId);
    if (isClosed) return;
    emit(
      SoundsState(
        loading: false,
        sounds: r.valueOrNull,
        failure: r.failureOrNull,
        effectId: state.effectId,
      ),
    );
  }

  /// One level (when the finger lifts).
  Future<void> setVolume(String kind, int value) => _save(
    (s) => SoundsPatch(revision: s.revision, volumes: {kind: value}),
    (s) {
      final v = s.volumeOf(kind)?.level;
      return v != null && v.value != value && v.accepts(value);
    },
  );

  Future<void> setDoorbellButton({required bool on}) => _save(
    (s) => SoundsPatch(revision: s.revision, doorbellButton: on),
    (s) => s.doorbellButton != null && s.doorbellButton != on,
  );

  /// What the Home Hub plays for [event].
  Future<void> setTune(String event, String tune) => _save(
    (s) => SoundsPatch(
      revision: s.revision,
      tunes: [EventTune(event: event, tune: tune)],
    ),
    (s) =>
        Tunes.forEvents.contains(tune) &&
        s.tunes.any((t) => t.event == event && t.tune != tune),
  );

  Future<void> setChimeVolume(int id, int value) =>
      _chime(id, ChimePatch(id: id, volume: value), (c) {
        final v = c.volume;
        return v != null && v.value != value && v.accepts(value);
      });

  Future<void> setChimeLed(int id, {required bool on}) => _chime(
    id,
    ChimePatch(id: id, led: on),
    (c) => c.led != null && c.led != on,
  );

  /// What the chime plays for [kind]; null: nothing. Never `alarm`.
  Future<void> setChimeTune(int id, String kind, String? tune) => _chime(
    id,
    ChimePatch(
      id: id,
      tunes: [ChimeTune(kind: kind, tune: tune)],
    ),
    (c) =>
        (tune == null || Tunes.melodies.contains(tune)) &&
        c.tunes.any((t) => t.kind == kind && t.tune != tune),
  );

  /// An offline chime is shown, not changed.
  Future<void> _chime(
    int id,
    ChimePatch patch,
    bool Function(Chime c) changes,
  ) => _save((s) => SoundsPatch(revision: s.revision, chimes: [patch]), (s) {
    final c = s.chime(id);
    return c != null && c.online && changes(c);
  });

  Future<void> _save(
    SoundsPatch Function(CameraSounds s) patchOf,
    bool Function(CameraSounds s) changes,
  ) async {
    final s = state.sounds;
    if (s == null || state.saving || state.loading || !canEdit) return;
    if (!changes(s)) return;
    final patch = patchOf(s);
    emit(
      SoundsState(
        loading: false,
        sounds: s,
        pending: patch,
        effectId: state.effectId,
      ),
    );
    final r = await hub.setCameraSounds(cameraId, patch);
    if (isClosed) return;
    if (r.valueOrNull case final next?) {
      emit(
        SoundsState(
          loading: false,
          sounds: next,
          effect: SoundsEffect.saved,
          effectId: state.effectId + 1,
        ),
      );
      return;
    }
    final failure = r.failureOrNull!;
    final fresh = await hub.cameraSounds(cameraId);
    if (isClosed) return;
    emit(
      SoundsState(
        loading: false,
        sounds: fresh.valueOrNull ?? s,
        failure: failure,
        effect: failure.code == 'setting_changed'
            ? SoundsEffect.changed
            : SoundsEffect.failed,
        effectId: state.effectId + 1,
      ),
    );
  }
}

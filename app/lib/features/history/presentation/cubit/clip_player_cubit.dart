import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum ClipLoad { loading, ready, failed }

/// What an edit was (the button that shows a spinner meanwhile).
enum ClipAction { save, rename, trim, delete, download }

/// One-shot UI effects.
/// `cameraRemoved`: the clip went with its camera (removed here or on another
/// phone); the player closes saying so, not "Clip deleted".
enum ClipEffect {
  saved,
  unsaved,
  renamed,
  trimmed,
  deleted,
  cameraRemoved,
  failed,
}

class ClipPlayerState extends Equatable {
  const ClipPlayerState({
    required this.clip,
    this.load = ClipLoad.loading,
    this.progress,
    this.source,
    this.speed = 1,
    this.pending,
    this.trimmed,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final HubClip clip;
  final ClipLoad load;

  /// Download progress 0–1 (null when unknown).
  final double? progress;
  final ClipSource? source;

  /// Playback speed: 1 or 2.
  final double speed;

  /// The edit on its way, if any.
  final ClipAction? pending;

  /// The clip the last trim made (its real, keyframe-snapped duration).
  final HubClip? trimmed;
  final AppFailure? failure;
  final ClipEffect? effect;
  final int effectId;

  bool get busy => pending != null;

  ClipPlayerState copyWith({
    HubClip? clip,
    ClipLoad? load,
    double? progress,
    bool clearProgress = false,
    ClipSource? source,
    double? speed,
    ClipAction? pending,
    bool clearPending = false,
    HubClip? trimmed,
    AppFailure? failure,
    ClipEffect? effect,
  }) => ClipPlayerState(
    clip: clip ?? this.clip,
    load: load ?? this.load,
    progress: clearProgress ? null : (progress ?? this.progress),
    source: source ?? this.source,
    speed: speed ?? this.speed,
    pending: clearPending ? null : (pending ?? this.pending),
    trimmed: trimmed ?? this.trimmed,
    failure: failure ?? this.failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    clip,
    load,
    progress,
    source,
    speed,
    pending,
    trimmed,
    failure,
    effect,
    effectId,
  ];
}

/// The clip player: fetches the video through the pinned client into a
/// cache file, then save (keep forever), rename, trim, share and delete.
/// Follows the clip live: a recording that finishes is fetched again; a
/// clip deleted on another phone closes the player.
class ClipPlayerCubit extends Cubit<ClipPlayerState> {
  ClipPlayerCubit({
    required HubRepository hub,
    required Sharer sharer,
    required HubClip clip,
    GallerySaver gallery = const UnavailableGallerySaver(),
  }) : _hub = hub,
       _sharer = sharer,
       _gallery = gallery,
       super(ClipPlayerState(clip: clip));

  final HubRepository _hub;
  final Sharer _sharer;
  final GallerySaver _gallery;
  StreamSubscription<HubUpdate>? _sub;

  /// The clip is gone (deleted here or elsewhere): say so once.
  var _gone = false;

  HubRole get role => _hub.role;

  static const maxTitle = 80;

  Future<void> start() async {
    _sub ??= _hub.updates.listen(_onUpdate);
    final metaF = _hub.clip(state.clip.id);
    await _download(state.clip);
    final meta = (await metaF).valueOrNull;
    if (isClosed || meta == null) return;
    final grew = meta.sizeBytes != state.clip.sizeBytes;
    emit(state.copyWith(clip: meta));
    // It finished (or was replaced) while the old copy downloaded.
    if (grew && !meta.recording) await _download(meta);
  }

  void _onUpdate(HubUpdate u) {
    if (isClosed) return;
    switch (u) {
      case ClipChanged(:final clip) when clip.id == state.clip.id:
        final finished = state.clip.recording && !clip.recording;
        emit(state.copyWith(clip: clip));
        if (finished) unawaited(_download(clip));
      case ClipRemoved(:final clipId) when clipId == state.clip.id:
        if (state.pending != ClipAction.delete && !_gone) {
          _gone = true;
          unawaited(_whyGone());
        }
      case CameraRemoved(:final cameraId) when cameraId == state.clip.cameraId:
        if (!_gone) {
          _gone = true;
          emit(state.copyWith(effect: ClipEffect.cameraRemoved));
        }
      default:
        break;
    }
  }

  /// Removing a camera removes its clips, and the hub says so for each
  /// before the removal answers: its camera gone, the clip went with it.
  Future<void> _whyGone() async {
    final r = await _hub.camera(state.clip.cameraId);
    if (isClosed) return;
    final cameraGone = switch (r) {
      Err(:final failure) => failure.kind == FailureKind.notFound,
      Ok() => false,
    };
    emit(
      state.copyWith(
        effect: cameraGone ? ClipEffect.cameraRemoved : ClipEffect.deleted,
      ),
    );
  }

  Future<void> _download(HubClip clip) async {
    emit(state.copyWith(load: ClipLoad.loading, clearProgress: true));
    final r = await _hub.clipVideo(
      clip,
      onProgress: (p) {
        if (!isClosed) emit(state.copyWith(progress: p));
      },
    );
    if (isClosed) return;
    emit(
      r.when(
        ok: (s) => state.copyWith(load: ClipLoad.ready, source: s, progress: 1),
        err: (f) => state.copyWith(load: ClipLoad.failed, failure: f),
      ),
    );
  }

  Future<void> retry() => _download(state.clip);

  void setSpeed(double speed) {
    if (!isClosed) emit(state.copyWith(speed: speed));
  }

  Future<void> _edit(
    ClipAction action,
    Future<Result<HubClip>> Function() call,
    ClipEffect done,
  ) async {
    if (state.busy) return;
    emit(state.copyWith(pending: action));
    final r = await call();
    if (isClosed) return;
    emit(
      r.when(
        ok: (c) => state.copyWith(clearPending: true, clip: c, effect: done),
        err: (f) => state.copyWith(
          clearPending: true,
          failure: f,
          effect: ClipEffect.failed,
        ),
      ),
    );
  }

  /// Save (keep forever) or let it expire again.
  Future<void> toggleSaved() {
    final keep = !state.clip.kept;
    return _edit(
      ClipAction.save,
      () => _hub.updateClip(state.clip.id, ClipPatch(kept: keep)),
      keep ? ClipEffect.saved : ClipEffect.unsaved,
    );
  }

  /// At most [maxTitle] characters; an empty title clears it.
  Future<void> rename(String title) {
    final t = title.trim();
    final clipped = t.length > maxTitle ? t.substring(0, maxTitle) : t;
    if (clipped == (state.clip.title ?? '')) return Future.value();
    return _edit(
      ClipAction.rename,
      () => _hub.updateClip(state.clip.id, ClipPatch(title: clipped)),
      ClipEffect.renamed,
    );
  }

  /// Keeps [startMs]–[endMs] (the hub snaps cuts outwards to keyframes,
  /// about 1 s): as a new saved clip (default) or in place.
  Future<void> trim({
    required int startMs,
    required int endMs,
    required bool saveAsNew,
  }) async {
    if (state.busy) return;
    emit(state.copyWith(pending: ClipAction.trim));
    final r = await _hub.trimClip(
      state.clip.id,
      TrimRequest(startMs: startMs, endMs: endMs, saveAsNew: saveAsNew),
    );
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(
          state.copyWith(
            clearPending: true,
            trimmed: value,
            clip: saveAsNew ? state.clip : value,
            effect: ClipEffect.trimmed,
          ),
        );
        // Replaced in place: the cached video is out of date.
        if (!saveAsNew) await _download(value);
      case Err(:final failure):
        emit(
          state.copyWith(
            clearPending: true,
            failure: failure,
            effect: ClipEffect.failed,
          ),
        );
    }
  }

  Future<void> share() async {
    final s = state.source;
    if (s == null) return;
    await _sharer.shareVideo(s, name: 'camstead-${state.clip.id}.mp4');
  }

  /// Saves the video to Photos or the gallery (a spinner on Download
  /// meanwhile). Null while there's nothing to save yet.
  Future<SaveOutcome?> saveToGallery() async {
    final s = state.source;
    if (s == null || state.busy) return null;
    emit(state.copyWith(pending: ClipAction.download));
    final outcome = await _gallery.saveVideo(
      s,
      name: 'camstead-${state.clip.id}.mp4',
    );
    if (!isClosed) emit(state.copyWith(clearPending: true));
    return outcome;
  }

  /// Owner only.
  Future<void> delete() async {
    if (state.busy) return;
    emit(state.copyWith(pending: ClipAction.delete));
    final r = await _hub.deleteClip(state.clip.id);
    if (isClosed) return;
    if (r is Ok) _gone = true;
    emit(
      r.when(
        ok: (_) =>
            state.copyWith(clearPending: true, effect: ClipEffect.deleted),
        err: (f) => state.copyWith(
          clearPending: true,
          failure: f,
          effect: ClipEffect.failed,
        ),
      ),
    );
  }

  @override
  Future<void> close() {
    unawaited(_sub?.cancel());
    return super.close();
  }
}

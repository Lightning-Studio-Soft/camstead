import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/event_thumbs.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum ClipStatus { idle, loading, ready, failed }

class EventDetailState extends Equatable {
  const EventDetailState({
    required this.event,
    this.camera,
    this.picture,
    this.loading = true,
    this.deleting = false,
    this.deleted = false,
    this.failure,
    this.clipStatus = ClipStatus.idle,
    this.clip,
    this.clipInfo,
    this.keeping = false,
  });

  final HubEvent event;
  final Camera? camera;
  final Uint8List? picture;
  final bool loading;
  final bool deleting;

  /// Done: the screen pops.
  final bool deleted;
  final AppFailure? failure;

  /// The event's video, once fetched.
  final ClipStatus clipStatus;
  final ClipSource? clip;

  /// The event's clip as a history video (kept or expiring).
  final HubClip? clipInfo;
  final bool keeping;

  EventDetailState copyWith({
    HubEvent? event,
    Camera? camera,
    Uint8List? picture,
    bool? loading,
    bool? deleting,
    bool? deleted,
    AppFailure? failure,
    ClipStatus? clipStatus,
    ClipSource? clip,
    HubClip? clipInfo,
    bool? keeping,
  }) => EventDetailState(
    event: event ?? this.event,
    camera: camera ?? this.camera,
    picture: picture ?? this.picture,
    loading: loading ?? this.loading,
    deleting: deleting ?? this.deleting,
    deleted: deleted ?? this.deleted,
    failure: failure,
    clipStatus: clipStatus ?? this.clipStatus,
    clip: clip ?? this.clip,
    clipInfo: clipInfo ?? this.clipInfo,
    keeping: keeping ?? this.keeping,
  );

  @override
  List<Object?> get props => [
    event,
    camera,
    picture?.length,
    loading,
    deleting,
    deleted,
    failure,
    clipStatus,
    clip,
    clipInfo,
    keeping,
  ];
}

/// One event as it is now (`GET /v1/events/{id}`: an alert's copy is from
/// when it started) and as it goes on ([HubRepository.updates]), its
/// snapshot (`GET /v1/events/{id}/snapshot`), its camera, its clip and the
/// owner's delete.
class EventDetailCubit extends Cubit<EventDetailState> {
  EventDetailCubit({
    required HubRepository hub,
    required EventThumbs thumbs,
    required HubEvent event,
  }) : _hub = hub,
       _thumbs = thumbs,
       super(
         EventDetailState(
           event: event,
           picture: thumbs.peek(hub.hubId, event.id),
           loading:
               event.hasSnapshot && thumbs.peek(hub.hubId, event.id) == null,
         ),
       );

  final HubRepository _hub;
  final EventThumbs _thumbs;

  HubRole get role => _hub.role;

  StreamSubscription<HubUpdate>? _updates;

  Future<void> start() async {
    // Opened from its alert, it's seconds old: its picture, clip and end
    // come while the page shows.
    _updates ??= _hub.updates.listen(_onUpdate);
    final eventF = _hub.event(state.event.id);
    final cameraF = _loadCamera();
    // With the event, not after it.
    if (state.loading) unawaited(_thumbs.load(_hub, state.event.id));
    // The event as it is now: an alert's copy has no end, clip or picture
    // yet. Kept as it is when the hub can't say (offline, an older hub's
    // 405, gone).
    final fresh = (await eventF).valueOrNull;
    if (isClosed) return;
    await _take(fresh ?? state.event);
    await cameraF;
  }

  Future<void> _loadCamera() async {
    final camera = (await _hub.camera(state.event.cameraId)).valueOrNull;
    if (!isClosed && camera != null) emit(state.copyWith(camera: camera));
  }

  void _onUpdate(HubUpdate update) {
    switch (update) {
      case EventArrived(:final event) when event.id == state.event.id:
        unawaited(_take(event));
      case ClipChanged(:final clip) when clip.id == state.event.clipId:
        emit(state.copyWith(clipInfo: clip));
      // The hub answers (again): what it said meanwhile was missed.
      case LinkChanged(link: HubLink.online) || Resynced():
        unawaited(_refetch());
      default:
    }
  }

  Future<void> _refetch() async {
    final fresh = (await _hub.event(state.event.id)).valueOrNull;
    if (fresh != null && !isClosed) await _take(fresh);
  }

  /// Shows [fresh], and fetches its picture and its clip's details when
  /// they aren't here yet.
  Future<void> _take(HubEvent fresh) async {
    // An answer from before its end: the end came first.
    final e = fresh.ongoing && !state.event.ongoing ? state.event : fresh;
    final wantsPicture = e.hasSnapshot && state.picture == null;
    emit(state.copyWith(event: e, loading: wantsPicture));
    if (wantsPicture) {
      final bytes = await _thumbs.load(_hub, e.id);
      if (isClosed) return;
      emit(state.copyWith(picture: bytes, loading: false));
    }
    final clipId = e.clipId;
    if (clipId == null || state.clipInfo?.id == clipId) return;
    final info = (await _hub.clip(clipId)).valueOrNull;
    if (!isClosed && info != null) emit(state.copyWith(clipInfo: info));
  }

  @override
  Future<void> close() async {
    await _updates?.cancel();
    await super.close();
  }

  /// Keeps the clip forever (or lets it expire again). Any paired phone may.
  Future<void> setKept({required bool kept}) async {
    final info = state.clipInfo;
    if (info == null || state.keeping || info.kept == kept) return;
    emit(state.copyWith(keeping: true));
    final r = await _hub.updateClip(info.id, ClipPatch(kept: kept));
    if (isClosed) return;
    emit(
      r.when(
        ok: (c) => state.copyWith(keeping: false, clipInfo: c),
        err: (f) => state.copyWith(keeping: false, failure: f),
      ),
    );
  }

  /// Fetches the clip (through the pinned client) and plays it.
  Future<void> playClip() async {
    if (!state.event.hasClip || state.clipStatus == ClipStatus.loading) return;
    if (state.clipStatus == ClipStatus.ready) return;
    emit(state.copyWith(clipStatus: ClipStatus.loading));
    final r = await _hub.eventClip(state.event);
    if (isClosed) return;
    emit(
      r.when(
        ok: (clip) => state.copyWith(clipStatus: ClipStatus.ready, clip: clip),
        err: (f) => state.copyWith(clipStatus: ClipStatus.failed, failure: f),
      ),
    );
  }

  /// Back from History's player (Open clip): the clip may have been kept,
  /// renamed, trimmed or deleted there. The event and its clip as they are
  /// now; a clip that changed length or went is fetched again to play.
  Future<void> refreshClip() async {
    final before = state.clipInfo;
    final fresh = (await _hub.event(state.event.id)).valueOrNull;
    final id = (fresh ?? state.event).clipId;
    final info = id == null ? null : (await _hub.clip(id)).valueOrNull;
    if (isClosed) return;
    final same =
        info != null &&
        before != null &&
        info.id == before.id &&
        info.durationMs == before.durationMs &&
        info.sizeBytes == before.sizeBytes;
    emit(
      EventDetailState(
        event: fresh ?? state.event,
        camera: state.camera,
        picture: state.picture,
        loading: false,
        clipStatus: same ? state.clipStatus : ClipStatus.idle,
        clip: same ? state.clip : null,
        clipInfo: info,
        keeping: state.keeping,
      ),
    );
  }

  Future<void> delete() async {
    if (state.deleting) return;
    emit(state.copyWith(deleting: true));
    final r = await _hub.deleteEvent(state.event.id);
    if (isClosed) return;
    emit(
      r.when(
        ok: (_) => state.copyWith(deleting: false, deleted: true),
        err: (f) => state.copyWith(deleting: false, failure: f),
      ),
    );
  }
}

import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/event_thumbs.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:clock/clock.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum ClipStatus { idle, loading, ready, failed }

class EventDetailState extends Equatable {
  const EventDetailState({
    required this.event,
    this.camera,
    this.picture,
    this.previewShown = false,
    this.alertCameraName = '',
    this.unreached = false,
    this.cameraPending = true,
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

  /// [picture] is the alert's own, from its helper: the hub's snapshot
  /// replaces it when it comes.
  final bool previewShown;

  /// The camera's name as the alert said it, until the hub says it.
  final String alertCameraName;

  /// The hub didn't answer for the camera in time: the page says so
  /// (offline) instead of waiting for ever.
  final bool unreached;

  /// The camera's answer hasn't come: its row spins. Ends with the answer,
  /// whatever it is ([unreached] says why when the hub couldn't be reached).
  final bool cameraPending;

  /// A picture is on its way and none is shown yet.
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
    bool? previewShown,
    bool? unreached,
    bool? cameraPending,
    bool? loading,
    bool? deleting,
    bool? deleted,
    AppFailure? failure,
    ClipStatus? clipStatus,
    ClipSource? clip,
    HubClip? clipInfo,
    bool? keeping,
    bool clearClip = false,
    bool clearClipInfo = false,
  }) => EventDetailState(
    event: event ?? this.event,
    camera: camera ?? this.camera,
    picture: picture ?? this.picture,
    previewShown: previewShown ?? this.previewShown,
    alertCameraName: alertCameraName,
    unreached: unreached ?? this.unreached,
    cameraPending: cameraPending ?? this.cameraPending,
    loading: loading ?? this.loading,
    deleting: deleting ?? this.deleting,
    deleted: deleted ?? this.deleted,
    failure: failure,
    clipStatus: clipStatus ?? this.clipStatus,
    clip: clearClip ? null : clip ?? this.clip,
    clipInfo: clearClipInfo ? null : clipInfo ?? this.clipInfo,
    keeping: keeping ?? this.keeping,
  );

  @override
  List<Object?> get props => [
    event,
    camera,
    picture?.length,
    previewShown,
    alertCameraName,
    unreached,
    cameraPending,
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
///
/// Opened from an alert it shows what the alert had at once: its picture
/// (from the helper, [EventThumbs.preview]; the hub's snapshot replaces it
/// when it comes) and the camera's name (`cameraName`). What the hub hasn't
/// said yet waits for [patience], then the page says the hub can't be
/// reached ([EventDetailState.unreached]): never a wait with no end.
class EventDetailCubit extends Cubit<EventDetailState> {
  EventDetailCubit({
    required HubRepository hub,
    required EventThumbs thumbs,
    required HubEvent event,
    String cameraName = '',
    Clock? clock,
    this.patience = const Duration(seconds: 10),
  }) : _hub = hub,
       _thumbs = thumbs,
       _clock = clock ?? const Clock(),
       super(_first(hub, thumbs, event, cameraName)) {
    _builtAt = _clock.now();
    // Already in memory: counts, with where it came from.
    if (state.picture != null) _firstPicture(fromAlert: state.previewShown);
  }

  static EventDetailState _first(
    HubRepository hub,
    EventThumbs thumbs,
    HubEvent event,
    String cameraName,
  ) {
    final hubs = thumbs.peek(hub.hubId, event.id);
    final alerts = thumbs.peekPreview(hub.hubId, event.id);
    final coming = thumbs.previewOf(hub.hubId, event.id) != null;
    final picture = hubs ?? alerts;
    return EventDetailState(
      event: event,
      picture: picture,
      previewShown: hubs == null && alerts != null,
      alertCameraName: cameraName,
      loading: picture == null && (event.hasSnapshot || coming),
    );
  }

  final HubRepository _hub;
  final EventThumbs _thumbs;
  final Clock _clock;
  late final DateTime _builtAt;
  var _pictureLogged = false;

  /// How long the hub may take for the camera before the page says it
  /// can't be reached.
  final Duration patience;

  HubRole get role => _hub.role;

  StreamSubscription<HubUpdate>? _updates;

  // What is still on its way, for [EventDetailState.loading].
  var _snapshotPending = false;
  var _previewPending = false;

  Future<void> start() async {
    // Opened from its alert, it's seconds old: its picture, clip and end
    // come while the page shows.
    _updates ??= _hub.updates.listen(_onUpdate);
    final eventF = _hub.event(state.event.id);
    final cameraF = _loadCamera();
    // The alert's own picture, from the helper: no hub needed.
    final preview = _thumbs.previewOf(_hub.hubId, state.event.id);
    if (preview != null && state.picture == null) {
      _previewPending = true;
      unawaited(_showPreview(preview));
    }
    // With the event, not after it.
    if (state.loading && state.event.hasSnapshot) {
      unawaited(_snapshot(state.event.id).then(_snapshotCame));
    }
    // The event as it is now: an alert's copy has no end, clip or picture
    // yet. Kept as it is when the hub can't say (offline, an older hub's
    // 405, gone).
    final fresh = (await eventF).valueOrNull;
    if (isClosed) return;
    await _take(fresh ?? state.event);
    await cameraF;
  }

  /// The hub's snapshot, given [patience].
  Future<Uint8List?> _snapshot(String id) async {
    _snapshotPending = true;
    try {
      return await _thumbs
          .load(_hub, id)
          .timeout(patience, onTimeout: () => null);
    } finally {
      _snapshotPending = false;
    }
  }

  /// The hub's snapshot is the picture, whichever came first.
  void _snapshotCame(Uint8List? bytes) {
    if (isClosed) return;
    if (bytes == null) return _settle();
    _firstPicture(fromAlert: false);
    emit(state.copyWith(picture: bytes, previewShown: false, loading: false));
  }

  /// Once per page: when its first picture showed, and from where (QA times
  /// an alert's tap by it).
  void _firstPicture({required bool fromAlert}) {
    if (_pictureLogged) return;
    _pictureLogged = true;
    final ms = _clock.now().difference(_builtAt).inMilliseconds;
    Log.i(
      'event',
      'first picture in $ms ms, from the ${fromAlert ? 'alert' : 'hub'}',
    );
  }

  /// Nothing more is coming for a picture that isn't here: stop waiting.
  void _settle() {
    if (!isClosed && state.loading && !_snapshotPending && !_previewPending) {
      emit(state.copyWith(loading: false));
    }
  }

  Future<void> _showPreview(Future<Uint8List?> preview) async {
    void show(Uint8List? bytes) {
      // The hub's own snapshot may have come first (here, or fetched by a
      // list or the picture itself): it always wins.
      if (isClosed || bytes == null) return;
      final hubs = _thumbs.peek(_hub.hubId, state.event.id);
      if (state.picture != null && !state.previewShown) return;
      if (hubs != null) {
        _snapshotCame(hubs);
        return;
      }
      if (state.picture != null) return;
      _firstPicture(fromAlert: true);
      emit(state.copyWith(picture: bytes, previewShown: true, loading: false));
    }

    try {
      show(await preview.timeout(patience));
    } on TimeoutException {
      // Given up on for the spinner; it still shows if it comes after all.
      unawaited(preview.then(show, onError: (Object _) {}));
    } on Object {
      // It didn't come.
    }
    _previewPending = false;
    _settle();
  }

  Future<void> _loadCamera() async {
    final asked = _hub.camera(state.event.cameraId);
    void apply(Result<Camera> r) {
      if (isClosed) return;
      final camera = r.valueOrNull;
      if (camera != null) {
        emit(
          state.copyWith(
            camera: camera,
            unreached: false,
            cameraPending: false,
          ),
        );
      } else if (state.camera == null) {
        // Only a hub that can't be reached says so; any other answer (gone,
        // refused) just ends the wait.
        final offline =
            r is Err<Camera> && r.failure.kind == FailureKind.offline;
        emit(state.copyWith(unreached: offline, cameraPending: false));
      }
    }

    try {
      apply(await asked.timeout(patience));
    } on TimeoutException {
      // Said, not waited for; it still shows if it comes after all.
      if (!isClosed && state.camera == null) {
        emit(state.copyWith(unreached: true, cameraPending: false));
      }
      unawaited(asked.then(apply));
    }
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
    // The camera too, if the hub hadn't answered for it before.
    if (state.camera == null) unawaited(_loadCamera());
    final fresh = (await _hub.event(state.event.id)).valueOrNull;
    if (fresh != null && !isClosed) await _take(fresh);
  }

  /// Shows [fresh], and fetches its picture and its clip's details when
  /// they aren't here yet.
  Future<void> _take(HubEvent fresh) async {
    // An answer from before its end: the end came first.
    final e = fresh.ongoing && !state.event.ongoing ? state.event : fresh;
    // The alert's own picture stays until the hub's snapshot is there.
    final wantsPicture =
        e.hasSnapshot && (state.picture == null || state.previewShown);
    final waits = state.picture == null && (wantsPicture || _previewPending);
    emit(state.copyWith(event: e, loading: waits));
    if (wantsPicture) {
      final bytes = await _snapshot(e.id);
      if (isClosed) return;
      if (bytes != null) _firstPicture(fromAlert: false);
      emit(
        state.copyWith(
          picture: bytes,
          previewShown: bytes == null && state.previewShown,
          loading: state.picture == null && bytes == null && _previewPending,
        ),
      );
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
    // Every other field stays as it is, whatever is added to the state.
    emit(
      state.copyWith(
        event: fresh ?? state.event,
        loading: false,
        clipStatus: same ? state.clipStatus : ClipStatus.idle,
        clearClip: !same,
        clipInfo: info,
        clearClipInfo: info == null,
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

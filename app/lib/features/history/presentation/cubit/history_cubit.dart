import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/events/domain/event_filter.dart';
import 'package:camstead/features/history/domain/history_feed.dart';
import 'package:collection/collection.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum HistoryStatus { loading, ready, failed }

/// All video and events, only the clips the user saved, or one camera's
/// day on a timeline (ADR 0036; its own cubit, `TimelineCubit`).
enum HistoryMode { all, saved, timeline }

class HistoryState extends Equatable {
  const HistoryState({
    this.status = HistoryStatus.loading,
    this.mode = HistoryMode.all,
    this.filter = EventFilter.all,
    this.cameraId,
    this.cameras = const {},
    this.camerasStatus = HistoryStatus.loading,
    this.camerasFailure,
    this.feed = const HistoryFeed(),
    this.loadingMore = false,
    this.storage,
    this.failure,
    this.fresh = const {},
    this.leaving = const {},
  });

  final HistoryStatus status;
  final HistoryMode mode;
  final EventFilter filter;
  final String? cameraId;
  final Map<String, Camera> cameras;

  /// The camera list (Day needs one): loading, read, or why it failed.
  final HistoryStatus camerasStatus;
  final AppFailure? camerasFailure;
  final HistoryFeed feed;
  final bool loadingMore;

  /// Saved: how much the hub keeps.
  final Storage? storage;
  final AppFailure? failure;

  /// Item ids that just arrived live (they slide in).
  final Set<String> fresh;

  /// Item ids deleted elsewhere, animating out before they go.
  final Set<String> leaving;

  List<HistoryItem> get items => feed.items;
  bool get hasMore => feed.hasMore;

  HistoryState copyWith({
    HistoryStatus? status,
    HistoryMode? mode,
    EventFilter? filter,
    String? cameraId,
    bool clearCamera = false,
    Map<String, Camera>? cameras,
    HistoryStatus? camerasStatus,
    AppFailure? camerasFailure,
    HistoryFeed? feed,
    bool? loadingMore,
    Storage? storage,
    AppFailure? failure,
    bool clearFailure = false,
    Set<String>? fresh,
    Set<String>? leaving,
  }) => HistoryState(
    status: status ?? this.status,
    mode: mode ?? this.mode,
    filter: filter ?? this.filter,
    cameraId: clearCamera ? null : (cameraId ?? this.cameraId),
    cameras: cameras ?? this.cameras,
    camerasStatus: camerasStatus ?? this.camerasStatus,
    // Kept only while the list stays failed.
    camerasFailure:
        (camerasStatus ?? this.camerasStatus) == HistoryStatus.failed
        ? (camerasFailure ?? this.camerasFailure)
        : null,
    feed: feed ?? this.feed,
    loadingMore: loadingMore ?? this.loadingMore,
    storage: storage ?? this.storage,
    failure: clearFailure ? null : (failure ?? this.failure),
    fresh: fresh ?? this.fresh,
    leaving: leaving ?? this.leaving,
  );

  @override
  List<Object?> get props => [
    status,
    mode,
    filter,
    cameraId,
    cameras,
    camerasStatus,
    camerasFailure,
    feed,
    loadingMore,
    storage,
    failure,
    fresh,
    leaving,
  ];
}

/// The History tab: clips (and events without video) by day, All or Saved,
/// kind and camera filters, infinite scroll, and live updates from the
/// WebSocket (new clips slide in, edits update in place, deletes animate
/// out).
class HistoryCubit extends Cubit<HistoryState> {
  HistoryCubit(HubRepository hub, {this.pageSize = 30})
    : _hub = hub,
      super(const HistoryState());

  final HubRepository _hub;
  final int pageSize;
  StreamSubscription<HubUpdate>? _sub;
  var _generation = 0;

  /// Older pages are on screen: a refreshed first page (ADR 0120) waits for
  /// the next load rather than drop them.
  var _paged = false;

  /// The list mode the feed was loaded for (All or Saved).
  HistoryMode? _loadedFor;

  /// Each camera's own permissions the feed was loaded with (ADR 0046).
  Map<String, DevicePermissions> _loadedWith = const {};

  HubRole get role => _hub.role;

  /// Loads the feed; with [cameraId], showing only that camera.
  Future<void> start({String? cameraId}) async {
    if (cameraId != null) emit(state.copyWith(cameraId: cameraId));
    _sub ??= _hub.updates.listen(_onUpdate);
    unawaited(_loadCameras());
    await _loadFirst();
  }

  Future<void> _loadCameras() async {
    if (state.camerasStatus == HistoryStatus.failed) {
      emit(state.copyWith(camerasStatus: HistoryStatus.loading));
    }
    final r = await _hub.cameras();
    if (isClosed) return;
    emit(
      r.when(
        ok: (cams) => state.copyWith(
          cameras: {for (final c in cams) c.id: c},
          camerasStatus: HistoryStatus.ready,
        ),
        // Day says why, with Retry; the list keeps what it had.
        err: (f) => state.copyWith(
          camerasStatus: HistoryStatus.failed,
          camerasFailure: f,
        ),
      ),
    );
  }

  Future<Result<ClipPage>> _clips({String? before}) => _hub.clips(
    cameraId: state.cameraId,
    kind: state.filter.kind,
    kept: state.mode == HistoryMode.saved ? true : null,
    before: before,
    limit: pageSize,
  );

  Future<Result<EventPage>> _events({String? before}) => _hub.events(
    cameraId: state.cameraId,
    kind: state.filter.kind,
    before: before,
    limit: pageSize,
  );

  /// The hub's code when history is off for this phone (ADR 0042).
  static const historyOffCode = 'history_off';

  Future<void> _loadFirst() async {
    final gen = ++_generation;
    _paged = false;
    _loadedWith = _hub.cameraPermissions;
    // Share device v2: history is off for this phone on every camera
    // (ADR 0042, 0046); nothing to ask for.
    if (!_hub.historyAnywhere) {
      emit(
        state.copyWith(
          status: HistoryStatus.failed,
          failure: const AppFailure(
            FailureKind.forbidden,
            code: historyOffCode,
          ),
        ),
      );
      return;
    }
    final saved = state.mode == HistoryMode.saved;
    _loadedFor = saved ? HistoryMode.saved : HistoryMode.all;
    final clipsF = _clips();
    final eventsF = saved ? null : _events();
    final storageF = saved ? _hub.storage() : null;
    final clips = await clipsF;
    final events = await eventsF;
    final storage = await storageF;
    if (isClosed || gen != _generation) return;
    final failure = clips.failureOrNull ?? events?.failureOrNull;
    if (failure != null && clips.valueOrNull == null) {
      emit(
        state.copyWith(
          status: state.items.isEmpty
              ? HistoryStatus.failed
              : HistoryStatus.ready,
          failure: failure,
        ),
      );
      return;
    }
    final c = clips.valueOrNull!;
    final e = events?.valueOrNull;
    emit(
      state.copyWith(
        status: HistoryStatus.ready,
        feed: HistoryFeed(
          clips: c.clips,
          clipsNext: c.nextBefore,
          events: e?.events ?? const [],
          eventsNext: e?.nextBefore,
        ),
        storage: storage?.valueOrNull,
        clearFailure: true,
        fresh: const {},
        leaving: const {},
      ),
    );
  }

  Future<void> refresh() => Future.wait([_loadCameras(), _loadFirst()]);

  Future<void> _reload(HistoryState next) async {
    emit(
      next.copyWith(
        status: HistoryStatus.loading,
        feed: const HistoryFeed(),
        fresh: const {},
        leaving: const {},
      ),
    );
    await _loadFirst();
  }

  Future<void> setMode(HistoryMode mode) async {
    if (mode == state.mode) return;
    // The timeline loads its own day; the list stays as it was, and comes
    // back as it was when it was loaded for that mode.
    if (mode == HistoryMode.timeline ||
        (state.mode == HistoryMode.timeline && _loadedFor == mode)) {
      emit(state.copyWith(mode: mode));
      return;
    }
    await _reload(state.copyWith(mode: mode));
  }

  Future<void> setFilter(EventFilter filter) async {
    if (filter == state.filter) return;
    await _reload(state.copyWith(filter: filter));
  }

  Future<void> setCamera(String? cameraId) async {
    if (cameraId == state.cameraId) return;
    await _reload(
      state.copyWith(cameraId: cameraId, clearCamera: cameraId == null),
    );
  }

  /// The next page of whichever source is behind.
  Future<void> loadMore() async {
    final source = state.feed.nextSource;
    if (source == null || state.loadingMore) return;
    _paged = true;
    final gen = _generation;
    emit(state.copyWith(loadingMore: true));
    final feed = state.feed;
    switch (source) {
      case HistorySource.clips:
        final r = await _clips(before: feed.clipsNext);
        if (isClosed || gen != _generation) return;
        emit(
          r.when(
            ok: (p) {
              final known = feed.clips.map((c) => c.id).toSet();
              return state.copyWith(
                loadingMore: false,
                feed: state.feed.copyWith(
                  clips: [
                    ...state.feed.clips,
                    ...p.clips.where((c) => !known.contains(c.id)),
                  ],
                  clipsNext: p.nextBefore,
                  clearClipsNext: p.nextBefore == null,
                ),
              );
            },
            err: (f) => state.copyWith(loadingMore: false, failure: f),
          ),
        );
      case HistorySource.events:
        final r = await _events(before: feed.eventsNext);
        if (isClosed || gen != _generation) return;
        emit(
          r.when(
            ok: (p) {
              final known = feed.events.map((e) => e.id).toSet();
              return state.copyWith(
                loadingMore: false,
                feed: state.feed.copyWith(
                  events: [
                    ...state.feed.events,
                    ...p.events.where((e) => !known.contains(e.id)),
                  ],
                  eventsNext: p.nextBefore,
                  clearEventsNext: p.nextBefore == null,
                ),
              );
            },
            err: (f) => state.copyWith(loadingMore: false, failure: f),
          ),
        );
    }
  }

  bool _matchesClip(HubClip c) =>
      (state.mode == HistoryMode.all || c.kept) &&
      (state.cameraId == null || c.cameraId == state.cameraId) &&
      (state.filter.kind == null || c.kinds.contains(state.filter.kind));

  bool _matchesEvent(HubEvent e) =>
      state.mode == HistoryMode.all &&
      state.filter.matches(e) &&
      (state.cameraId == null || e.cameraId == state.cameraId);

  /// A clip changed (here or on another phone): update it in place, add it
  /// when new, take it out when it no longer matches (Saved and unkept).
  void applyClip(HubClip clip) {
    if (isClosed) return;
    final feed = state.feed;
    final known = feed.clips.any((c) => c.id == clip.id);
    final matches = _matchesClip(clip);
    if (known && !matches) {
      emit(state.copyWith(leaving: {...state.leaving, 'clip:${clip.id}'}));
      return;
    }
    if (!matches) return;
    emit(
      state.copyWith(
        status: HistoryStatus.ready,
        feed: feed.copyWith(
          clips: known
              ? [
                  for (final c in feed.clips)
                    if (c.id == clip.id) clip else c,
                ]
              : ([clip, ...feed.clips]
                  ..sort((a, b) => b.startedAt.compareTo(a.startedAt))),
        ),
        fresh: known ? state.fresh : {...state.fresh, 'clip:${clip.id}'},
      ),
    );
  }

  /// A clip was deleted: it animates out ([gone] removes it).
  void clipDeleted(String clipId) {
    if (isClosed || !state.feed.clips.any((c) => c.id == clipId)) return;
    emit(state.copyWith(leaving: {...state.leaving, 'clip:$clipId'}));
  }

  void _onUpdate(HubUpdate u) {
    if (isClosed) return;
    switch (u) {
      case ClipChanged(:final clip):
        applyClip(clip);
      case ClipRemoved(:final clipId):
        clipDeleted(clipId);
        emit(
          state.copyWith(
            feed: state.feed.copyWith(
              events: [
                for (final e in state.feed.events)
                  if (e.clipId == clipId) e.withoutClip() else e,
              ],
            ),
          ),
        );
      case EventArrived(:final event):
        final feed = state.feed;
        final known = feed.events.any((e) => e.id == event.id);
        if (!known && !_matchesEvent(event)) return;
        emit(
          state.copyWith(
            status: HistoryStatus.ready,
            feed: feed.copyWith(
              events: known
                  ? [
                      for (final e in feed.events)
                        if (e.id == event.id) event else e,
                    ]
                  : [event, ...feed.events],
            ),
            fresh: known || event.clipId != null
                ? state.fresh
                : {...state.fresh, 'event:${event.id}'},
          ),
        );
      case CameraUpdated(:final camera):
        emit(state.copyWith(cameras: {...state.cameras, camera.id: camera}));
      case Resynced():
        unawaited(_loadFirst());
      // What this phone kept changed on the hub (ADR 0120).
      case ReadsRefreshed() when !_paged:
        unawaited(refresh());
      // History turned off (or back on) for this phone (ADR 0042), or on
      // one of its cameras (ADR 0046).
      case AccessChanged()
          when _hub.historyAnywhere !=
                  (state.failure?.code != historyOffCode) ||
              !const MapEquality<String, DevicePermissions>().equals(
                _loadedWith,
                _hub.cameraPermissions,
              ):
        unawaited(_loadFirst());
      case ModeChanged() ||
          AlertsChanged() ||
          ReadsRefreshed() ||
          StaleChanged() ||
          LinkChanged() ||
          GroupsChanged() ||
          AccessChanged() ||
          RingArrived() ||
          RecordingStopped() ||
          PairRequestArrived() ||
          PairRequestClosed() ||
          CameraRemoved():
        break;
    }
  }

  /// A fresh item finished sliding in.
  void markSeen(String itemId) {
    if (isClosed || !state.fresh.contains(itemId)) return;
    emit(state.copyWith(fresh: {...state.fresh}..remove(itemId)));
  }

  /// A leaving item finished animating out.
  void gone(String itemId) {
    if (isClosed) return;
    final clipId = itemId.startsWith('clip:') ? itemId.substring(5) : null;
    emit(
      state.copyWith(
        leaving: {...state.leaving}..remove(itemId),
        feed: state.feed.copyWith(
          clips: [
            for (final c in state.feed.clips)
              if (c.id != clipId) c,
          ],
        ),
      ),
    );
  }

  /// The event was deleted from its detail screen.
  void eventRemoved(String eventId) {
    if (isClosed) return;
    emit(
      state.copyWith(
        feed: state.feed.copyWith(
          events: [
            for (final e in state.feed.events)
              if (e.id != eventId) e,
          ],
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

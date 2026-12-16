import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/features/live/data/live_grid_store.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/domain/live_grid.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum LiveGridStatus { loading, ready, failed }

class LiveGridState extends Equatable {
  const LiveGridState({
    this.status = LiveGridStatus.loading,
    this.cameras = const [],
    this.tiles = const [],
    this.maxTiles = 4,
    this.picked = false,
    this.paused = false,
    this.relayAsk = false,
    this.relayWarning = false,
    this.relayLimited = false,
    this.relayResetsAt,
    this.failure,
  });

  final LiveGridStatus status;

  /// Every camera this phone sees, in the hub's order (the picker's list).
  final List<Camera> cameras;

  /// The grid, in its order: at most [maxTiles].
  final List<LiveTile> tiles;
  final int maxTiles;

  /// The person picked the cameras (else the hub's first ones).
  final bool picked;

  /// In the background or under another page: no sessions.
  final bool paused;

  /// Away over a metered relay: the first tile plays, the rest wait for
  /// "Play all" (asked once per hub while the app runs).
  final bool relayAsk;

  /// 80 % of the free relay allowance is used.
  final bool relayWarning;

  /// The allowance is used up: no new video over the relay.
  final bool relayLimited;
  final DateTime? relayResetsAt;

  /// Why the cameras couldn't be listed.
  final AppFailure? failure;

  List<String> get selection => [for (final t in tiles) t.id];

  LiveTile? tile(String id) => tiles.where((t) => t.id == id).firstOrNull;

  LiveGridState copyWith({
    LiveGridStatus? status,
    List<Camera>? cameras,
    List<LiveTile>? tiles,
    bool? picked,
    bool? paused,
    bool? relayAsk,
    bool? relayWarning,
    bool? relayLimited,
    DateTime? relayResetsAt,
    AppFailure? failure,
    bool clearFailure = false,
  }) => LiveGridState(
    status: status ?? this.status,
    cameras: cameras ?? this.cameras,
    tiles: tiles ?? this.tiles,
    maxTiles: maxTiles,
    picked: picked ?? this.picked,
    paused: paused ?? this.paused,
    relayAsk: relayAsk ?? this.relayAsk,
    relayWarning: relayWarning ?? this.relayWarning,
    relayLimited: relayLimited ?? this.relayLimited,
    relayResetsAt: relayResetsAt ?? this.relayResetsAt,
    failure: clearFailure ? null : (failure ?? this.failure),
  );

  @override
  List<Object?> get props => [
    status,
    cameras,
    tiles,
    maxTiles,
    picked,
    paused,
    relayAsk,
    relayWarning,
    relayLimited,
    relayResetsAt,
    failure,
  ];
}

/// Several cameras live at once (ADR 0047): each tile its own session on
/// the sub stream, video only. Sessions start [startLimit] at a time (one
/// away from home), each through its own [LiveConnection], whose calls into
/// flutter_webrtc go one at a time (`PeerCalls`). A tile fails on its own,
/// tries [retries] more times [retryAfter] apart, and then says so calmly.
/// Everything stops while the grid is off screen ([pause]).
class LiveGridCubit extends Cubit<LiveGridState> {
  LiveGridCubit({
    required HubRepository hub,
    required LiveEngine engine,
    required LiveGridStore store,
    int maxTiles = 4,
    Map<String, Uint8List> pictures = const {},
    this.startLimit,
    this.retryAfter = const Duration(seconds: 10),
    this.retries = 2,
    this.stallCheck = const Duration(seconds: 3),
    this.stallAfter = const Duration(seconds: 6),
  }) : _hub = hub,
       _engine = engine,
       _store = store,
       _pictures = {...pictures},
       super(LiveGridState(maxTiles: maxTiles));

  final HubRepository _hub;
  final LiveEngine _engine;
  final LiveGridStore _store;
  final Map<String, Uint8List> _pictures;

  /// Sessions connecting at once; null: 2 at home, 1 away (a remote
  /// session's offers share one data channel, and the relay check comes
  /// after the first).
  final int? startLimit;
  final Duration retryAfter;
  final int retries;

  /// How often a playing tile's frame count is read, and how long without
  /// a new frame counts as frozen (then it connects again).
  final Duration stallCheck;
  final Duration stallAfter;

  int get _limit => startLimit ?? (_hub.isRemote ? 1 : 2);

  /// For the camera view a tile opens.
  HubRepository get hub => _hub;

  /// Each tile's session, by camera id.
  final _sessions = <String, LiveConnection>{};

  /// Sessions not live yet: what [_limit] counts.
  final _starting = <LiveConnection>{};
  final _clocks = <LiveConnection, Stopwatch>{};
  final _retryTimers = <String, Timer>{};
  final _frames = <String, int>{};
  final _still = <String, int>{};
  StreamSubscription<HubUpdate>? _sub;
  Timer? _stallTimer;
  var _checkingStalls = false;

  /// The first live tile's path is being checked (relay or not): nothing
  /// else starts meanwhile.
  var _relayChecking = false;

  /// This grid's video goes direct (P2P or home): no more relay checks.
  var _relayDirect = false;

  /// Hubs where "Play all" was tapped while the app runs.
  static final _relayAllowed = <String>{};

  @visibleForTesting
  static void resetRelayAnswers() => _relayAllowed.clear();

  /// Frames each live tile has decoded, as last read (QA).
  Map<String, int> get framesDecoded => Map.unmodifiable(_frames);

  Future<void> start() async {
    _sub ??= _hub.updates.listen(_onUpdate);
    final r = await _hub.cameras();
    if (isClosed) return;
    switch (r) {
      case Err(:final failure):
        if (_lost.contains(failure.kind)) {
          // A guest outside their hours: nothing to show.
          emit(state.copyWith(status: LiveGridStatus.ready, failure: failure));
        } else {
          emit(state.copyWith(status: LiveGridStatus.failed, failure: failure));
        }
        return;
      case Ok(:final value):
        _setCameras(value);
    }
    _stallTimer ??= Timer.periodic(
      stallCheck,
      (_) => unawaited(_checkStalls()),
    );
    unawaited(_loadPictures());
    _pump();
  }

  /// Retry after the cameras couldn't be listed.
  Future<void> refresh() async {
    emit(state.copyWith(status: LiveGridStatus.loading, clearFailure: true));
    await start();
  }

  static const Set<FailureKind> _lost = {
    FailureKind.forbidden,
    FailureKind.outsideHours,
    FailureKind.unauthorized,
  };

  // ---- The cameras in the grid

  /// [cameras] as the hub lists them now: the grid keeps its tiles (and
  /// their sessions) for the cameras still there, in its order.
  void _setCameras(List<Camera> cameras) {
    final byId = {for (final c in cameras) c.id: c};
    final all = [for (final c in cameras) c.id];
    var saved = _store.read(_hub.hubId);
    // The grid starts with every camera (v1 review, finding 7), and goes
    // back to them when none of a pick is left: never an empty grid while
    // the hub has cameras.
    if (saved != null && !saved.any(byId.containsKey)) saved = null;
    final ids = (saved ?? all)
        .where(byId.containsKey)
        .take(state.maxTiles)
        .toList();
    final old = {for (final t in state.tiles) t.id: t};
    for (final id in old.keys) {
      if (!ids.contains(id)) _end(id, 'removed');
    }
    emit(
      state.copyWith(
        status: LiveGridStatus.ready,
        cameras: cameras,
        picked: saved != null,
        clearFailure: true,
        tiles: [
          for (final id in ids)
            _settle(
              old[id]?.copyWith(camera: byId[id]) ??
                  LiveTile(camera: byId[id]!, picture: _pictures[id]),
            ),
        ],
      ),
    );
  }

  /// The person's pick, in order: kept for this hub.
  Future<void> pick(List<String> cameraIds) async {
    final byId = {for (final c in state.cameras) c.id: c};
    final ids = cameraIds
        .where(byId.containsKey)
        .toSet()
        .take(state.maxTiles)
        .toList();
    await _store.write(_hub.hubId, ids);
    if (isClosed) return;
    _setCameras(state.cameras);
    unawaited(_loadPictures());
    _pump();
  }

  /// What a tile that isn't playing should say now, from its camera and
  /// this phone's access; it stops its session if it can't play.
  LiveTile _settle(LiveTile t) {
    final camera = t.camera;
    if (!_hub.permissions.live) {
      _end(t.id, 'live off');
      return t.copyWith(
        status: TileStatus.notAllowed,
        failure: const AppFailure(FailureKind.forbidden, code: 'live_off'),
        clearView: true,
      );
    }
    if (camera.isPrivate) {
      _end(t.id, 'privacy');
      // Never a picture from before privacy mode.
      return t.copyWith(
        status: TileStatus.privacy,
        clearView: true,
        clearPicture: true,
        clearFailure: true,
      );
    }
    // Ring's video only through Ring's cloud, which the owner hasn't turned
    // on (ADR 0061): never asked for here; the full view asks.
    if (camera.cloudVideoOff) {
      _end(t.id, 'cloud video off');
      return t.copyWith(
        status: TileStatus.notAllowed,
        failure: const AppFailure(FailureKind.unknown, code: 'cloud_video_off'),
        clearView: true,
      );
    }
    if (camera.status == CameraStatus.offline ||
        camera.status == CameraStatus.authFailed) {
      _end(t.id, 'offline');
      return t.copyWith(
        status: TileStatus.offline,
        clearView: true,
        clearFailure: true,
      );
    }
    return switch (t.status) {
      // It can play again.
      TileStatus.offline || TileStatus.privacy || TileStatus.notAllowed =>
        t.copyWith(status: TileStatus.waiting, attempts: 0, clearFailure: true),
      _ => t,
    };
  }

  void _update(String id, LiveTile Function(LiveTile t) change) {
    if (isClosed) return;
    emit(
      state.copyWith(
        tiles: [
          for (final t in state.tiles)
            if (t.id == id) change(t) else t,
        ],
      ),
    );
  }

  /// A camera that's gone (removed, or out of this phone's cameras).
  void _drop(String id) {
    _end(id, 'gone');
    if (isClosed) return;
    emit(
      state.copyWith(
        tiles: state.tiles.where((t) => t.id != id).toList(),
        cameras: state.cameras.where((c) => c.id != id).toList(),
      ),
    );
  }

  Future<void> _loadPictures() async {
    if (!_hub.permissions.live) return;
    await Future.wait([
      for (final t in state.tiles)
        if (t.picture == null &&
            t.camera.isOnline &&
            t.camera.capabilities.snapshot)
          _loadPicture(t.id),
    ]);
  }

  Future<void> _loadPicture(String id) async {
    final bytes = (await _hub.snapshot(id)).valueOrNull;
    if (bytes == null || isClosed) return;
    final t = state.tile(id);
    if (t == null || t.camera.isPrivate) return;
    _pictures[id] = bytes;
    _update(id, (t) => t.copyWith(picture: bytes));
  }

  // ---- Sessions

  /// Starts the next waiting tiles, up to [_limit] connecting at once.
  void _pump() {
    if (isClosed || state.paused || _relayChecking) return;
    final opened = <(String, LiveConnection)>[];
    var tiles = state.tiles;
    for (final (i, t) in tiles.indexed) {
      if (_starting.length >= _limit) break;
      if (t.status != TileStatus.waiting || _sessions.containsKey(t.id)) {
        continue;
      }
      final conn = _engine.open(cameraId: t.id, stream: 'sub', audio: false);
      _sessions[t.id] = conn;
      _starting.add(conn);
      _clocks[conn] = Stopwatch()..start();
      tiles = [...tiles]
        ..[i] = t.copyWith(
          status: TileStatus.connecting,
          view: conn,
          clearFailure: true,
        );
      opened.add((t.id, conn));
    }
    if (opened.isEmpty) return;
    emit(state.copyWith(tiles: tiles));
    for (final (id, conn) in opened) {
      conn.phase.addListener(() => _onPhase(id, conn));
      // An engine may settle before the listener was added.
      if (conn.phase.value != LivePhase.connecting) _onPhase(id, conn);
    }
  }

  void _onPhase(String id, LiveConnection conn) {
    if (isClosed || !identical(_sessions[id], conn)) return;
    switch (conn.phase.value) {
      case LivePhase.connecting || LivePhase.closed:
        return;
      case LivePhase.playing:
        if (!_starting.remove(conn)) return;
        _frames.remove(id);
        _still.remove(id);
        Log.i(
          'grid',
          '${_name(id)} live in ${_clocks[conn]?.elapsedMilliseconds} ms',
        );
        _update(
          id,
          (t) => t.copyWith(
            status: TileStatus.live,
            attempts: 0,
            clearFailure: true,
          ),
        );
        if (_needsRelayCheck) {
          unawaited(_checkRelay(conn));
        } else {
          _pump();
        }
      case LivePhase.failed:
        _starting.remove(conn);
        _sessions.remove(id);
        _clocks.remove(conn);
        final failure = conn.failure;
        Log.w('grid', '${_name(id)} failed: $failure');
        unawaited(conn.close());
        _failed(id, failure);
        _pump();
    }
  }

  void _failed(String id, AppFailure? f) {
    final tile = state.tile(id);
    if (tile == null) return;
    // This phone can't decode the camera's H.265 (ADR 0049): retrying
    // can't help until the camera changes (a camera update tries again).
    if (f?.code == 'codec_unsupported') {
      _update(
        id,
        (t) =>
            t.copyWith(status: TileStatus.offline, failure: f, clearView: true),
      );
      return;
    }
    switch (f?.kind) {
      case FailureKind.relayLimit:
        _relayLimit();
      case FailureKind.cameraOffline:
        _update(
          id,
          (t) => t.copyWith(
            status: TileStatus.offline,
            failure: f,
            clearView: true,
          ),
        );
      case FailureKind.forbidden ||
          FailureKind.outsideHours ||
          FailureKind.unauthorized:
        _update(
          id,
          (t) => t.copyWith(
            status: TileStatus.notAllowed,
            failure: f,
            clearView: true,
          ),
        );
        unawaited(_recheck(id));
      case _:
        _retryLater(id, f);
        unawaited(_recheck(id));
    }
  }

  /// "No video" now; another session after [retryAfter], [retries] times.
  void _retryLater(String id, AppFailure? f) {
    final attempts = (state.tile(id)?.attempts ?? 0) + 1;
    _update(
      id,
      (t) => t.copyWith(
        status: TileStatus.noVideo,
        attempts: attempts,
        failure: f,
        clearView: true,
      ),
    );
    if (attempts > retries) return;
    _retryTimers[id]?.cancel();
    _retryTimers[id] = Timer(retryAfter, () {
      _retryTimers.remove(id);
      final t = state.tile(id);
      if (isClosed || t == null || t.status != TileStatus.noVideo) return;
      _update(id, (t) => t.copyWith(status: TileStatus.waiting));
      _pump();
    });
  }

  /// After a failure: a camera that's gone leaves the grid; one that's
  /// offline says so.
  Future<void> _recheck(String id) async {
    final r = await _hub.camera(id);
    if (isClosed || state.tile(id) == null) return;
    switch (r) {
      case Ok(:final value):
        final t = state.tile(id)!;
        if (value.status != t.camera.status) {
          _update(id, (t) => _settle(t.copyWith(camera: value)));
          _pump();
        }
      case Err(:final failure) when failure.kind == FailureKind.notFound:
        _drop(id);
      case Err():
        break;
    }
  }

  /// Ends [id]'s session, if it has one, logging what it decoded (QA).
  void _end(String id, String why) {
    _retryTimers.remove(id)?.cancel();
    _frames.remove(id);
    _still.remove(id);
    final conn = _sessions.remove(id);
    if (conn == null) return;
    _starting.remove(conn);
    unawaited(_closeSession(_name(id), conn, why));
  }

  /// Closes [conn]; a live one logs what it decoded first ([name] is read
  /// before the tile leaves the grid).
  Future<void> _closeSession(
    String name,
    LiveConnection conn,
    String why,
  ) async {
    final clock = _clocks.remove(conn);
    if (conn.phase.value == LivePhase.playing) {
      final stats = await conn.stats();
      final seconds = (clock?.elapsedMilliseconds ?? 0) / 1000;
      Log.i(
        'grid',
        '$name closed ($why): ${stats?.framesDecoded ?? '?'} frames in '
            '${seconds.toStringAsFixed(1)} s',
      );
    }
    await conn.close();
  }

  String _name(String id) {
    final i = state.tiles.indexWhere((t) => t.id == id);
    final tail = id.length > 4 ? id.substring(id.length - 4) : id;
    return 'tile ${i + 1} ($tail)';
  }

  // ---- Freezes

  Future<void> _checkStalls() async {
    if (_checkingStalls || state.paused || isClosed) return;
    _checkingStalls = true;
    try {
      for (final t in state.tiles) {
        if (t.status != TileStatus.live) continue;
        final conn = _sessions[t.id];
        if (conn == null) continue;
        final stats = await conn.stats();
        if (isClosed) return;
        if (stats == null || !identical(_sessions[t.id], conn)) continue;
        final last = _frames[t.id];
        _frames[t.id] = stats.framesDecoded;
        if (last == null || stats.framesDecoded > last) {
          _still[t.id] = 0;
          continue;
        }
        final still = (_still[t.id] ?? 0) + 1;
        _still[t.id] = still;
        if (stallCheck * still >= stallAfter) _reconnect(t.id);
      }
    } finally {
      _checkingStalls = false;
    }
  }

  /// A frozen tile connects again (the picture under it meanwhile).
  void _reconnect(String id) {
    Log.w('grid', '${_name(id)} froze; connecting again');
    final attempts = (state.tile(id)?.attempts ?? 0) + 1;
    _end(id, 'frozen');
    if (attempts > retries) {
      _update(
        id,
        (t) => t.copyWith(
          status: TileStatus.noVideo,
          attempts: attempts,
          clearView: true,
        ),
      );
      return;
    }
    _update(
      id,
      (t) => t.copyWith(
        status: TileStatus.waiting,
        attempts: attempts,
        clearView: true,
      ),
    );
    _pump();
  }

  // ---- The relay allowance (ADR 0015)

  /// Away, on Camstead's metered relay, before "Play all".
  bool get _needsRelayCheck {
    final relay = _hub.relay;
    return _hub.isRemote &&
        relay != null &&
        relay.limitBytes != null &&
        !_relayDirect &&
        !state.relayAsk &&
        !_relayAllowed.contains(_hub.hubId);
  }

  /// The first live tile's path: through the relay, the others wait for
  /// "Play all"; direct, they start.
  Future<void> _checkRelay(LiveConnection conn) async {
    _relayChecking = true;
    final relayed = await conn.relayed();
    _relayChecking = false;
    if (isClosed) return;
    if (!relayed) {
      _relayDirect = true;
    } else {
      emit(
        state.copyWith(
          relayAsk: true,
          relayWarning: _hub.relay?.state == RelayState.warning,
          tiles: [
            for (final t in state.tiles)
              if (t.status == TileStatus.waiting)
                t.copyWith(status: TileStatus.held)
              else
                t,
          ],
        ),
      );
    }
    _pump();
  }

  /// "Play all": the held tiles start, and the grid doesn't ask again for
  /// this hub while the app runs.
  void allowRelay() {
    _relayAllowed.add(_hub.hubId);
    emit(
      state.copyWith(
        relayAsk: false,
        tiles: [
          for (final t in state.tiles)
            if (t.status == TileStatus.held)
              t.copyWith(status: TileStatus.waiting)
            else
              t,
        ],
      ),
    );
    _pump();
  }

  /// Past the allowance: the hub refuses every new session through the
  /// relay, so the rest stop trying; the playing ones go on.
  void _relayLimit() {
    for (final t in state.tiles) {
      if (t.status != TileStatus.live) _end(t.id, 'relay limit');
    }
    emit(
      state.copyWith(
        relayLimited: true,
        relayAsk: false,
        relayResetsAt: _hub.relay?.resetsAt,
        tiles: [
          for (final t in state.tiles)
            if (t.status == TileStatus.live)
              t
            else
              t.copyWith(
                status: TileStatus.relayLimit,
                failure: const AppFailure(FailureKind.relayLimit),
                clearView: true,
              ),
        ],
      ),
    );
    unawaited(
      _hub.refreshRelay().then((relay) {
        if (!isClosed && relay?.resetsAt != null) {
          emit(state.copyWith(relayResetsAt: relay!.resetsAt));
        }
      }),
    );
  }

  // ---- On and off screen

  /// Shown, in front: sessions run; else they end ([pause]).
  Future<void> setVisible({required bool visible}) async {
    if (visible) {
      resume();
    } else {
      await pause();
    }
  }

  /// The app went to the background, or a page covers the grid: every
  /// session ends; the tiles keep their pictures.
  Future<void> pause() async {
    if (state.paused || isClosed) return;
    for (final timer in _retryTimers.values) {
      timer.cancel();
    }
    _retryTimers.clear();
    final ids = [..._sessions.keys];
    emit(
      state.copyWith(
        paused: true,
        tiles: [
          for (final t in state.tiles)
            switch (t.status) {
              TileStatus.connecting ||
              TileStatus.live ||
              TileStatus.noVideo => t.copyWith(
                status: TileStatus.waiting,
                attempts: 0,
                clearView: true,
              ),
              _ => t,
            },
        ],
      ),
    );
    final closing = <Future<void>>[];
    for (final id in ids) {
      final conn = _sessions.remove(id);
      if (conn == null) continue;
      _starting.remove(conn);
      closing.add(_closeSession(_name(id), conn, 'paused'));
    }
    _frames.clear();
    _still.clear();
    await Future.wait(closing);
  }

  void resume() {
    if (!state.paused || isClosed) return;
    emit(state.copyWith(paused: false));
    // What changed meanwhile (cameras, access) comes with the list.
    unawaited(_reload());
    _pump();
  }

  // ---- The hub's updates

  void _onUpdate(HubUpdate u) {
    if (isClosed) return;
    switch (u) {
      case CameraUpdated(:final camera):
        _cameraChanged(camera);
      case AccessChanged() || GroupsChanged() || Resynced():
        unawaited(_reload());
      case LinkChanged(:final link) when link == HubLink.online:
        // Back: tiles that gave up try again.
        emit(
          state.copyWith(
            tiles: [
              for (final t in state.tiles)
                if (t.status == TileStatus.noVideo)
                  t.copyWith(status: TileStatus.waiting, attempts: 0)
                else
                  t,
            ],
          ),
        );
        _pump();
      default:
        break;
    }
  }

  void _cameraChanged(Camera camera) {
    final known = state.cameras.any((c) => c.id == camera.id);
    emit(
      state.copyWith(
        cameras: known
            ? [
                for (final c in state.cameras)
                  if (c.id == camera.id) camera else c,
              ]
            : [...state.cameras, camera],
      ),
    );
    if (state.tile(camera.id) == null) return;
    _update(camera.id, (t) => _settle(t.copyWith(camera: camera)));
    _pump();
  }

  /// The cameras again (access, groups, a reconnect): the ones gone leave
  /// the grid; live view turned off stops every tile.
  Future<void> _reload() async {
    final r = await _hub.cameras();
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        _setCameras(value);
        _pump();
      case Err(:final failure) when _lost.contains(failure.kind):
        for (final t in state.tiles) {
          _end(t.id, 'access');
        }
        emit(
          state.copyWith(
            tiles: [
              for (final t in state.tiles)
                t.copyWith(
                  status: TileStatus.notAllowed,
                  failure: failure,
                  clearView: true,
                ),
            ],
          ),
        );
      case Err():
        break;
    }
  }

  @override
  Future<void> close() async {
    _stallTimer?.cancel();
    for (final timer in _retryTimers.values) {
      timer.cancel();
    }
    unawaited(_sub?.cancel());
    for (final id in [..._sessions.keys]) {
      final conn = _sessions.remove(id)!;
      unawaited(_closeSession(_name(id), conn, 'left'));
    }
    _starting.clear();
    await super.close();
  }
}

import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/core/api/dto/camera_rules_dto.dart';
import 'package:camstead/core/api/dto/camera_settings_dto.dart';
import 'package:camstead/core/api/dto/catalog_dto.dart';
import 'package:camstead/core/api/dto/clip_export_dto.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/codec_dto.dart';
import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/event_counts_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/api/dto/hub_zones_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/api/dto/manual_recording_dto.dart';
import 'package:camstead/core/api/dto/media_dto.dart';
import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/api/dto/sound_dto.dart';
import 'package:camstead/core/api/dto/timelapse_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/api/dto/wifi_dto.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/api/hub_socket.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_probe.dart';
import 'package:camstead/core/hub/hub_read_cache.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/remote/ice_store.dart';
import 'package:camstead/core/remote/remote_ice.dart';
import 'package:camstead/core/remote/remote_peer.dart' show hasCandidate;
import 'package:camstead/core/remote/remote_session.dart';
import 'package:clock/clock.dart';
import 'package:dio/dio.dart';
import 'package:path_provider/path_provider.dart';
import 'package:web_socket_channel/web_socket_channel.dart';

/// [HubRepository] over the hub's HTTPS API (pinned certificate, bearer
/// token) and its WebSocket.
///
/// It talks to the last address that answered. When a call finds nothing
/// there, it probes every address in parallel (home network first, then the
/// owner's VPN), moves to the one that answers (persisted through
/// [onAddressChanged]) and retries once. Only then does it go through the
/// helper's rendezvous ([openRemote]): the hub's own helper, learned from
/// `GET /v1/hub` like its addresses ([onReachChanged]), else
/// [defaultHelperUrl]. A 401 means the hub removed this phone:
/// [onUnauthorized].
///
/// The hub inside this app ([onDevice]) is only ever reached on loopback:
/// no other address, no helper.
class RealHubRepository implements HubRepository {
  RealHubRepository({
    required PairedHub hub,
    required String token,
    HubClientFactory? clientFactory,
    SocketConnector? connector,
    this.onAddressChanged,
    this.onUnauthorized,
    this.onReachChanged,
    this.openRemote,
    this.onDevice = false,
    this.revive,
    this.defaultHelperUrl = '',
    RendezvousResolver? resolveRendezvous,
    this.rediscoverRendezvous,
    RemoteIceFetcher? fetchIce,
    IceStore? iceStore,
    Clock? clock,
    Future<Directory> Function()? tempDir,
    HubReadCache? cache,
  }) : _hub = hub,
       _cache = onDevice ? null : cache,
       _iceStore = iceStore,
       _resolveRendezvous = resolveRendezvous ?? rendezvousAtHelper,
       _fetchIce = fetchIce,
       _clock = clock ?? const Clock(),
       _tempDir = tempDir ?? getTemporaryDirectory,
       _clientFor =
           clientFactory ??
           ((address, {token}) =>
               HubClient(address: address, pin: hub.fingerprint, token: token)),
       _token = token {
    _address = onDevice
        ? hub.orderedAddresses.firstWhere(
            (a) => a.isLoopback,
            orElse: () => hub.orderedAddresses.first,
          )
        : hub.orderedAddresses.first;
    _client = _newClient(_address);
    final direct =
        connector ?? HubSocket.pinned(token: token, pin: hub.fingerprint);
    _socket = HubSocket(
      uri: () => _address.socketUri,
      onFrame: _heardSocket,
      connector: (_) async {
        // The socket may be reopened while this try is still out: it then
        // changes nothing any more.
        final attempt = ++_socketAttempt;
        bool stale() => _disposed || attempt != _socketAttempt;
        Future<SocketConnection> viaHelper() async {
          final session = await _remoteConnection();
          await session.subscribed;
          return _RemoteLink(session);
        }

        SocketConnection atHome(SocketConnection local) {
          if (!stale()) _leaveRemote();
          return local;
        }

        await _applyLastRoute();
        if (_hurrying case final race?) await race;
        if (stale()) throw const AppFailure(FailureKind.offline);
        // Through the helper first when that is how the hub was last
        // reached (ADR 0120); home is checked in the background.
        var triedRemote = false;
        if (_usingRemote && _canRemote) {
          triedRemote = true;
          try {
            final remote = await viaHelper();
            unawaited(_backHome());
            return remote;
          } on Object catch (e) {
            Log.i('hub', 'the helper did not answer first: $e');
            if (!stale()) _usingRemote = false;
          }
        }
        try {
          // The address as the race left it.
          return atHome(await direct(_address.socketUri));
        } on HandshakeException {
          rethrow;
        } on TlsException {
          rethrow;
        } on Object catch (e) {
          if (e is WebSocketChannelException &&
              (e.inner is HandshakeException || e.inner is TlsException)) {
            rethrow;
          }
          // The hub inside the app is restarting (Use as hub on or off, a
          // new launch): only loopback can reach it, so wait and retry.
          // If it stopped answering (iOS can close its port while the app
          // sleeps), restart it and try once more.
          if (onDevice) {
            if (await _revived()) return await direct(_address.socketUri);
            rethrow;
          }
          // Another address first (the VPN away from home, a new lease).
          if (await _relocate()) {
            try {
              return atHome(await direct(_address.socketUri));
            } on Object catch (e) {
              Log.i('hub', 'moved to $_address, which failed too: $e');
            }
          }
          if (!_canRemote || triedRemote || stale()) rethrow;
          Log.i('hub', 'no answer at $_address ($e): through the helper');
          try {
            return await viaHelper();
          } on Object catch (e) {
            Log.i('hub', 'the helper did not reach the hub either: $e');
            rethrow;
          }
        }
      },
    );
    _subs
      ..add(_socket.messages.listen(_onMessage))
      ..add(_socket.statusChanges.listen(_onSocketStatus))
      ..add(_socket.reconnects.listen((_) => _emit(const Resynced())));
    _iceLoaded = _loadIce();
  }

  PairedHub _hub;
  final HubClientFactory _clientFor;
  final String _token;
  final void Function(HubAddress address)? onAddressChanged;
  final void Function()? onUnauthorized;

  /// The hub reported new addresses or another helper.
  final void Function(PairedHub learned)? onReachChanged;
  final Future<Directory> Function() _tempDir;
  final RemoteSessionFactory? openRemote;

  /// The hub runs inside this app ("Phone only", ADR 0018). When it's also
  /// the hub of the home it learns home-network addresses and a helper, but
  /// this phone still reaches it on loopback: a remote session to its own
  /// process would only stall the reconnect while the hub restarts
  /// (2026-10-13: "Hub out of reach" for over 30 s after Use as hub off).
  @override
  final bool onDevice;

  /// Restarts the hub inside this app when nothing answers on its port
  /// (`PhoneHub.revive`); true when it did.
  final Future<bool> Function()? revive;

  Future<bool> _revived() async {
    final r = revive;
    if (!onDevice || r == null || !await r()) return false;
    Log.i('hub', 'the hub on this phone was restarted');
    _client.close();
    _client = _newClient(_address);
    return true;
  }

  /// The build's helper, for hubs that don't name one.
  final String defaultHelperUrl;
  final IceStore? _iceStore;

  /// Where a helper's rendezvous is ([discoverRendezvous] in the app).
  final RendezvousResolver _resolveRendezvous;

  /// Asks the helper again, when the rendezvous it was said to have can't
  /// be reached (`RendezvousMemory` keeps it between launches).
  final RendezvousResolver? rediscoverRendezvous;

  /// Fresh relay credentials through the rendezvous (away from home).
  final RemoteIceFetcher? _fetchIce;
  final Clock _clock;
  IceConfig? _ice;
  late final Future<void> _iceLoaded;
  Future<void>? _refreshingIce;
  RemoteSession? _remote;
  Future<RemoteSession>? _openingRemote;
  HubClient? _remoteClient;
  bool _usingRemote = false;
  var _socketAttempt = 0;
  bool _disposed = false;

  /// The hub as last learned (addresses, helper).
  PairedHub get pairedHub => _hub;

  /// The helper's rendezvous at its own path, or null when there's no helper.
  /// Opening a session asks the helper where it really is ([discoverRendezvous]).
  Uri? get rendezvous {
    final helper = _hub.helperUrl ?? defaultHelperUrl;
    if (helper.isEmpty) return null;
    try {
      return rendezvousUri(helper);
    } on FormatException {
      return null;
    }
  }

  bool get _canRemote => !onDevice && openRemote != null && rendezvous != null;

  @override
  HubRoute get route => _usingRemote
      ? HubRoute.relay
      : (_hub.isVpn(_address) ? HubRoute.vpn : HubRoute.lan);

  /// Away from home: through the VPN or the helper.
  @override
  bool get isRemote => route != HubRoute.lan;

  /// Through the helper, or when the live view may go either way (the link
  /// down, home not heard from lately: [startLive]): an offer that works
  /// away from home too.
  @override
  List<Map<String, dynamic>> get iceServers =>
      _usingRemote || _bothRoutes || _hurrying != null
      ? remoteIceServers
      : const [];

  /// On a cold start the last route and the saved relay credentials are
  /// still being read when the live view opens: an offer gathered before
  /// them had no relay candidate. Away with credentials that ran out, the
  /// live request waits for the session anyway, and so for the new ones.
  @override
  Future<List<Map<String, dynamic>>> liveIceServers() async {
    await _applyLastRoute();
    await _iceLoaded;
    if (_usingRemote) await _renewingIce;
    return iceServers;
  }

  /// STUN, and the hub's TURN while its credentials last; the public STUN
  /// servers when the hub gave none.
  List<Map<String, dynamic>> get remoteIceServers {
    final ice = _ice;
    if (ice == null ||
        ice.iceServers.isEmpty ||
        !ice.expiresAt.isAfter(_clock.now())) {
      return remoteStunServers;
    }
    return ice.webRtc;
  }

  Future<void> _loadIce() async {
    try {
      _ice = await _iceStore?.read(_hub.id) ?? _ice;
    } on Object catch (e) {
      Log.d('hub', 'no saved ICE servers: $e');
    }
  }

  /// Asks the hub for fresh TURN credentials while it's reachable, so they
  /// are there when the phone needs the relay (the hub can't be asked
  /// through a connection that needs them).
  Future<void> _refreshIce() => _refreshingIce ??= () async {
    try {
      await _iceLoaded;
      final ice = _ice;
      if (ice != null &&
          ice.expiresAt.difference(_clock.now()) > iceRefreshBefore) {
        return;
      }
      final r = await _call((c) => c.get('/v1/ice', IceConfig.fromJson));
      final fresh = r.valueOrNull;
      if (fresh == null || _disposed) return;
      _ice = fresh;
      await _iceStore?.write(_hub.id, fresh);
    } finally {
      _refreshingIce = null;
    }
  }();

  /// Fetch new TURN credentials once fewer than this remain.
  static const iceRefreshBefore = Duration(hours: 12);

  /// Away from home, credentials closer to their end than this are renewed
  /// through the rendezvous before a session.
  static const iceRemoteMargin = Duration(minutes: 30);

  /// The home's free relay allowance on Camstead cloud, as last heard.
  @override
  RelayStatus? get relay => _ice?.relay;

  @override
  Future<RelayStatus?> refreshRelay() async {
    final fresh = (await _call((c) => c.get('/v1/ice', IceConfig.fromJson)))
        .valueOrNull;
    if (fresh != null && !_disposed) {
      _ice = fresh;
      await _iceStore?.write(_hub.id, fresh);
    }
    return relay;
  }

  /// Away from home: relay credentials that ran out are renewed through the
  /// rendezvous before the session (the hub can't be asked over HTTPS).
  Future<void> _iceForRemote(Uri rendezvous) =>
      _renewingIce ??= _renewIce(rendezvous).whenComplete(() {
        _renewingIce = null;
      });

  Future<void>? _renewingIce;

  Future<void> _renewIce(Uri rendezvous) async {
    final fetch = _fetchIce;
    final ice = _ice;
    if (fetch == null ||
        (ice != null &&
            ice.expiresAt.difference(_clock.now()) > iceRemoteMargin)) {
      return;
    }
    final fresh = (await fetch(_hub, rendezvous)).valueOrNull;
    if (fresh == null || _disposed) return;
    _ice = fresh;
    await _iceStore?.write(_hub.id, fresh);
  }

  /// Takes the addresses and helper the hub reports.
  void _learn(HubInfo info) {
    if (info.id != _hub.id) return;
    final next = _hub.withReach(info);
    if (!next.reachDiffers(_hub)) return;
    _hub = next;
    onReachChanged?.call(next);
  }

  /// The session through the helper: the open one, the one a check of it
  /// ends with ([_checkRemote]), or one opened now.
  Future<RemoteSession> _remoteConnection() async {
    if (_checkingRemote case final check?) return await check;
    final existing = _remote;
    if (existing != null && !existing.isClosed) {
      _usingRemote = true;
      return existing;
    }
    return await (_openingRemote ??= _openRemote().whenComplete(() {
      _openingRemote = null;
    }));
  }

  Future<RemoteSession> _openRemote() async {
    final home = _homeEpoch;
    final session = await _connectRemote();
    // Live updates go through it now, not at the end of their backoff.
    if (_adopt(session, home)) _socket.nudge();
    return session;
  }

  /// The session being opened now.
  _Opening? _opening;

  /// When someone last waited for the hub ([hurry]).
  DateTime? _hurriedAt;

  /// A try that began this long before someone waits is likely from before
  /// the phone slept, or from the background, where Android cuts the
  /// network: one more starts beside it.
  static const _oldTry = Duration(milliseconds: 500);

  /// While someone waits, a helper that can't be reached (the network isn't
  /// back yet) is tried again after a moment, for this long.
  static const _tryAgainAfter = Duration(milliseconds: 300);
  static const _tryAgainFor = Duration(seconds: 5);

  Future<RemoteSession> _connectRemote() {
    final o = _opening = _Opening();
    _tryToOpen(o);
    return o.done.future.whenComplete(() {
      if (identical(_opening, o)) _opening = null;
    });
  }

  /// One more try for [o]; the first one up is kept. Nothing is sent to the
  /// hub through a session before that, so trying again repeats nothing.
  void _tryToOpen(_Opening o) {
    o
      ..out += 1
      ..last = _clock.now();
    unawaited(
      _openOnce().then(
        (session) {
          o.out--;
          if (o.done.isCompleted) {
            unawaited(session.close());
          } else {
            o.done.complete(session);
          }
        },
        onError: (Object e, StackTrace st) {
          o.out--;
          if (o.done.isCompleted || o.out > 0) return;
          final hurried = _hurriedAt;
          if (!_disposed &&
              e is AppFailure &&
              e.code == rendezvousUnreachable &&
              hurried != null &&
              _clock.now().difference(hurried) < _tryAgainFor) {
            Timer(_tryAgainAfter, () {
              if (!o.done.isCompleted && o.out == 0) _tryToOpen(o);
            });
            return;
          }
          o.done.completeError(e, st);
        },
      ),
    );
  }

  Future<RemoteSession> _openOnce() async {
    if (_disposed) throw const AppFailure(FailureKind.offline);
    await _iceLoaded;
    final openRemote = this.openRemote;
    if (openRemote == null || rendezvous == null) {
      throw const AppFailure(FailureKind.offline, message: 'no helper');
    }
    final helper = _hub.helperUrl ?? defaultHelperUrl;
    final rv = await _resolveRendezvous(helper);
    await _iceForRemote(rv);
    Future<RemoteSession> open(Uri at) => openRemote(
      RemoteTarget(hub: _hub, rendezvous: at, iceServers: remoteIceServers),
    );
    RemoteSession session;
    try {
      session = await open(rv);
    } on AppFailure catch (e) {
      final ask = rediscoverRendezvous;
      if (ask == null || e.code != rendezvousUnreachable || _disposed) rethrow;
      // Nothing was sent: the helper may have moved since it was asked.
      final now = await ask(helper);
      if (now == rv) rethrow;
      Log.i('hub', 'the helper has moved: trying it there');
      session = await open(now);
    }
    if (_disposed) {
      await session.close();
      throw const AppFailure(FailureKind.offline);
    }
    return session;
  }

  /// Counts the times home answered and became the route again.
  var _homeEpoch = 0;

  /// [session] is the route now, unless home answered since [home]: then
  /// only what already waited for it goes through it.
  bool _adopt(RemoteSession session, int home) {
    if (home != _homeEpoch) {
      unawaited(session.closeWhenIdle(after: const Duration(seconds: 1)));
      return false;
    }
    _remote = session;
    _usingRemote = true;
    return true;
  }

  /// Home is the route again. The session through the helper closes once
  /// what it carries (a live request) is answered.
  void _leaveRemote() {
    _homeEpoch++;
    _usingRemote = false;
    final session = _remote;
    _remote = null;
    if (session != null) unawaited(session.closeWhenIdle());
  }

  /// A session that heard nothing for this long may be gone: the hub ends
  /// one 10 s after its phone fell asleep, and the phone isn't told.
  static const doubtAfter = Duration(seconds: 8);

  /// After a network change, only what was heard since it settled counts.
  static const _sinceChange = Duration(milliseconds: 700);

  Future<RemoteSession>? _checkingRemote;

  /// Finds out whether the session through the helper still works, when it
  /// has been quiet for [quiet]: one tiny read, and after [freshAfter]
  /// without an answer a new session beside it. The first one up is kept,
  /// so a working session stays and nothing waits on a dead one. Requests
  /// made meanwhile wait for it ([_remoteConnection]).
  void _checkRemote(Duration freshAfter, {Duration quiet = doubtAfter}) {
    final session = _remote;
    if (_disposed || _checkingRemote != null) return;
    if (session == null || session.isClosed || session.quietFor < quiet) return;
    _checkingRemote = _verify(session, freshAfter).whenComplete(() {
      _checkingRemote = null;
    })..ignore();
  }

  Future<RemoteSession> _verify(RemoteSession old, Duration freshAfter) async {
    final took = _clock.stopwatch()..start();
    final home = _homeEpoch;
    final done = Completer<RemoteSession>();
    var gone = false;
    var started = false;
    Object? freshFailed;
    void neither() {
      if (gone && freshFailed != null && !done.isCompleted) {
        done.completeError(freshFailed!);
      }
    }

    void fresh() {
      if (started || done.isCompleted) return;
      started = true;
      unawaited(
        _connectRemote().then(
          (session) {
            if (done.isCompleted) {
              unawaited(session.close());
            } else {
              done.complete(session);
            }
          },
          onError: (Object e) {
            freshFailed = e;
            neither();
          },
        ),
      );
    }

    final later = Timer(freshAfter, fresh);
    unawaited(
      old.answers(within: lanCheckTimeout).then((alive) {
        if (done.isCompleted) return;
        if (alive) {
          done.complete(old);
        } else {
          gone = true;
          fresh();
          neither();
        }
      }),
    );
    try {
      final session = await done.future;
      final ms = took.elapsedMilliseconds;
      if (identical(session, old)) {
        Log.i('hub', 'the session through the helper still answers ($ms ms)');
        return old;
      }
      Log.i('hub', 'the session through the helper was gone: new in $ms ms');
      if (_adopt(session, home)) unawaited(_reopenSocket());
      await old.close();
      return session;
    } on Object {
      Log.i('hub', 'the session through the helper is gone, and no new one');
      await old.close();
      rethrow;
    } finally {
      later.cancel();
    }
  }

  /// The live updates over the route as it is now. Nothing when they were
  /// never asked for.
  Future<void> _reopenSocket() async {
    if (_disposed || _socket.status == SocketStatus.stopped) return;
    await _socket.stop();
    if (!_disposed) _socket.start();
  }

  HubClient get _remoteApi => _remoteClient ??= _watchWrites(
    HubClient(
      address: _address,
      pin: _hub.fingerprint,
      dio: Dio(
        BaseOptions(
          baseUrl: _address.baseUri.toString(),
          receiveTimeout: const Duration(seconds: 15),
        ),
      )..httpClientAdapter = RemoteAdapter(_remoteConnection),
    ),
  );

  late HubAddress _address;
  late HubClient _client;
  late final HubSocket _socket;
  final _updates = StreamController<HubUpdate>.broadcast();
  final _subs = <StreamSubscription<Object?>>[];
  HubLink _link = HubLink.connecting;
  Future<bool>? _relocating;
  AppFailure? _relocateFailure;

  HubAddress get address => _address;

  @override
  String get hubId => _hub.id;

  @override
  HubRole get role => _hub.role;

  // Live view and history (ADR 0042): learned with the role, kept in memory.
  DevicePermissions _permissions = DevicePermissions.full;
  Map<String, DevicePermissions> _cameraPermissions = const {};

  @override
  DevicePermissions get permissions => _permissions;

  @override
  Map<String, DevicePermissions> get cameraPermissions => _cameraPermissions;

  @override
  bool get isDemo => false;

  @override
  HubLink get link => _link;

  @override
  Stream<HubUpdate> get updates => _updates.stream;

  void _emit(HubUpdate u) {
    if (!_updates.isClosed) _updates.add(u);
  }

  void _setLink(HubLink l) {
    if (_link == l || _link == HubLink.unauthorized) return;
    final now = _clock.now();
    final since = _linkSince;
    final was = since == null
        ? ''
        : ' after ${_seconds(now.difference(since))}';
    Log.i(
      'hub',
      'link ${_link.name}$was → ${l.name} (${route.name}, $_address)',
    );
    // The last moment it answered, for "last seen".
    if (_link == HubLink.online) _lastSeen = now;
    _link = l;
    _linkSince = now;
    _emit(LinkChanged(l));
  }

  DateTime? _linkSince;

  /// Counts the times the link came up ([_settle]).
  var _linkUps = 0;

  static String _seconds(Duration d) =>
      '${(d.inMilliseconds / 1000).toStringAsFixed(1)} s';

  void _onMessage(WsMessage m) {
    if (_changedBy(m) case final roots?) _cache?.changed(roots);
    _dispatch(m);
  }

  void _dispatch(WsMessage m) => switch (m) {
    WsCamera(:final camera) => _emit(CameraUpdated(camera)),
    WsEvent(:final event, :final notify) => _emit(
      EventArrived(event, notify: notify),
    ),
    WsMode(:final mode) => _emit(ModeChanged(mode)),
    WsClip(:final clip) => _emit(ClipChanged(clip)),
    WsClipDeleted(:final clipId) => _emit(ClipRemoved(clipId)),
    WsGroups(:final groups) => _groupsChanged(groups),
    WsAccess(:final device) => _accessChanged(device),
    WsRing(:final event, :final cameraName, :final quiet, :final notify) =>
      _emit(
        RingArrived(
          event,
          cameraName: cameraName,
          quiet: quiet,
          notify: notify,
        ),
      ),
    WsRecordingStopped(:final cameraId, :final clipId, :final reason) => _emit(
      RecordingStopped(
        cameraId: cameraId,
        clipId: clipId,
        reason: RecordingStopReason.fromWire(reason),
      ),
    ),
    WsPairRequest(:final request) => _emit(PairRequestArrived(request)),
    WsPairRequestClosed(:final requestId, :final state) => _emit(
      PairRequestClosed(requestId, state),
    ),
    WsPing() || WsUnknown() => null,
  };

  /// Which cameras this phone sees may have changed: refetch them.
  void _groupsChanged(List<Group> groups) {
    _emit(GroupsChanged(groups));
    _emit(const Resynced());
  }

  void _accessChanged(Device device) {
    _learnRole(device.role);
    _permissions = device.permissions;
    _cameraPermissions = device.cameraPermissions;
    _emit(AccessChanged(device));
    _emit(const Resynced());
  }

  /// Keeps (and saves) the role the hub gives this phone now.
  void _learnRole(HubRole role) {
    if (role == _hub.role) return;
    _hub = _hub.withRole(role);
    onReachChanged?.call(_hub);
  }

  void _onSocketStatus(SocketStatus s) {
    switch (s) {
      case SocketStatus.open:
        _linkUps++;
        _setLink(HubLink.online);
        _reached();
        unawaited(_warm());
        unawaited(_refreshIce());
        // The role may have changed while this phone was away.
        unawaited(currentDevice());
      case SocketStatus.connecting:
        if (_link != HubLink.offline) _setLink(HubLink.connecting);
      case SocketStatus.waiting:
        _setLink(HubLink.offline);
        // An authenticated call too: a socket the hub closed because it
        // removed this phone only shows as a 401 there (then unpair).
        unawaited(_relocate().then((_) => currentDevice()));
      case SocketStatus.stopped:
        break;
    }
  }

  @override
  void connect() {
    if (_socket.status == SocketStatus.stopped) {
      hurry(helperAfter: HubRepository.homeHeadStart);
    }
    _socket.start();
  }

  Future<void>? _hurrying;

  /// Completed when the helper's turn in the race has come.
  Completer<void>? _helperGo;

  @override
  void hurry({Duration helperAfter = Duration.zero}) {
    if (_disposed || onDevice || !_canRemote) return;
    final now = _hurriedAt = _clock.now();
    if (_opening case final o? when now.difference(o.last) >= _oldTry) {
      _tryToOpen(o);
    }
    if (_hurrying != null) {
      // Already racing (the app came back, then the alert's tap arrived).
      if (helperAfter == Duration.zero) _letHelperGo();
      return;
    }
    if (_usingRemote) return _hurryRemote(helperAfter);
    if (_link == HubLink.online && _heardHomeWithin(doubtAfter)) return;
    _startRace(helperAfter);
  }

  void _startRace(Duration helperAfter) {
    _helperGo = Completer<void>();
    if (helperAfter == Duration.zero) _letHelperGo();
    _hurrying = _race(helperAfter).whenComplete(() {
      _hurrying = null;
      _helperGo = null;
    });
  }

  void _letHelperGo() {
    final go = _helperGo;
    if (go != null && !go.isCompleted) go.complete();
  }

  /// The helper is the route: its session is checked or opened now, not at
  /// the first request, and home is tried beside it.
  void _hurryRemote(Duration freshAfter) {
    _checkRemote(freshAfter);
    if (_checkingRemote == null) {
      unawaited(
        _remoteConnection().then<void>((_) {
          // Live updates may still be trying home.
          if (_usingRemote && _socket.status != SocketStatus.open) {
            unawaited(_reopenSocket());
          }
        }, onError: (Object e) => Log.i('hub', 'no session yet: $e')),
      );
    }
    _socket.nudge();
    unawaited(_backHome());
  }

  /// The hub's own addresses (home, the VPN) and the helper at once; done
  /// when either answers, or both failed. The helper starts after
  /// [helperAfter], sooner when home can't be reached at all. Home wins
  /// even after the helper did: that session closes, the link goes back.
  Future<void> _race(Duration helperAfter) async {
    final go = _helperGo!;
    await _applyLastRoute();
    if (_disposed) return;
    if (_usingRemote) {
      return _hurryRemote(go.isCompleted ? Duration.zero : helperAfter);
    }
    final took = _clock.stopwatch()..start();
    final done = Completer<void>();
    var homeFailed = false;
    var helperFailed = false;
    var impostor = false;
    var won = false;
    void win() {
      won = true;
      if (!done.isCompleted) done.complete();
    }

    void neither() {
      if (homeFailed && helperFailed && !done.isCompleted) done.complete();
    }

    unawaited(() async {
      final r = await probeHub(
        _hub.orderedAddresses,
        (a, {token}) => _clientFor(a),
        timeout: lanCheckTimeout,
        preferred: (a) => !_hub.isVpn(a),
      );
      final found = r.valueOrNull;
      if (_disposed) return done.isCompleted ? null : done.complete();
      if (found == null) {
        homeFailed = true;
        // Something else answered with another certificate: never a reason
        // to go around it.
        impostor = r.failureOrNull?.kind == FailureKind.pinMismatch;
        if (!go.isCompleted) go.complete();
        return neither();
      }
      final late = done.isCompleted;
      // The VPN is no better than a helper that's already up.
      if (late && _hub.isVpn(found.$1)) return;
      final ms = took.elapsedMilliseconds;
      Log.i('hub', 'home answered ${late ? 'after the helper ' : ''}in $ms ms');
      final moved = _takeHome(found);
      if (late || (moved && _socket.status == SocketStatus.open)) {
        unawaited(_reopenSocket());
      } else {
        _socket.nudge();
      }
      win();
    }());
    final turn = Timer(helperAfter, () {
      if (!go.isCompleted) go.complete();
    });
    unawaited(() async {
      await go.future;
      if (done.isCompleted) return;
      if (_disposed || impostor) {
        helperFailed = true;
        return neither();
      }
      final home = _homeEpoch;
      try {
        await _remoteConnection();
        // Home answered first: the session isn't needed ([_adopt]).
        if (home != _homeEpoch || _disposed) return;
        final ms = took.elapsedMilliseconds;
        Log.i('hub', 'the helper answered first, in $ms ms');
        unawaited(_reopenSocket());
        win();
      } on Object catch (e) {
        Log.i('hub', 'no helper: $e');
        helperFailed = true;
        neither();
      }
    }());
    await done.future;
    turn.cancel();
    // The link looked open, and nothing answers: it's dead.
    if (!won && _socket.status == SocketStatus.open) {
      unawaited(_reopenSocket());
    }
  }

  @override
  void nudge() {
    if (route == HubRoute.lan) {
      _socket.nudge();
      return;
    }
    // Away (VPN or helper): try the LAN again, as this is often when the
    // phone got home (the app came back, the camera grid came back). The
    // working session stays until the LAN answers: tearing it down first
    // stalled every request, a PTZ stop too, for about a second each time
    // the grid came back (2026-10-10). One that went quiet is checked.
    if (_usingRemote) _checkRemote(HubRepository.homeHeadStart);
    _socket.nudge();
    unawaited(_backHome());
  }

  @override
  void networkChanged() {
    if (_disposed) return;
    if (_usingRemote) {
      // The old network's path is gone with it, however lately it worked.
      _checkRemote(HubRepository.homeHeadStart, quiet: _sinceChange);
    }
    // Loopback (the hub inside the app) doesn't change with the network;
    // away, home is tried as when the app comes back.
    if (onDevice || route != HubRoute.lan) {
      nudge();
      return;
    }
    if (_socket.status != SocketStatus.open) {
      _socket.nudge();
      return;
    }
    if (_hurrying != null || _heardHomeWithin(_sinceChange)) return;
    if (_canRemote) {
      _startRace(HubRepository.homeHeadStart);
    } else {
      unawaited(_checkLan());
    }
  }

  /// When the hub was last heard on its own address (an answer, or a frame
  /// on the socket).
  DateTime? _homeHeardAt;

  void _heardSocket() {
    if (!_usingRemote) _homeHeardAt = _clock.now();
  }

  bool _heardHomeWithin(Duration d) {
    final at = _homeHeardAt;
    return at != null && _clock.now().difference(at) < d;
  }

  Future<void>? _checkingLan;

  /// On the home network with the link open and no helper, after the network
  /// changed: does the hub still answer there? A phone that left the Wi-Fi
  /// keeps a dead socket until two pings are missed (40 s); reconnecting now
  /// tries the other addresses at once. With a helper, [_race] does it.
  Future<void> _checkLan() => _checkingLan ??= () async {
    try {
      final r = await probeHub(
        [_address],
        (a, {token}) => _clientFor(a),
        timeout: lanCheckTimeout,
      );
      if (r.isOk || _disposed) return;
      Log.i('hub', 'no answer at $_address since the network changed');
      await _reopenSocket();
    } finally {
      _checkingLan = null;
    }
  }();

  /// How long the hub's address gets to answer after a network change.
  static const lanCheckTimeout = Duration(seconds: 3);

  Future<void>? _checkingHome;

  Future<void> _backHome() => _checkingHome ??= () async {
    try {
      final home = _hub.orderedAddresses.where((a) => !_hub.isVpn(a));
      if (home.isEmpty) return;
      final r = await probeHub(
        home.toList(),
        (a, {token}) => _clientFor(a),
        timeout: lanCheckTimeout,
      );
      final found = r.valueOrNull;
      if (found == null || _disposed) return;
      // Home answers: reads go there again, the socket too.
      _takeHome(found);
      await _reopenSocket();
    } finally {
      _checkingHome = null;
    }
  }();

  /// The hub answered at [found]: that's the route. True when it's another
  /// address than before.
  bool _takeHome((HubAddress, HubInfo) found) {
    _learn(found.$2);
    _lanAt = _homeHeardAt = _clock.now();
    _leaveRemote();
    if (found.$1 == _address) return false;
    _address = found.$1;
    _client.close();
    _client = _newClient(_address);
    onAddressChanged?.call(_address);
    return true;
  }

  /// Finds the address that answers now; true when it changed.
  Future<bool> _relocate() => _relocating ??= () async {
    try {
      _relocateFailure = null;
      if (onDevice || _hub.orderedAddresses.length < 2) return false;
      final r = await probeHub(
        _hub.orderedAddresses,
        (a, {token}) => _clientFor(a),
        preferred: (a) => !_hub.isVpn(a),
      );
      final found = r.valueOrNull;
      _relocateFailure = r.failureOrNull;
      if (found != null) _learn(found.$2);
      if (found == null || found.$1 == _address) return false;
      Log.i('hub', 'hub moved to ${found.$1}');
      _address = found.$1;
      _client.close();
      _client = _newClient(_address);
      onAddressChanged?.call(_address);
      _socket.nudge();
      return true;
    } finally {
      _relocating = null;
    }
  }();

  Future<Result<T>> _call<T>(
    Future<Result<T>> Function(HubClient c) request, {
    bool retry = false,
  }) async {
    await _applyLastRoute();
    Result<T>? early;
    if (_hurrying case final race?) {
      if (retry) {
        early = await _homeDuring(race, request);
      } else {
        await race;
      }
    }
    final remoteFirst = _usingRemote && early == null;
    final session = _remote;
    final ups = _linkUps;
    var r = early ?? await request(_usingRemote ? _remoteApi : _client);
    // Its session was replaced under it (the hub had ended it while the
    // phone slept): a read goes again on the new one.
    if (retry &&
        remoteFirst &&
        session != null &&
        r.failureOrNull?.kind == FailureKind.offline) {
      final now = _remote;
      if (now != null && !identical(now, session) && !now.isClosed) {
        r = await request(_remoteApi);
      }
    }
    // The hub on this phone stopped answering: restarted, the request
    // never reached it, so it can run again.
    if (r.failureOrNull?.kind == FailureKind.offline && await _revived()) {
      r = await request(_client);
    }
    final failure = r.failureOrNull;
    // Only reads can be repeated after an ambiguous network failure. A lost
    // reply to a mutation may still mean it ran (trim, pairing, PTZ, etc.).
    if (retry && failure?.kind == FailureKind.offline && !_usingRemote) {
      if (await _relocate()) {
        r = await request(_client);
      } else if (_relocateFailure?.kind == FailureKind.pinMismatch) {
        r = Err(_relocateFailure!);
      }
      if (r.failureOrNull?.kind == FailureKind.offline && _canRemote) {
        r = await request(_remoteApi);
      }
    } else if (retry &&
        failure?.kind == FailureKind.offline &&
        remoteFirst &&
        _cache != null) {
      // Through the helper first (it worked last, ADR 0120) and it didn't
      // answer: home, as before.
      r = await request(_client);
      if (r.failureOrNull?.kind == FailureKind.offline && await _relocate()) {
        r = await request(_client);
      }
      if (r.isOk) {
        _leaveRemote();
        _socket.nudge();
      }
    }
    return _settle(r, ups);
  }

  /// A read while home and the helper race: at home it needn't wait for
  /// the race, so it's asked there at once. Null when the helper won, or
  /// home moved to another address: then it's asked again there.
  Future<Result<T>?> _homeDuring<T>(
    Future<void> race,
    Future<Result<T>> Function(HubClient c) request,
  ) async {
    final home = _client;
    final lan = request(home);
    await Future.any([
      race,
      lan.then((r) async {
        if (!r.isOk) await race;
      }),
    ]);
    return _usingRemote || !identical(home, _client) ? null : await lan;
  }

  /// The link and the kept route after an answer (or none). [ups]: how often
  /// the link had come up when it was asked. One that failed on the way the
  /// link had before (home's timeout, after the helper's session was up) says
  /// nothing about the link now.
  Result<T> _settle<T>(Result<T> r, int ups) {
    switch (r.failureOrNull?.kind) {
      case FailureKind.unauthorized:
        _link = HubLink.unauthorized;
        _emit(const LinkChanged(HubLink.unauthorized));
        onUnauthorized?.call();
      case FailureKind.offline:
        if (ups == _linkUps) _setLink(HubLink.offline);
      case null:
        if (_link == HubLink.offline) {
          final live = _socket.status == SocketStatus.open;
          _setLink(live ? HubLink.online : HubLink.connecting);
        }
        if (!_usingRemote) _lanAt = _homeHeardAt = _clock.now();
        _reached();
      case FailureKind.forbidden ||
          FailureKind.outsideHours ||
          FailureKind.relayLimit ||
          FailureKind.notFound ||
          FailureKind.invalidRequest ||
          FailureKind.pairingCodeInvalid ||
          FailureKind.cameraOffline ||
          FailureKind.cameraAuthFailed ||
          FailureKind.unsupported ||
          FailureKind.rateLimited ||
          FailureKind.clipRecording ||
          FailureKind.pinMismatch ||
          FailureKind.invalidLink ||
          FailureKind.hubMismatch ||
          FailureKind.server ||
          FailureKind.unknown:
        break;
    }
    return r;
  }

  /// When the home network last answered; null when it hasn't.
  DateTime? _lanAt;

  /// The home network answered this recently: it's tried alone, as before.
  static const lanFresh = Duration(seconds: 10);

  /// Home and the helper are both worth a try: the link isn't up, the
  /// helper isn't already the route and home hasn't answered lately.
  bool get _bothRoutes {
    if (_disposed || onDevice || _usingRemote || !_canRemote) return false;
    if (_link == HubLink.online) return false;
    final lan = _lanAt;
    return lan == null || _clock.now().difference(lan) >= lanFresh;
  }

  /// A request that can't wait out the home network's timeout (the live
  /// view opened from a ring away from home): sent home as before and, while
  /// the link is down, through the helper the moment its session is up;
  /// the first answer is kept. Home still wins when it answers: the helper's
  /// session is closed then. A success from home after the helper's answer
  /// is undone with [undo], so the hub keeps one session, not two.
  Future<Result<T>> _eitherRoute<T>(
    Future<Result<T>> Function(HubClient c) request, {
    required Future<void> Function(HubClient c, T late) undo,
  }) async {
    await _applyLastRoute();
    if (_hurrying case final race?) await race;
    if (!_bothRoutes) return await _call(request);
    final home = _client;
    final ups = _linkUps;
    final lan = request(home);
    final epoch = _homeEpoch;
    final helper = _remoteConnection();
    final first = Completer<bool>(); // true: the helper's session is up
    var helperWon = false;
    var lanDone = false;
    var helperFailed = false;
    unawaited(
      lan.then((r) {
        lanDone = true;
        if (first.isCompleted) return;
        // Home didn't answer: wait for the helper, unless it failed too.
        if (r.failureOrNull?.kind == FailureKind.offline && !helperFailed) {
          return;
        }
        first.complete(false);
      }),
    );
    unawaited(
      helper.then(
        (session) async {
          if (!first.isCompleted) {
            helperWon = true;
            first.complete(true);
            return;
          }
          // Home answered first: this session isn't needed.
          if (helperWon || _disposed || epoch != _homeEpoch) return;
          if (identical(_remote, session)) _leaveRemote();
        },
        onError: (Object e) {
          helperFailed = true;
          Log.i('hub', 'the helper did not answer either: $e');
          if (lanDone && !first.isCompleted) first.complete(false);
        },
      ),
    );
    if (!await first.future) return _settle(await lan, ups);
    Log.i('hub', 'the helper answered before home: asking there');
    unawaited(
      lan.then((r) async {
        final late = r.valueOrNull;
        if (late == null || _disposed) return;
        Log.i('hub', 'home answered after the helper: undoing it there');
        await undo(home, late);
      }),
    );
    _socket.nudge();
    return _settle(await request(_remoteApi), _linkUps);
  }

  // ---- Reads this phone keeps (ADR 0120) ------------------------------------

  /// What this phone keeps of the hub's reads; null for the hub inside
  /// this app (loopback is fast) and where nothing is kept.
  final HubReadCache? _cache;

  /// With nothing kept, how long a read waits before the screen shows the
  /// hub out of reach (rule 1). The answer still lands in the cache when it
  /// comes, and the screen loads again ([ReadsRefreshed]).
  static const offlineAfter = Duration(seconds: 5);

  /// A kept read younger than this isn't asked again (a screen loading
  /// again after [ReadsRefreshed] takes it as is).
  static const revalidateAfter = Duration(seconds: 5);

  final _inflight = <String, Future<Result<Json>>>{};
  DateTime? _staleSince;
  var _refreshQueued = false;
  Future<void>? _lastRouteApplied;
  bool _warming = false;

  @override
  DateTime? get staleSince => _staleSince;

  DateTime? _lastSeen;

  @override
  DateTime? get lastSeen {
    final seen = _lastSeen;
    final kept = _cache?.newest;
    if (seen == null || kept == null) return seen ?? kept;
    return seen.isAfter(kept) ? seen : kept;
  }

  /// The route that worked last, read once: through the helper first when
  /// it was the helper, home checked in the background.
  Future<void> _applyLastRoute() => _lastRouteApplied ??= () async {
    final cache = _cache;
    if (cache == null) return;
    await cache.ready;
    if (cache.lastRoute != LastRoute.remote || !_canRemote || _disposed) {
      return;
    }
    Log.i('hub', 'last reached through the helper: asking there first');
    _usingRemote = true;
    unawaited(_backHome());
  }();

  /// The hub answered: remember how, and the screens' copy is current.
  void _reached() {
    _lastSeen = _clock.now();
    final cache = _cache;
    if (cache == null) return;
    cache.lastRoute = _usingRemote ? LastRoute.remote : LastRoute.lan;
    _setStale(null);
  }

  void _setStale(DateTime? at) {
    if (at == _staleSince) return;
    _staleSince = at;
    _emit(StaleChanged(at));
  }

  /// A kept read from [at] is on screen and the hub doesn't answer.
  void _markStale(DateTime at) {
    final since = _staleSince;
    _setStale(since == null || at.isBefore(since) ? at : since);
  }

  void _queueRefreshed() {
    if (_refreshQueued) return;
    _refreshQueued = true;
    scheduleMicrotask(() {
      _refreshQueued = false;
      if (!_disposed) _emit(const ReadsRefreshed());
    });
  }

  static T? _decodeOrNull<T>(T Function(Json) decode, Json body) {
    try {
      return decode(body);
    } on Object catch (e) {
      Log.d('cache', 'kept read no longer decodes: $e');
      return null;
    }
  }

  /// A read the cache serves (ADR 0120): what this phone kept, at once,
  /// asked again in the background; with nothing kept, the hub's answer,
  /// or offline after [offlineAfter] while the link isn't up. [onValue]
  /// sees every value, kept or fresh (the hub's addresses).
  Future<Result<T>> _read<T>(
    String path,
    T Function(Json json) decode, {
    Map<String, dynamic>? query,
    Duration? receiveTimeout,
    void Function(T value)? onValue,
  }) async {
    final cache = _cache;
    if (cache == null) {
      final r = await _call(
        (c) =>
            c.get(path, decode, query: query, receiveTimeout: receiveTimeout),
        retry: true,
      );
      if (r.valueOrNull case final v?) onValue?.call(v);
      return r;
    }
    await cache.ready;
    final key = HubReadCache.keyOf(path, query);
    void fresh(Json body) {
      if (onValue == null) return;
      if (_decodeOrNull(decode, body) case final v?) onValue(v);
    }

    Future<Result<Json>> fetch() =>
        _fetch(cache, key, path, query, receiveTimeout, fresh);

    final hit = cache.get(key);
    if (hit != null) {
      final value = _decodeOrNull(decode, hit.body);
      if (value != null) {
        final age = _clock.now().difference(hit.at);
        if (hit.stale || age >= revalidateAfter || age.isNegative) {
          unawaited(fetch());
        }
        if (_link == HubLink.offline) _markStale(hit.at);
        onValue?.call(value);
        return Ok(value);
      }
      cache.drop(key);
    }
    final pending = fetch();
    Result<Json> r;
    if (_link == HubLink.online) {
      r = await pending;
    } else {
      var late = false;
      r = await pending.timeout(
        offlineAfter,
        onTimeout: () {
          late = true;
          // No answer while the link isn't up: say so (ADR 0121).
          if (_link != HubLink.online) _setLink(HubLink.offline);
          return const Err(AppFailure(FailureKind.offline, code: 'slow'));
        },
      );
      if (late) {
        // It may still come: the screen loads again from the cache then.
        unawaited(
          pending.then((r) {
            if (r.isOk) _queueRefreshed();
          }),
        );
      }
    }
    return _decoded(r, decode);
  }

  static Result<T> _decoded<T>(Result<Json> r, T Function(Json) decode) =>
      switch (r) {
        Ok(:final value) => switch (_decodeOrNull(decode, value)) {
          final v? => Ok(v),
          null => const Err(
            AppFailure(FailureKind.server, code: 'bad_response'),
          ),
        },
        Err(:final failure) => Err(failure),
      };

  /// Asks the hub for [key] once at a time, keeps the answer (unless a
  /// write went out meanwhile) and says when it changed.
  Future<Result<Json>> _fetch(
    HubReadCache cache,
    String key,
    String path,
    Map<String, dynamic>? query,
    Duration? receiveTimeout,
    void Function(Json body) fresh,
  ) => _inflight[key] ??= () async {
    try {
      final writes = cache.writes;
      final r = await _call(
        (c) => c.get<Json>(
          path,
          (j) => j,
          query: query,
          receiveTimeout: receiveTimeout,
        ),
        retry: true,
      );
      if (_disposed) return r;
      final kept = cache.peek(key);
      switch (r) {
        case Ok(:final value):
          if (cache.writes == writes) {
            cache.put(key, value);
          } else {
            cache.drop(key);
          }
          fresh(value);
          if (kept != null && jsonEncode(kept.body) != jsonEncode(value)) {
            _queueRefreshed();
          }
        case Err(:final failure):
          switch (failure.kind) {
            case FailureKind.offline:
              if (kept != null) _markStale(kept.at);
            // Gone or no longer this device's to see: not shown again.
            case FailureKind.notFound ||
                FailureKind.forbidden ||
                FailureKind.unauthorized ||
                FailureKind.outsideHours:
              if (kept != null) {
                cache.drop(key);
                _queueRefreshed();
              }
            case _:
              break;
          }
      }
      return r;
    } finally {
      unawaited(_inflight.remove(key));
    }
  }();

  /// A write to the hub drops the kept reads it changes, before it goes
  /// and again once answered (a read asked meanwhile may be from before).
  HubClient _watchWrites(HubClient client) {
    final cache = _cache;
    if (cache == null) return client;
    bool write(RequestOptions o) => o.method.toUpperCase() != 'GET';
    client.dio.interceptors.add(
      InterceptorsWrapper(
        onRequest: (o, h) {
          if (write(o)) cache.wrote(o.path);
          h.next(o);
        },
        onResponse: (res, h) {
          if (write(res.requestOptions)) cache.wrote(res.requestOptions.path);
          h.next(res);
        },
        onError: (e, h) {
          if (write(e.requestOptions)) cache.wrote(e.requestOptions.path);
          h.next(e);
        },
      ),
    );
    return client;
  }

  HubClient _newClient(HubAddress address) =>
      _watchWrites(_clientFor(address, token: _token));

  /// Which kept reads a socket message makes old.
  static List<String>? _changedBy(WsMessage m) => switch (m) {
    WsCamera() => const ['cameras', 'hub'],
    WsEvent() || WsRing() => const ['events'],
    WsMode() => const ['mode', 'hub'],
    WsClip() ||
    WsClipDeleted() ||
    WsRecordingStopped() => const ['clips', 'events', 'storage'],
    WsGroups() || WsAccess() => const ['groups', 'cameras', 'devices'],
    WsPairRequest() || WsPairRequestClosed() => const ['devices'],
    WsPing() || WsUnknown() => null,
  };

  /// After connecting: the reads most screens open, kept for next time.
  Future<void> _warm() async {
    if (_cache == null || _warming || _disposed) return;
    _warming = true;
    try {
      await Future.wait([hub(), cameras(), devices(), mode()]);
    } finally {
      _warming = false;
    }
  }

  String _camera(String id) => '/v1/cameras/${Uri.encodeComponent(id)}';

  @override
  Future<Result<HubInfo>> hub() =>
      _read('/v1/hub', HubInfo.fromJson, onValue: _learn);

  @override
  Future<Result<HubInfo>> renameHub(String name) =>
      _call((c) => c.patch('/v1/hub', {'name': name}, HubInfo.fromJson));

  @override
  Future<Result<List<Camera>>> cameras() =>
      _read('/v1/cameras', (j) => CameraList.fromJson(j).cameras);

  @override
  Future<Result<Camera>> camera(String id) =>
      _read(_camera(id), Camera.fromJson);

  @override
  Future<Result<CameraSettings>> cameraSettings(String id, String section) =>
      _call(
        (c) => c.get(
          '${_camera(id)}/settings/${Uri.encodeComponent(section)}',
          CameraSettings.fromJson,
        ),
        retry: true,
      );

  @override
  Future<Result<CameraSettings>> setCameraSetting(
    String id,
    String section,
    SettingPatch patch,
  ) => _call(
    (c) => c.patch(
      '${_camera(id)}/settings/${Uri.encodeComponent(section)}',
      patch.toJson(),
      CameraSettings.fromJson,
    ),
  );

  // -------------------------------------- detection settings, privacy masks
  // The hub reads (and writes, then reads back) the camera over its slow
  // HTTPS API: up to 14 s a read, 28 s a write.

  @override
  Future<Result<DetectionSettings>> detection(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/detection',
      DetectionSettings.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<DetectionSettings>> setDetection(
    String cameraId,
    DetectionPatch patch,
  ) => _call(
    (c) => c.put(
      '${_camera(cameraId)}/detection',
      patch.toJson(),
      DetectionSettings.fromJson,
      receiveTimeout: const Duration(seconds: 35),
    ),
  );

  @override
  Future<Result<PrivacyMasks>> privacyMasks(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/privacy-masks',
      PrivacyMasks.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<PrivacyMasks>> setPrivacyMasks(
    String cameraId,
    PrivacyMasksPatch patch,
  ) => _call(
    (c) => c.put(
      '${_camera(cameraId)}/privacy-masks',
      patch.toJson(),
      PrivacyMasks.fromJson,
      receiveTimeout: const Duration(seconds: 35),
    ),
  );

  @override
  Future<Result<HubZones>> hubZones(String cameraId) => _call(
    (c) => c.get('${_camera(cameraId)}/hub-zones', HubZones.fromJson),
    retry: true,
  );

  @override
  Future<Result<HubZones>> setHubZones(String cameraId, HubZonesPatch patch) =>
      _call(
        (c) => c.put(
          '${_camera(cameraId)}/hub-zones',
          patch.toJson(),
          HubZones.fromJson,
        ),
      );

  // ------------------------------------------ email alerts and FTP uploads
  // The camera's over its slow HTTPS API like detection; a test waits as
  // long as the camera tries the server (the hub gives it 70 s).

  @override
  Future<Result<CameraEmail>> cameraEmail(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/email',
      CameraEmail.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<CameraEmail>> setCameraEmail(
    String cameraId,
    CameraEmailPatch patch,
  ) => _call(
    (c) => c.put(
      '${_camera(cameraId)}/email',
      patch.toJson(),
      CameraEmail.fromJson,
      receiveTimeout: const Duration(seconds: 35),
    ),
  );

  @override
  Future<Result<TestOutcome>> testCameraEmail(String cameraId) => _call(
    (c) => c.post(
      '${_camera(cameraId)}/email/test',
      null,
      TestOutcome.fromJson,
      receiveTimeout: const Duration(seconds: 75),
    ),
  );

  @override
  Future<Result<CameraFtp>> cameraFtp(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/ftp',
      CameraFtp.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<CameraFtp>> setCameraFtp(
    String cameraId,
    CameraFtpPatch patch,
  ) => _call(
    (c) => c.put(
      '${_camera(cameraId)}/ftp',
      patch.toJson(),
      CameraFtp.fromJson,
      receiveTimeout: const Duration(seconds: 35),
    ),
  );

  @override
  Future<Result<TestOutcome>> testCameraFtp(String cameraId) => _call(
    (c) => c.post(
      '${_camera(cameraId)}/ftp/test',
      null,
      TestOutcome.fromJson,
      receiveTimeout: const Duration(seconds: 75),
    ),
  );

  @override
  Future<Result<HubEmail>> hubEmail() =>
      _call((c) => c.get('/v1/hub/email', HubEmail.fromJson), retry: true);

  @override
  Future<Result<HubEmail>> setHubEmail(HubEmailRequest request) =>
      _call((c) => c.put('/v1/hub/email', request.toJson(), HubEmail.fromJson));

  @override
  Future<Result<TestOutcome>> testHubEmail() => _call(
    (c) => c.post(
      '/v1/hub/email/test',
      null,
      TestOutcome.fromJson,
      receiveTimeout: const Duration(seconds: 75),
    ),
  );

  // ---- PTZ presets, guard, patrol, calibration; siren and light settings
  // (2026-10-17). Reads over the camera's HTTPS API (≤ 14 s on the hub),
  // writes read back (≤ 28 s); a rename turns the camera first (≤ 56 s).

  @override
  Future<Result<PtzPresets>> ptzPresets(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/ptz/presets',
      PtzPresets.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<PtzPreset>> savePtzPreset(String cameraId, String name) =>
      _call(
        (c) => c.post(
          '${_camera(cameraId)}/ptz/presets',
          PresetRequest(name).toJson(),
          PtzPreset.fromJson,
          receiveTimeout: const Duration(seconds: 35),
        ),
      );

  @override
  Future<Result<PtzPreset>> renamePtzPreset(
    String cameraId,
    int presetId,
    String name,
  ) => _call(
    (c) => c.patch(
      '${_camera(cameraId)}/ptz/presets/$presetId',
      PresetRequest(name).toJson(),
      PtzPreset.fromJson,
      receiveTimeout: const Duration(seconds: 60),
    ),
  );

  @override
  Future<Result<void>> deletePtzPreset(String cameraId, int presetId) => _call(
    (c) => c.send('DELETE', '${_camera(cameraId)}/ptz/presets/$presetId'),
  );

  @override
  Future<Result<PtzGuard>> ptzGuard(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/ptz/guard',
      PtzGuard.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<PtzGuard>> setPtzGuard(String cameraId, GuardPatch patch) =>
      _call(
        (c) => c.put(
          '${_camera(cameraId)}/ptz/guard',
          patch.toJson(),
          PtzGuard.fromJson,
          receiveTimeout: const Duration(seconds: 35),
        ),
      );

  @override
  Future<Result<PtzPatrol>> ptzPatrol(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/ptz/patrol',
      PtzPatrol.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<PtzPatrol>> setPtzPatrol(String cameraId, PatrolPatch patch) =>
      _call(
        (c) => c.put(
          '${_camera(cameraId)}/ptz/patrol',
          patch.toJson(),
          PtzPatrol.fromJson,
          receiveTimeout: const Duration(seconds: 45),
        ),
      );

  @override
  Future<Result<void>> calibratePtz(String cameraId) =>
      _call((c) => c.send('POST', '${_camera(cameraId)}/ptz/calibrate'));

  @override
  Future<Result<SirenSettings>> sirenSettings(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/siren-settings',
      SirenSettings.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<SirenSettings>> setSirenSettings(
    String cameraId,
    SirenPatch patch,
  ) => _call(
    (c) => c.put(
      '${_camera(cameraId)}/siren-settings',
      patch.toJson(),
      SirenSettings.fromJson,
      receiveTimeout: const Duration(seconds: 35),
    ),
  );

  @override
  Future<Result<SoundDetection>> soundDetection(String cameraId) => _call(
    (c) =>
        c.get('${_camera(cameraId)}/sound-detection', SoundDetection.fromJson),
    retry: true,
  );

  @override
  Future<Result<SoundDetection>> setSoundDetection(
    String cameraId,
    SoundDetectionPatch patch,
  ) => _call(
    (c) => c.put(
      '${_camera(cameraId)}/sound-detection',
      patch.toJson(),
      SoundDetection.fromJson,
      // Crying asked for the first time loads the classifier first.
      receiveTimeout: const Duration(seconds: 20),
    ),
  );

  @override
  Future<Result<CameraAi>> cameraAi(String cameraId) => _call(
    (c) => c.get('${_camera(cameraId)}/ai', CameraAi.fromJson),
    retry: true,
  );

  @override
  Future<Result<CameraAi>> setCameraAi(
    String cameraId, {
    required bool on,
    AiDescribe? describe,
  }) => _call(
    (c) => c.put(
      '${_camera(cameraId)}/ai',
      CameraAi(on: on, describe: describe).toJson(),
      CameraAi.fromJson,
    ),
  );

  @override
  Future<Result<LightSettings>> lightSettings(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/light-settings',
      LightSettings.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<LightSettings>> setLightSettings(
    String cameraId,
    LightSettingsPatch patch,
  ) => _call(
    (c) => c.put(
      '${_camera(cameraId)}/light-settings',
      patch.toJson(),
      LightSettings.fromJson,
      receiveTimeout: const Duration(seconds: 35),
    ),
  );

  // ---- The camera's own rules (2026-10-17, ADR 0042). Reads retry; a
  // switch never does (the camera may have taken it).

  @override
  Future<Result<CameraRules>> cameraRules(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/camera-rules',
      CameraRules.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<CameraRules>> setCameraRule(
    String cameraId,
    int ruleId, {
    required bool enabled,
  }) => _call(
    (c) => c.put(
      '${_camera(cameraId)}/camera-rules/$ruleId',
      CameraRulePatch(enabled: enabled).toJson(),
      CameraRules.fromJson,
      receiveTimeout: const Duration(seconds: 35),
    ),
  );

  // ---- media and storage (2026-10-17): the camera's card and sounds.
  // Reads retry; writes never do (the camera may have taken them).

  @override
  Future<Result<CameraCard>> cameraCard(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/card',
      CameraCard.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<CameraCard>> setCameraCard(String cameraId, CardPatch patch) =>
      _call(
        (c) => c.put(
          '${_camera(cameraId)}/card',
          patch.toJson(),
          CameraCard.fromJson,
          receiveTimeout: const Duration(seconds: 35),
        ),
      );

  // Up to 2 minutes to format, a minute more to mount again.
  @override
  Future<Result<CameraCard>> formatCameraCard(
    String cameraId,
    FormatRequest request,
  ) => _call(
    (c) => c.post(
      '${_camera(cameraId)}/card/format',
      request.toJson(),
      CameraCard.fromJson,
      receiveTimeout: const Duration(minutes: 4),
    ),
  );

  @override
  Future<Result<CameraSounds>> cameraSounds(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/sounds',
      CameraSounds.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<CameraSounds>> setCameraSounds(
    String cameraId,
    SoundsPatch patch,
  ) => _call(
    (c) => c.put(
      '${_camera(cameraId)}/sounds',
      patch.toJson(),
      CameraSounds.fromJson,
      receiveTimeout: const Duration(seconds: 35),
    ),
  );

  // ---- the camera's video codec (2026-10-18, ADR 0051). The read
  // retries; the switch never does (the camera may have taken it).

  @override
  Future<Result<CameraCodec>> videoCodec(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/codec',
      CameraCodec.fromJson,
      receiveTimeout: const Duration(seconds: 35),
    ),
    retry: true,
  );

  @override
  Future<Result<CameraCodec>> setVideoCodec(
    String cameraId, {
    String codec = VideoCodecs.h264,
  }) => _call(
    (c) => c.put(
      '${_camera(cameraId)}/codec',
      CodecRequest(codec: codec).toJson(),
      CameraCodec.fromJson,
      // The hub waits up to 56 s for the camera's encoders.
      receiveTimeout: const Duration(seconds: 65),
    ),
  );

  // ---- Camera administration and advanced network (2026-10-17, ADR 0041).
  // Reads retry; writes never do (the camera may have taken them).

  String _user(String cameraId, String name) =>
      '${_camera(cameraId)}/users/${Uri.encodeComponent(name)}';

  @override
  Future<Result<CameraUsers>> cameraUsers(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/users',
      CameraUsers.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<CameraUsers>> addCameraUser(
    String cameraId,
    NewCameraUser user,
  ) => _call(
    (c) => c.post(
      '${_camera(cameraId)}/users',
      user.toJson(),
      CameraUsers.fromJson,
      receiveTimeout: const Duration(seconds: 35),
    ),
  );

  @override
  Future<Result<void>> setCameraUserPassword(
    String cameraId,
    String name,
    String password,
  ) => _call(
    (c) => c.send(
      'PUT',
      '${_user(cameraId, name)}/password',
      body: PasswordRequest(password).toJson(),
    ),
  );

  @override
  Future<Result<CameraUsers>> deleteCameraUser(String cameraId, String name) =>
      _call((c) => c.delete(_user(cameraId, name), CameraUsers.fromJson));

  @override
  Future<Result<CameraUsers>> secureCamera(String cameraId) => _call(
    (c) => c.post(
      '${_camera(cameraId)}/secure',
      null,
      CameraUsers.fromJson,
      // A change, a fresh login and the camera started again.
      receiveTimeout: const Duration(seconds: 90),
    ),
  );

  @override
  Future<Result<CameraTime>> cameraTime(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/time',
      CameraTime.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<CameraTime>> setCameraTime(
    String cameraId,
    CameraTimePatch patch,
  ) => _call(
    (c) => c.put(
      '${_camera(cameraId)}/time',
      patch.toJson(),
      CameraTime.fromJson,
      receiveTimeout: const Duration(seconds: 35),
    ),
  );

  @override
  Future<Result<CameraTime>> syncCameraTime(String cameraId) => _call(
    (c) => c.post(
      '${_camera(cameraId)}/time/sync',
      null,
      CameraTime.fromJson,
      receiveTimeout: const Duration(seconds: 35),
    ),
  );

  @override
  Future<Result<Firmware>> firmware(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/firmware',
      Firmware.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<FirmwareCheck>> checkFirmware(String cameraId) => _call(
    (c) => c.post(
      '${_camera(cameraId)}/firmware/check',
      null,
      FirmwareCheck.fromJson,
      receiveTimeout: const Duration(seconds: 50),
    ),
  );

  @override
  Future<Result<Firmware>> installFirmware(
    String cameraId,
    String name,
    Uint8List file,
  ) => _call(
    (c) => c.postBytes(
      '${_camera(cameraId)}/firmware',
      file,
      Firmware.fromJson,
      query: {'name': name},
      headers: const {'X-Camstead-Confirm': 'install'},
    ),
  );

  @override
  Future<Result<void>> restartCamera(String cameraId) =>
      _call((c) => c.send('POST', '${_camera(cameraId)}/restart'));

  @override
  Future<Result<void>> factoryResetCamera(String cameraId) => _call(
    (c) => c.send(
      'POST',
      '${_camera(cameraId)}/factory-reset',
      body: FactoryResetRequest(cameraId).toJson(),
    ),
  );

  @override
  Future<Result<NetworkSettings>> cameraNetwork(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/network',
      NetworkSettings.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<NetworkSettings>> setCameraNetwork(
    String cameraId,
    NetworkPatch patch,
  ) => _call(
    (c) => c.put(
      '${_camera(cameraId)}/network',
      patch.toJson(),
      NetworkSettings.fromJson,
      receiveTimeout: const Duration(seconds: 60),
    ),
  );

  @override
  Future<Result<NetworkMove>> locateCamera(String cameraId) => _call(
    (c) => c.post('${_camera(cameraId)}/locate', null, NetworkMove.fromJson),
  );

  // ---- The camera's Wi-Fi (2026-10-18, ADR 0045).

  @override
  Future<Result<CameraWifi>> cameraWifi(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/wifi',
      CameraWifi.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<WifiNetworks>> cameraWifiNetworks(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/wifi/networks',
      WifiNetworks.fromJson,
      receiveTimeout: const Duration(seconds: 45),
    ),
    retry: true,
  );

  /// Never repeated: the camera's own test can take a minute, and a lost
  /// answer may mean it switched.
  @override
  Future<Result<CameraWifi>> changeCameraWifi(
    String cameraId,
    WifiChange change,
  ) => _call(
    (c) => c.put(
      '${_camera(cameraId)}/wifi',
      change.toJson(),
      CameraWifi.fromJson,
      receiveTimeout: const Duration(seconds: 100),
    ),
  );

  // ---- Camera time from the hub (2026-10-17, ADR 0043).

  /// An older hub has no `/v1/hub/time`: its 404 is "unsupported".
  static Result<HubTime> _hubTimeOf(Result<HubTime> r) =>
      r.failureOrNull?.kind == FailureKind.notFound
      ? const Err(AppFailure(FailureKind.unsupported, code: 'unsupported'))
      : r;

  @override
  Future<Result<HubTime>> hubTime() async => _hubTimeOf(
    await _call((c) => c.get('/v1/hub/time', HubTime.fromJson), retry: true),
  );

  @override
  Future<Result<HubTime>> setHubTime(HubTimePatch patch) async => _hubTimeOf(
    await _call((c) => c.put('/v1/hub/time', patch.toJson(), HubTime.fromJson)),
  );

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) => _call(
    (c) => c.post(
      '/v1/cameras',
      request.toJson(),
      Camera.fromJson,
      // The hub signs in to the camera first; a busy one takes a while.
      receiveTimeout: const Duration(seconds: 45),
    ),
  );

  @override
  Future<Result<Camera>> renameCamera(String id, String name) =>
      _call((c) => c.patch(_camera(id), {'name': name}, Camera.fromJson));

  @override
  Future<Result<Camera>> acceptCertificate(String id, String fingerprint) =>
      _call(
        (c) => c.post(
          '${_camera(id)}/certificate',
          CertificateAccept(fingerprint).toJson(),
          Camera.fromJson,
        ),
      );

  @override
  Future<Result<Camera>> setCameraPassword(
    String id,
    String password, {
    String? cloudPassword,
    String? makerCode,
    OAuthSignIn? oauth,
    MakerApiKey? makerKey,
  }) => _call(
    (c) => c.put(
      '${_camera(id)}/password',
      CameraPasswordRequest(
        password,
        cloudPassword: cloudPassword,
        makerCode: makerCode,
        oauth: oauth,
        makerKey: makerKey,
      ).toJson(),
      Camera.fromJson,
      // A fresh login to the camera (up to 30 s on the hub).
      receiveTimeout: const Duration(seconds: 35),
    ),
  );

  @override
  Future<Result<Camera>> setCloudVideo(String id, {required bool on}) => _call(
    (c) => c.put(
      '${_camera(id)}/cloud-video',
      CloudVideoRequest(on: on).toJson(),
      Camera.fromJson,
    ),
  );

  @override
  Future<Result<void>> removeCamera(String id) async {
    final r = await _call((c) => c.send('DELETE', _camera(id)));
    if (r.isOk) _emit(CameraRemoved(id));
    return r;
  }

  @override
  Future<Result<List<DiscoveredDevice>>> discover() => _call(
    (c) => c.get('/v1/discovery', (j) => DiscoveryResponse.fromJson(j).devices),
    retry: true,
  );

  @override
  Future<Result<CatalogResponse>> catalog() =>
      _call((c) => c.get('/v1/catalog', CatalogResponse.fromJson), retry: true);

  @override
  Future<Result<Uint8List>> snapshot(
    String cameraId, {
    String stream = 'sub',
  }) => _call(
    (c) => c.bytes('${_camera(cameraId)}/snapshot', query: {'stream': stream}),
    retry: true,
  );

  @override
  Future<Result<void>> ptz(String cameraId, PtzRequest request) => _call(
    (c) => c.send('POST', '${_camera(cameraId)}/ptz', body: request.toJson()),
  );

  @override
  Future<Result<void>> siren(String cameraId, SirenRequest request) => _call(
    (c) => c.send('POST', '${_camera(cameraId)}/siren', body: request.toJson()),
  );

  @override
  Future<Result<LightState>> light(String cameraId) => _call(
    (c) => c.get('${_camera(cameraId)}/light', LightState.fromJson),
    retry: true,
  );

  @override
  Future<Result<LightState>> setLight(String cameraId, LightRequest request) =>
      _call(
        (c) => c.put(
          '${_camera(cameraId)}/light',
          request.toJson(),
          LightState.fromJson,
        ),
      );

  @override
  Future<Result<Camera>> setPrivacy(String cameraId, {required bool on}) =>
      _call(
        (c) => c.put(
          '${_camera(cameraId)}/privacy',
          PrivacyRequest(on: on).toJson(),
          Camera.fromJson,
        ),
      );

  @override
  Future<Result<LiveAnswer>> startLive(String cameraId, LiveOffer offer) {
    Future<Result<LiveAnswer>> request(HubClient c) => c.post(
      '${_camera(cameraId)}/live',
      offer.toJson(),
      LiveAnswer.fromJson,
    );
    // An offer gathered for home only (no STUN or relay candidate) can't
    // connect from away: it goes home, as before.
    if (!hasCandidate(offer.sdp, 'srflx') &&
        !hasCandidate(offer.sdp, 'relay')) {
      return _call(request);
    }
    return _eitherRoute(
      request,
      // The session home made after the helper's answer is ended there.
      undo: (c, late) =>
          c.send('DELETE', '/v1/live/${Uri.encodeComponent(late.sessionId)}'),
    );
  }

  @override
  Future<Result<void>> stopLive(String sessionId) => _call(
    (c) => c.send('DELETE', '/v1/live/${Uri.encodeComponent(sessionId)}'),
  );

  @override
  Future<Result<void>> startTalk(String sessionId) => _call(
    (c) => c.send('POST', '/v1/live/${Uri.encodeComponent(sessionId)}/talk'),
  );
  @override
  Future<Result<void>> keepTalkAlive(String sessionId) => _call(
    (c) => c.send('PUT', '/v1/live/${Uri.encodeComponent(sessionId)}/talk'),
  );
  @override
  Future<Result<void>> stopTalk(String sessionId) => _call(
    (c) => c.send('DELETE', '/v1/live/${Uri.encodeComponent(sessionId)}/talk'),
  );

  @override
  Future<Result<ManualRecording>> recording(String cameraId) => _call(
    (c) => c.get('${_camera(cameraId)}/recording', ManualRecording.fromJson),
    retry: true,
  );
  @override
  Future<Result<ManualRecording>> startRecording(
    String cameraId,
    String stream,
  ) => _call(
    (c) => c.post(
      '${_camera(cameraId)}/recording',
      ManualRecordRequest(stream).toJson(),
      ManualRecording.fromJson,
    ),
  );
  @override
  Future<Result<ManualRecording>> stopRecording(
    String cameraId,
    String clipId,
  ) => _call(
    (c) => c.delete(
      '${_camera(cameraId)}/recording/${Uri.encodeComponent(clipId)}',
      ManualRecording.fromJson,
    ),
  );

  @override
  Future<Result<EventCounts>> eventCounts({DateTime? since, DateTime? until}) =>
      _call(
        (c) => c.get(
          '/v1/events/counts',
          EventCounts.fromJson,
          query: {
            'since': ?formatTimeOrNull(since),
            'until': ?formatTimeOrNull(until),
          },
        ),
        retry: true,
      );

  @override
  Future<Result<EventPage>> events({
    String? cameraId,
    String? kind,
    String? before,
    int limit = 50,
  }) {
    final query = <String, dynamic>{
      'cameraId': ?cameraId,
      'kind': ?kind,
      'before': ?before,
      'limit': limit,
    };
    // The first page is kept (ADR 0120); older ones are asked for.
    if (before == null) {
      return _read('/v1/events', EventPage.fromJson, query: query);
    }
    return _call(
      (c) => c.get('/v1/events', EventPage.fromJson, query: query),
      retry: true,
    );
  }

  @override
  Future<Result<EventSearch>> searchEvents(
    String words, {
    String? cameraId,
    int limit = 50,
  }) => _call(
    (c) => c.get(
      '/v1/events/search',
      EventSearch.fromJson,
      query: {'q': words, 'cameraId': ?cameraId, 'limit': limit},
    ),
    retry: true,
  );

  @override
  Future<Result<AiStatus>> ai() => _read('/v1/ai', AiStatus.fromJson);

  @override
  Future<Result<AiStatus>> setAi(AiPatch patch) =>
      _call((c) => c.put('/v1/ai', patch.toJson(), AiStatus.fromJson));

  @override
  Future<Result<CloudAiSwitch>> cloudAi() =>
      _call((c) => c.get('/v1/ai/cloud', CloudAiSwitch.fromJson), retry: true);

  @override
  Future<Result<CloudAiSwitch>> setCloudAi({required bool on}) => _call(
    (c) => c.put(
      '/v1/ai/cloud',
      CloudAiSwitch(on: on).toJson(),
      CloudAiSwitch.fromJson,
    ),
  );

  @override
  Future<Result<HubEvent>> event(String eventId) => _call(
    (c) =>
        c.get('/v1/events/${Uri.encodeComponent(eventId)}', HubEvent.fromJson),
    retry: true,
  );

  @override
  Future<Result<Uint8List>> eventSnapshot(String eventId) => _call(
    (c) => c.bytes('/v1/events/${Uri.encodeComponent(eventId)}/snapshot'),
    retry: true,
  );

  @override
  Future<Result<ClipSource>> eventClip(HubEvent event) async {
    final dir = Directory('${(await _tempDir()).path}/clips');
    await dir.create(recursive: true);
    final file = File('${dir.path}/${_hub.id}_${event.id}.mp4');
    if (!event.ongoing && file.existsSync() && file.lengthSync() > 0) {
      return Ok(ClipFile(file.path));
    }
    final part = File('${file.path}.part');
    final r = await _call(
      (c) => c.download(
        '/v1/events/${Uri.encodeComponent(event.id)}/clip',
        part.path,
      ),
      retry: true,
    );
    switch (r) {
      case Err(:final failure):
        if (part.existsSync()) part.deleteSync();
        return Err(failure);
      case Ok():
        part.renameSync(file.path);
        return Ok(ClipFile(file.path));
    }
  }

  @override
  Future<Result<void>> deleteEvent(String eventId) => _call(
    (c) => c.send('DELETE', '/v1/events/${Uri.encodeComponent(eventId)}'),
  );

  String _clip(String id) => '/v1/clips/${Uri.encodeComponent(id)}';

  @override
  Future<Result<ClipPage>> clips({
    String? cameraId,
    String? kind,
    bool? kept,
    String? before,
    int limit = 50,
  }) {
    final query = <String, dynamic>{
      'cameraId': ?cameraId,
      'kind': ?kind,
      'kept': ?kept,
      'before': ?before,
      'limit': limit,
    };
    if (before == null) {
      return _read('/v1/clips', ClipPage.fromJson, query: query);
    }
    return _call(
      (c) => c.get('/v1/clips', ClipPage.fromJson, query: query),
      retry: true,
    );
  }

  @override
  Future<Result<HubClip>> clip(String clipId) => _call(
    (c) => c.get('${_clip(clipId)}/meta', HubClip.fromJson),
    retry: true,
  );

  @override
  Future<Result<Uint8List>> clipThumbnail(String clipId) =>
      _call((c) => c.bytes('${_clip(clipId)}/thumbnail'), retry: true);

  @override
  Future<Result<ClipSource>> clipVideo(
    HubClip clip, {
    void Function(double progress)? onProgress,
  }) async {
    final dir = Directory('${(await _tempDir()).path}/clips');
    await dir.create(recursive: true);
    final stem = '${_hub.id}_clip_${clip.id}_';
    final file = File('${dir.path}/$stem${clip.sizeBytes}.mp4');
    if (!clip.recording && file.existsSync() && file.lengthSync() > 0) {
      return Ok(ClipFile(file.path));
    }
    final part = File('${file.path}.part');
    final r = await _call(
      (c) => c.download(
        _clip(clip.id),
        part.path,
        // A long manual recording comes in parts.
        size: clip.sizeBytes,
        onProgress: onProgress == null
            ? null
            : (received, total) {
                final all = total > 0 ? total : clip.sizeBytes;
                if (all > 0) onProgress((received / all).clamp(0.0, 1.0));
              },
      ),
      retry: true,
    );
    switch (r) {
      case Err(:final failure):
        if (part.existsSync()) part.deleteSync();
        return Err(failure);
      case Ok():
        // Older copies of this clip (before a trim, or while recording).
        for (final old in dir.listSync().whereType<File>()) {
          final name = old.uri.pathSegments.last;
          if (name.startsWith(stem) && name.endsWith('.mp4')) old.deleteSync();
        }
        part.renameSync(file.path);
        return Ok(ClipFile(file.path));
    }
  }

  /// A busy camera can take a while to search its card.
  static const _sdTimeout = Duration(seconds: 60);

  String _recordings(String cameraId) =>
      '/v1/cameras/${Uri.encodeComponent(cameraId)}/recordings';

  static String _ymd(DateTime d, {bool day = true}) {
    String two(int n) => n.toString().padLeft(2, '0');
    return day
        ? '${d.year}-${two(d.month)}-${two(d.day)}'
        : '${d.year}-${two(d.month)}';
  }

  @override
  Future<Result<List<int>>> recordingDays(
    String cameraId,
    DateTime month, {
    StreamKind stream = StreamKind.sub,
  }) => _call(
    (c) => c.get(
      '${_recordings(cameraId)}/days',
      (j) => RecordingDays.fromJson(j).days,
      query: {
        'month': _ymd(month, day: false),
        // An older hub lists only the sub stream's files: say it only for HD.
        if (stream == StreamKind.main) 'stream': stream.name,
      },
      receiveTimeout: _sdTimeout,
    ),
    retry: true,
  );

  @override
  Future<Result<List<Recording>>> recordings(
    String cameraId,
    DateTime day, {
    StreamKind stream = StreamKind.sub,
  }) => _call(
    (c) => c.get(
      _recordings(cameraId),
      (j) => RecordingList.fromJson(j).recordings,
      query: {
        'date': _ymd(day),
        if (stream == StreamKind.main) 'stream': stream.name,
      },
      receiveTimeout: _sdTimeout,
    ),
    retry: true,
  );

  @override
  Future<Result<SdSchedule>> sdSchedule(String cameraId) => _call(
    (c) => c.get(
      '${_camera(cameraId)}/sd-schedule',
      SdSchedule.fromJson,
      receiveTimeout: const Duration(seconds: 20),
    ),
    retry: true,
  );

  @override
  Future<Result<SdSchedule>> setSdSchedule(
    String cameraId,
    SdSchedulePatch patch,
  ) => _call(
    (c) => c.put(
      '${_camera(cameraId)}/sd-schedule',
      patch.toJson(),
      SdSchedule.fromJson,
      receiveTimeout: const Duration(seconds: 35),
    ),
  );

  @override
  Future<Result<ClipSource>> recordingVideo(
    String cameraId,
    Recording recording, {
    void Function(double progress)? onProgress,
  }) async {
    final dir = Directory('${(await _tempDir()).path}/recordings');
    await dir.create(recursive: true);
    // Ids are base64url: safe in a file name.
    final file = File('${dir.path}/${_hub.id}_${recording.id}.mp4');
    if (file.existsSync() && file.lengthSync() == recording.sizeBytes) {
      return Ok(ClipFile(file.path));
    }
    final part = File('${file.path}.part');
    final r = await _call(
      (c) => c.download(
        '${_recordings(cameraId)}/${recording.id}',
        part.path,
        onProgress: onProgress == null
            ? null
            : (received, total) {
                final all = total > 0 ? total : recording.sizeBytes;
                if (all > 0) onProgress((received / all).clamp(0.0, 1.0));
              },
      ),
      retry: true,
    );
    switch (r) {
      case Err(:final failure):
        if (part.existsSync()) part.deleteSync();
        return Err(failure);
      case Ok():
        part.renameSync(file.path);
        return Ok(ClipFile(file.path));
    }
  }

  @override
  Future<Result<HubClip>> updateClip(String clipId, ClipPatch patch) =>
      _call((c) => c.patch(_clip(clipId), patch.toJson(), HubClip.fromJson));

  @override
  Future<Result<HubClip>> trimClip(String clipId, TrimRequest request) => _call(
    (c) => c.post('${_clip(clipId)}/trim', request.toJson(), HubClip.fromJson),
  );

  @override
  Future<Result<void>> deleteClip(String clipId) =>
      _call((c) => c.send('DELETE', _clip(clipId)));

  @override
  Future<Result<Storage>> storage() => _read('/v1/storage', Storage.fromJson);

  @override
  Future<Result<StorageTarget>> storageTarget() => _call(
    (c) => c.get('/v1/storage/target', StorageTarget.fromJson),
    retry: true,
  );

  @override
  Future<Result<StorageTarget>> setStorageTarget(StorageTarget target) => _call(
    (c) => c.put('/v1/storage/target', target.toJson(), StorageTarget.fromJson),
  );

  @override
  Future<Result<CloudRecording>> cloudRecording() => _call(
    (c) => c.get('/v1/cloud-recording', CloudRecording.fromJson),
    retry: true,
  );

  /// The hub asks the cloud before it answers. Asking twice changes nothing,
  /// so unlike other posts it may try another address or the away route.
  @override
  Future<Result<CloudRecording>> refreshCloudRecording() => _call(
    (c) => c.post(
      '/v1/cloud-recording/refresh',
      null,
      CloudRecording.fromJson,
      receiveTimeout: const Duration(seconds: 30),
    ),
    retry: true,
  );

  String _cloudClips(String cameraId) =>
      '/v1/cameras/${Uri.encodeComponent(cameraId)}/cloud-clips';

  @override
  Future<Result<List<int>>> cloudClipDays(String cameraId, DateTime month) =>
      _call(
        (c) => c.get(
          '${_cloudClips(cameraId)}/days',
          (j) => RecordingDays.fromJson(j).days,
          query: {'month': _ymd(month, day: false)},
        ),
        retry: true,
      );

  @override
  Future<Result<List<CloudClip>>> cloudClips(String cameraId, DateTime day) =>
      _call(
        (c) => c.get(
          _cloudClips(cameraId),
          (j) => CloudClipList.fromJson(j).clips,
          query: {'date': _ymd(day)},
        ),
        retry: true,
      );

  @override
  Future<Result<ClipSource>> cloudClipVideo(
    String cameraId,
    CloudClip clip, {
    void Function(double progress)? onProgress,
  }) async {
    final dir = Directory('${(await _tempDir()).path}/cloud-clips');
    await dir.create(recursive: true);
    // Ids are `[A-Za-z0-9~._-]`: safe in a file name. Clips never change.
    final file = File('${dir.path}/${_hub.id}_$cameraId~${clip.id}.mp4');
    if (file.existsSync() && file.lengthSync() > 0) {
      return Ok(ClipFile(file.path));
    }
    final part = File('${file.path}.part');
    final r = await _call(
      (c) => c.download(
        '${_cloudClips(cameraId)}/${Uri.encodeComponent(clip.id)}',
        part.path,
        onProgress: onProgress == null
            ? null
            : (received, total) {
                final all = total > 0 ? total : clip.sizeBytes;
                if (all > 0) onProgress((received / all).clamp(0.0, 1.0));
              },
      ),
      retry: true,
    );
    switch (r) {
      case Err(:final failure):
        if (part.existsSync()) part.deleteSync();
        return Err(failure);
      case Ok():
        part.renameSync(file.path);
        return Ok(ClipFile(file.path));
    }
  }

  @override
  Future<Result<void>> setCloudRecordingKeys(CloudRecordingKeys keys) => _call(
    (c) => c.send('PUT', '/v1/cloud-recording/keys', body: keys.toJson()),
  );

  @override
  Future<Result<CloudSettings>> cloudSettings() =>
      _read('/v1/hub/cloud', CloudSettings.fromJson);

  @override
  Future<Result<CloudSettings>> setCloud(CloudRequest request) => _call(
    (c) => c.put('/v1/hub/cloud', request.toJson(), CloudSettings.fromJson),
  );

  @override
  Future<Result<CloudAlerts>> cloudAlerts() =>
      _read('/v1/alerts/cloud', CloudAlerts.fromJson);

  /// Each camera posts a test to the cloud first: longer than most calls.
  @override
  Future<Result<CloudAlerts>> setCloudAlerts({required bool enabled}) => _call(
    (c) => c.put(
      '/v1/alerts/cloud',
      CloudAlertsRequest(enabled: enabled).toJson(),
      CloudAlerts.fromJson,
      receiveTimeout: const Duration(seconds: 90),
    ),
  );

  @override
  Future<Result<AccountLink>> accountLink() =>
      _call((c) => c.get('/v1/hub/account', AccountLink.fromJson), retry: true);

  /// The hub asks Camstead cloud before it answers.
  @override
  Future<Result<AccountLink>> linkAccount(String ticket) => _call(
    (c) => c.put(
      '/v1/hub/account',
      LinkAccountRequest(ticket: ticket).toJson(),
      AccountLink.fromJson,
      receiveTimeout: const Duration(seconds: 30),
    ),
  );

  @override
  Future<Result<void>> unlinkAccount() =>
      _call((c) => c.send('DELETE', '/v1/hub/account'));

  @override
  Future<Result<MyAccount>> myAccount() =>
      _call((c) => c.get('/v1/me/account', MyAccount.fromJson), retry: true);

  /// The hub asks Camstead cloud before it answers.
  @override
  Future<Result<MyAccount>> giveMyAccount(String ticket) => _call(
    (c) => c.put(
      '/v1/me/account',
      LinkAccountRequest(ticket: ticket).toJson(),
      MyAccount.fromJson,
      receiveTimeout: const Duration(seconds: 30),
    ),
  );

  @override
  Future<Result<void>> approveJoin(String requestId, JoinApproval approval) =>
      _call(
        (c) => c.send(
          'POST',
          '/v1/join-requests/${Uri.encodeComponent(requestId)}/approve',
          body: approval.toJson(),
        ),
      );

  @override
  Future<Result<BackupSettings>> backup() => _call(
    (c) => c.get('/v1/hub/backup', BackupSettings.fromJson),
    retry: true,
  );

  /// Turning it on answers after the first upload.
  @override
  Future<Result<BackupSettings>> setBackup(BackupRequest request) => _call(
    (c) => c.put(
      '/v1/hub/backup',
      request.toJson(),
      BackupSettings.fromJson,
      receiveTimeout: const Duration(seconds: 60),
    ),
  );

  @override
  Future<Result<BackupSettings>> backupNow() => _call(
    (c) => c.post(
      '/v1/hub/backup/now',
      null,
      BackupSettings.fromJson,
      receiveTimeout: const Duration(seconds: 60),
    ),
  );

  @override
  Future<Result<RestoreResponse>> restore(RestoreRequest request) => _call(
    (c) => c.post(
      '/v1/hub/restore',
      request.toJson(),
      RestoreResponse.fromJson,
      receiveTimeout: const Duration(seconds: 60),
    ),
  );

  @override
  Future<Result<HistoryAccess>> historyAccess() => _call(
    (c) => c.get('/v1/hub/history', HistoryAccess.fromJson),
    retry: true,
  );

  @override
  Future<Result<ModeState>> mode() => _read('/v1/mode', ModeState.fromJson);

  @override
  Future<Result<ModeState>> setMode(HubMode mode) => _call(
    (c) => c.put('/v1/mode', ModeRequest(mode).toJson(), ModeState.fromJson),
  );

  @override
  Future<Result<ModeAutomation>> automation() =>
      _read('/v1/mode/automation', ModeAutomation.fromJson);

  @override
  Future<Result<ModeAutomation>> setAutomation(ModeAutomation automation) =>
      _call(
        (c) => c.put(
          '/v1/mode/automation',
          automation.toJson(),
          ModeAutomation.fromJson,
        ),
      );

  @override
  Future<Result<void>> setPresence({required bool? home}) => _call(
    (c) => home == null
        ? c.send('DELETE', _presence)
        : c.send('PUT', _presence, body: PresenceRequest(home: home).toJson()),
  );

  static const _presence = '/v1/devices/current/presence';

  @override
  Future<Result<int>> sendTestAlert() => _call(
    (c) => c.post(
      '/v1/devices/current/push/test',
      null,
      (j) => (j['sent'] as num?)?.toInt() ?? 0,
    ),
  );

  @override
  Future<Result<AuditPage>> audit({String? before, int limit = 50}) => _call(
    (c) => c.get(
      '/v1/audit',
      AuditPage.fromJson,
      query: {'before': ?before, 'limit': limit},
    ),
    retry: true,
  );

  @override
  Future<Result<List<Device>>> devices() =>
      _read('/v1/devices', (j) => DeviceList.fromJson(j).devices);

  @override
  Future<Result<void>> removeDevice(String deviceId) => _call(
    (c) => c.send('DELETE', '/v1/devices/${Uri.encodeComponent(deviceId)}'),
  );

  @override
  Future<Result<PairingCode>> createPairingCode() =>
      _call((c) => c.post('/v1/pairing-codes', null, PairingCode.fromJson));

  @override
  Future<Result<Device>> currentDevice() async {
    final r = await _call(
      (c) => c.get('/v1/devices/current', Device.fromJson),
      retry: true,
    );
    if (r case Ok(:final value)) {
      _learnRole(value.role);
      _permissions = value.permissions;
      _cameraPermissions = value.cameraPermissions;
    }
    return r;
  }

  @override
  Future<Result<Device>> updateDevice(
    String deviceId,
    DeviceAccessPatch patch,
  ) => _call(
    (c) => c.patch(
      '/v1/devices/${Uri.encodeComponent(deviceId)}',
      patch.toJson(),
      Device.fromJson,
    ),
  );

  @override
  Future<Result<PairingCode>> createInvite(InviteRequest request) => _call(
    (c) => c.post('/v1/invites', request.toJson(), PairingCode.fromJson),
  );

  @override
  Future<Result<List<PairRequestInfo>>> pairRequests() => _call(
    (c) =>
        c.get('/v1/pair/requests', (j) => PairRequestList.fromJson(j).requests),
    retry: true,
  );

  @override
  Future<Result<Device>> approvePairRequest(
    String requestId,
    InviteRequest access,
  ) => _call(
    (c) => c.post(
      '/v1/pair/requests/${Uri.encodeComponent(requestId)}/approve',
      access.toJson(),
      Device.fromJson,
    ),
  );

  @override
  Future<Result<void>> denyPairRequest(String requestId) => _call(
    (c) => c.send(
      'POST',
      '/v1/pair/requests/${Uri.encodeComponent(requestId)}/deny',
    ),
  );

  @override
  Future<Result<List<Group>>> groups() =>
      _read('/v1/groups', (j) => GroupList.fromJson(j).groups);

  @override
  Future<Result<Group>> createGroup(GroupRequest request) =>
      _call((c) => c.post('/v1/groups', request.toJson(), Group.fromJson));

  @override
  Future<Result<Group>> updateGroup(String groupId, GroupRequest request) =>
      _call(
        (c) => c.put(
          '/v1/groups/${Uri.encodeComponent(groupId)}',
          request.toJson(),
          Group.fromJson,
        ),
      );

  @override
  Future<Result<void>> deleteGroup(String groupId) => _call(
    (c) => c.send('DELETE', '/v1/groups/${Uri.encodeComponent(groupId)}'),
  );

  @override
  Future<Result<List<Group>>> reorderGroups(List<String> groupIds) => _call(
    (c) => c.put(
      '/v1/groups/order',
      GroupOrder(groupIds).toJson(),
      (j) => GroupList.fromJson(j).groups,
    ),
  );

  @override
  Future<Result<void>> registerPush(PushRegistration registration) => _call(
    (c) =>
        c.send('PUT', '/v1/devices/current/push', body: registration.toJson()),
  );

  @override
  Future<Result<NotificationSettings>> notificationSettings() =>
      _read('/v1/devices/current/notifications', NotificationSettings.fromJson);

  @override
  Future<Result<NotificationSettings>> setNotificationSettings(
    NotificationSettings settings,
  ) => _alertsSaved(
    (c) => c.put(
      '/v1/devices/current/notifications',
      settings.toJson(),
      NotificationSettings.fromJson,
    ),
  );

  /// Tells the other screens what alerts this phone now.
  Future<Result<NotificationSettings>> _alertsSaved(
    Future<Result<NotificationSettings>> Function(HubClient c) save,
  ) async {
    final r = await _call(save);
    if (r.valueOrNull case final saved?) _emit(AlertsChanged(saved));
    return r;
  }

  @override
  Future<Result<NotificationSettings>> snoozeAlerts(
    String cameraId, {
    required int minutes,
  }) => _alertsSaved(
    (c) => c.post(
      '/v1/devices/current/notifications/snooze',
      SnoozeRequest(cameraId: cameraId, minutes: minutes).toJson(),
      NotificationSettings.fromJson,
    ),
  );

  // ---- Recording to the hub and the timeline (ADR 0036) -------------------

  String _cameraPath(String cameraId) =>
      '/v1/cameras/${Uri.encodeComponent(cameraId)}';

  @override
  Future<Result<LocalRecording>> localRecording(String cameraId) => _call(
    (c) => c.get(
      '${_cameraPath(cameraId)}/local-recording',
      LocalRecording.fromJson,
    ),
    retry: true,
  );

  @override
  Future<Result<LocalRecording>> setLocalRecording(
    String cameraId,
    LocalRecordingPlan plan,
  ) => _call(
    (c) => c.put(
      '${_cameraPath(cameraId)}/local-recording',
      plan.toJson(),
      LocalRecording.fromJson,
    ),
  );

  @override
  Future<Result<Timeline>> timeline(
    String cameraId,
    DateTime day, {
    Set<TimelineSource> sources = const {
      TimelineSource.hub,
      TimelineSource.cloud,
      TimelineSource.sd,
    },
  }) => _call(
    (c) => c.get(
      '${_cameraPath(cameraId)}/timeline',
      Timeline.fromJson,
      query: {
        'date': _ymd(day),
        'sources': [
          for (final s in TimelineSource.values)
            if (sources.contains(s)) s.name,
        ].join(','),
      },
      // The SD card answers slowly.
      receiveTimeout: sources.contains(TimelineSource.sd) ? _sdTimeout : null,
    ),
    retry: true,
  );

  @override
  Future<Result<List<HubClip>>> segments(
    String cameraId,
    DateTime at, {
    int limit = 5,
  }) => _call(
    (c) => c.get(
      '${_cameraPath(cameraId)}/segments',
      (j) => SegmentPage.fromJson(j).segments,
      query: {'at': formatTime(at), 'limit': '$limit'},
    ),
    retry: true,
  );

  // ---- Automations (ADR 0038) ----------------------------------------------

  String _automation(String id) => '/v1/automations/${Uri.encodeComponent(id)}';

  @override
  Future<Result<AutomationList>> automations() => _call(
    (c) => c.get('/v1/automations', AutomationList.fromJson),
    retry: true,
  );

  @override
  Future<Result<Automation>> createAutomation(AutomationRequest request) =>
      _call(
        (c) => c.post('/v1/automations', request.toJson(), Automation.fromJson),
      );

  @override
  Future<Result<Automation>> updateAutomation(
    String id,
    AutomationRequest request,
  ) => _call(
    (c) => c.put(_automation(id), request.toJson(), Automation.fromJson),
  );

  @override
  Future<Result<Automation>> setAutomationEnabled(
    String id, {
    required bool enabled,
  }) => _call(
    (c) => c.patch(
      _automation(id),
      AutomationPatch(enabled: enabled).toJson(),
      Automation.fromJson,
    ),
  );

  @override
  Future<Result<void>> deleteAutomation(String id) =>
      _call((c) => c.send('DELETE', _automation(id)));

  @override
  Future<Result<AutomationRun>> testAutomation(String id) => _call(
    (c) => c.post(
      '${_automation(id)}/test',
      null,
      AutomationRun.fromJson,
      // Each step answers within its own limit (a webhook's 10 s, a
      // camera's HTTPS call); delays are skipped.
      receiveTimeout: const Duration(seconds: 90),
    ),
  );

  // ---- Time lapse (ADR 0039) -------------------------------------------------

  @override
  Future<Result<Timelapse>> timelapse(String cameraId) => _call(
    (c) => c.get('${_cameraPath(cameraId)}/timelapse', Timelapse.fromJson),
    retry: true,
  );

  @override
  Future<Result<Timelapse>> setTimelapse(
    String cameraId,
    TimelapseSettings settings,
  ) => _call(
    (c) => c.put(
      '${_cameraPath(cameraId)}/timelapse',
      settings.toJson(),
      Timelapse.fromJson,
    ),
  );

  @override
  Future<Result<Timelapse>> startTimelapse(String cameraId) => _call(
    (c) => c.post(
      '${_cameraPath(cameraId)}/timelapse/start',
      null,
      Timelapse.fromJson,
      // A snapshot for its thumbnail first.
      receiveTimeout: const Duration(seconds: 20),
    ),
  );

  @override
  Future<Result<Timelapse>> stopTimelapse(String cameraId) => _call(
    (c) => c.post(
      '${_cameraPath(cameraId)}/timelapse/stop',
      null,
      Timelapse.fromJson,
    ),
  );

  // ---- Exporting continuous video (2026-10-17) -----------------------------

  String _export(String id) => '/v1/exports/${Uri.encodeComponent(id)}';

  @override
  Future<Result<VideoExport>> createExport(
    String cameraId,
    ExportRequest request,
  ) => _call(
    (c) => c.post(
      '${_cameraPath(cameraId)}/exports',
      request.toJson(),
      VideoExport.fromJson,
    ),
  );

  @override
  Future<Result<VideoExport>> export(String exportId) =>
      _call((c) => c.get(_export(exportId), VideoExport.fromJson), retry: true);

  @override
  Future<Result<ClipSource>> exportVideo(
    VideoExport export, {
    void Function(double progress)? onProgress,
  }) async {
    final dir = Directory('${(await _tempDir()).path}/exports');
    await dir.create(recursive: true);
    final file = File('${dir.path}/${_hub.id}_${export.id}.mp4');
    if (file.existsSync() && file.lengthSync() == export.sizeBytes) {
      return Ok(ClipFile(file.path));
    }
    final part = File('${file.path}.part');
    final r = await _call(
      (c) => c.download(
        '${_export(export.id)}/video',
        part.path,
        size: export.sizeBytes,
        onProgress: onProgress == null
            ? null
            : (received, total) {
                final all = total > 0 ? total : export.sizeBytes;
                if (all > 0) onProgress((received / all).clamp(0.0, 1.0));
              },
      ),
      retry: true,
    );
    switch (r) {
      case Err(:final failure):
        if (part.existsSync()) part.deleteSync();
        return Err(failure);
      case Ok():
        part.renameSync(file.path);
        return Ok(ClipFile(file.path));
    }
  }

  @override
  Future<Result<void>> deleteExport(String exportId) =>
      _call((c) => c.send('DELETE', _export(exportId)));

  @override
  Future<void> dispose() async {
    _disposed = true;
    _cache?.dispose();
    for (final s in _subs) {
      unawaited(s.cancel());
    }
    await _socket.dispose();
    _client.close();
    _remoteClient?.close();
    await _remote?.close();
    unawaited(_updates.close());
  }
}

/// The helper's session as the live updates' connection. The session is the
/// repository's, shared with the requests: the socket letting go of it
/// doesn't close it.
class _RemoteLink implements SocketConnection {
  _RemoteLink(this._session);
  final RemoteSession _session;

  @override
  Stream<String> get frames => _session.frames;

  @override
  Future<void> close() async {}
}

/// A session through the helper being opened, by one try or more.
class _Opening {
  final done = Completer<RemoteSession>();

  /// Tries under way.
  int out = 0;

  /// When the last one began, by the clock: time asleep counts.
  late DateTime last;
}

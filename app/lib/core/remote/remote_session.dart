import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/hub_socket.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/remote/api_tunnel.dart';
import 'package:camstead/core/remote/remote_peer.dart';
import 'package:camstead/core/remote/signed_envelope.dart';
import 'package:clock/clock.dart';
import 'package:dio/dio.dart';
import 'package:flutter/foundation.dart' show visibleForTesting;
import 'package:uuid/uuid.dart';
import 'package:web_socket_channel/io.dart';

abstract interface class SignalSocket implements SocketConnection {
  void send(String frame);
}

/// The rendezvous itself couldn't be reached ([AppFailure.code]).
const rendezvousUnreachable = 'rendezvous_unreachable';

typedef SignalConnector = Future<SignalSocket> Function(Uri uri);
typedef RemoteSessionFactory = Future<RemoteSession> Function(RemoteTarget to);

/// What a remote session needs: the hub (its keys), the helper's rendezvous
/// and the ICE servers (STUN, and the hub's TURN when it has one).
class RemoteTarget {
  const RemoteTarget({
    required this.hub,
    required this.rendezvous,
    this.iceServers = remoteStunServers,
  });

  final PairedHub hub;
  final Uri rendezvous;
  final List<Map<String, dynamic>> iceServers;
}

/// Resolves an explicitly configured helper; LAN use needs no helper.
Uri rendezvousUri(String base) {
  final uri = Uri.parse(base);
  if (!['http', 'https', 'ws', 'wss'].contains(uri.scheme) ||
      uri.host.isEmpty ||
      uri.userInfo.isNotEmpty ||
      uri.hasQuery ||
      uri.hasFragment) {
    throw const FormatException('Invalid rendezvous URL');
  }
  return uri.replace(
    scheme: ['https', 'wss'].contains(uri.scheme) ? 'wss' : 'ws',
    path: '${uri.path.replaceFirst(RegExp(r'/+$'), '')}/v1/device',
    queryParameters: {'role': 'device'},
  );
}

typedef RendezvousResolver = Future<Uri> Function(String helperBase);

final _rendezvousCache = <String, Uri>{};

/// The rendezvous a helper names (`GET /v1/helper`, ADR 0014) with
/// `?role=device`. Hosted, that's the WebSocket API's own endpoint; a helper
/// that doesn't say falls back to its own `/v1/device` ([rendezvousUri]).
/// Throws [FormatException] for an unusable helper URL. Asked once a launch;
/// `RendezvousMemory` keeps the answer between launches.
Future<Uri> discoverRendezvous(String helperBase, {Dio? dio}) async {
  final cached = _rendezvousCache[helperBase];
  if (cached != null) return cached;
  final fallback = rendezvousUri(helperBase);
  return (await askRendezvous(helperBase, dio: dio)).named ?? fallback;
}

/// What a helper says now, never the cached answer. `answered` is false when
/// nothing came back (or an error of the server's own); `named` is null when
/// it names none (an older or self-hosted helper).
Future<({bool answered, Uri? named})> askRendezvous(
  String helperBase, {
  Dio? dio,
}) async {
  final client =
      dio ??
      Dio(
        BaseOptions(
          connectTimeout: const Duration(seconds: 5),
          receiveTimeout: const Duration(seconds: 5),
        ),
      );
  try {
    final base = helperBase.replaceFirst(RegExp(r'/+$'), '');
    final r = await client.get<Map<String, dynamic>>('$base/v1/helper');
    final named = namedRendezvous(r.data?['rendezvousUrl']);
    if (named == null) {
      _rendezvousCache.remove(helperBase);
    } else {
      _rendezvousCache[helperBase] = named;
    }
    return (answered: true, named: named);
  } on Object catch (e) {
    Log.d('remote', 'no rendezvous named by the helper: $e');
    return (
      answered: e is DioException && e.response?.statusCode == 404,
      named: null,
    );
  } finally {
    if (dio == null) client.close();
  }
}

/// A rendezvous URL as a helper gave it, with `?role=device`; null when it
/// isn't a WebSocket's.
Uri? namedRendezvous(Object? url) {
  final u = url is String ? Uri.tryParse(url) : null;
  if (u == null || !['ws', 'wss'].contains(u.scheme) || u.host.isEmpty) {
    return null;
  }
  // A custom domain's URL has no path, and API Gateway refuses
  // `GET ?role=device` (400): always send one.
  return u.replace(
    path: u.path.isEmpty ? '/' : u.path,
    queryParameters: {'role': 'device'},
  );
}

/// Tests: as after a new launch.
@visibleForTesting
void forgetRendezvous() => _rendezvousCache.clear();

/// The helper's own `/v1/device` path, without asking it (tests, offline).
Future<Uri> rendezvousAtHelper(String helperBase) async =>
    rendezvousUri(helperBase);

const remoteStunServers = <Map<String, dynamic>>[
  {
    'urls': ['stun:stun.cloudflare.com:3478', 'stun:stun.l.google.com:19302'],
  },
];

/// One authenticated API session. The signaling socket is discarded once
/// DTLS is established: a relay outage cannot interrupt a connected session.
class RemoteSession implements SocketConnection {
  RemoteSession._(this._peer, this._clock)
    : _tunnel = ApiTunnel(send: _peer.send) {
    _heardAt = _clock.now();
    _sub = _peer.frames.listen(
      (frame) {
        _heardAt = _clock.now();
        _tunnel.receive(frame);
      },
      onError: (Object _) => unawaited(close()),
      onDone: () => unawaited(close()),
    );
  }
  final RemotePeer _peer;
  final Clock _clock;
  final ApiTunnel _tunnel;
  late final StreamSubscription<String> _sub;
  late DateTime _heardAt;
  bool _closed = false;
  bool get isClosed => _closed || _tunnel.isClosed;

  /// How long since the hub last sent anything here. The hub ends a session
  /// 10 s after its phone went silent (asleep), and the phone isn't told.
  Duration get quietFor => _clock.now().difference(_heardAt);

  /// Live updates are coming through this session too (`GET /v1/ws`). The
  /// session is usable before: requests don't wait for it. Fails, and the
  /// session with it, when the hub refuses.
  late final Future<void> subscribed;

  Future<void> _subscribe() async {
    try {
      final response = await request('GET', '/v1/ws', null);
      if (response.statusCode == 200) return;
    } on Object {
      // Closed below.
    }
    await close();
    throw const AppFailure(FailureKind.offline);
  }

  /// Whether the hub still answers here: one tiny read, whatever its answer.
  Future<bool> answers({Duration within = const Duration(seconds: 3)}) async {
    try {
      await request('GET', '/v1/mode', null, deadline: within);
      return true;
    } on Object {
      return false;
    }
  }

  /// Closes it once nothing waits for an answer here ([atMost] from now),
  /// [after] a moment for who was just given it.
  Future<void> closeWhenIdle({
    Duration after = Duration.zero,
    Duration atMost = const Duration(seconds: 5),
  }) async {
    if (after > Duration.zero) await Future<void>.delayed(after);
    const step = Duration(milliseconds: 100);
    for (
      var waited = after;
      !isClosed && _tunnel.inFlight > 0 && waited < atMost;
      waited += step
    ) {
      await Future<void>.delayed(step);
    }
    await close();
  }

  static Future<RemoteSession> open({
    required PairedHub hub,
    required DeviceIdentity identity,
    required Clock clock,
    required Uri rendezvous,
    List<Map<String, dynamic>> iceServers = remoteStunServers,
    RemotePeer Function()? createPeer,
    SignalConnector? connectSignal,
    String Function()? newSessionId,
    Duration timeout = const Duration(seconds: 15),
  }) async {
    final peer = createPeer?.call() ?? WebRtcRemotePeer(iceServers);
    final session = RemoteSession._(peer, clock);
    final id = (newSessionId ?? () => const Uuid().v7())();
    final signatures = SignedEnvelope(clock: clock);
    SignalSocket? socket;
    StreamSubscription<String>? signals;
    final answer = Completer<String>();
    unawaited(answer.future.then<void>((_) {}, onError: (Object _) {}));
    var ended = false;
    // Where the time went, for the log: each step, since the start.
    final took = clock.stopwatch()..start();
    var offerMs = 0;
    var rendezvousMs = 0;
    Future<String> gather() async {
      final sdp = await peer.offer();
      offerMs = took.elapsedMilliseconds;
      Log.d('remote', 'offer gathered in $offerMs ms');
      return sdp;
    }

    Future<SignalSocket> reach() async {
      final SignalSocket connected;
      try {
        connected = await (connectSignal ?? _connect)(rendezvous);
      } on AppFailure {
        rethrow;
      } on Object {
        throw const AppFailure(
          FailureKind.offline,
          code: rendezvousUnreachable,
        );
      }
      if (ended) {
        await connected.close();
        throw const AppFailure(FailureKind.offline);
      }
      socket = connected;
      rendezvousMs = took.elapsedMilliseconds;
      Log.d('remote', 'rendezvous connected in $rendezvousMs ms');
      return connected;
    }

    Future<void> negotiate() async {
      // The device's key, read while the rest is under way.
      identity.publicKey().ignore();
      // Both at once: neither needs the other until the offer is sent.
      final rendezvousUp = reach();
      final ready = await Future.wait<Object>([
        gather(),
        rendezvousUp,
      ], eagerError: true);
      if (ended) return;
      final sdp = ready.first as String;
      final connected = await rendezvousUp;
      signals = connected.frames.listen(
        (frame) async {
          if (answer.isCompleted || ended) return;
          try {
            if (frame.length > 64 * 1024) {
              throw const FormatException('large signal');
            }
            final j = asJson(jsonDecode(frame));
            if (j['sessionId'] != null && j['sessionId'] != id) return;
            if (j['type'] == 'error') {
              // Relay errors are unauthenticated. Never forget pairing on one.
              throw const AppFailure(
                FailureKind.offline,
                code: 'rendezvous_unavailable',
              );
            }
            if (j['type'] != 'signal' || j['sessionId'] != id) return;
            final body = await signatures.open(
              envelope: asJson(j['envelope']),
              from: hub.id,
              publicKey: hub.publicKey,
              sessionId: id,
              afterSeq: 0,
            );
            if (body['kind'] != 'answer' || body['sdp'] is! String) {
              throw const FormatException('answer');
            }
            if (!answer.isCompleted) answer.complete(body['sdp'] as String);
          } on Object catch (e, st) {
            if (!answer.isCompleted) answer.completeError(e, st);
          }
        },
        onError: (Object _) {
          if (!answer.isCompleted) {
            answer.completeError(const AppFailure(FailureKind.offline));
          }
        },
        onDone: () {
          if (!answer.isCompleted) {
            answer.completeError(const AppFailure(FailureKind.offline));
          }
        },
      );
      final envelope = await signatures.seal(
        identity: identity,
        from: hub.deviceId,
        sessionId: id,
        seq: 1,
        body: {'kind': 'offer', 'sdp': sdp, 'iceServers': iceServers},
      );
      if (ended) return;
      connected.send(
        jsonEncode({
          'type': 'connect',
          'hubId': hub.id,
          'sessionId': id,
          'envelope': envelope,
        }),
      );
      final sdpAnswer = await answer.future;
      final answerMs = took.elapsedMilliseconds;
      Log.d('remote', 'hub answer verified in $answerMs ms');
      if (ended) return;
      await peer.answer(sdpAnswer);
      await peer.ready;
      if (ended) return;
      Log.i(
        'remote',
        'session open through the helper in ${took.elapsedMilliseconds} ms '
            '(offer $offerMs, rendezvous $rendezvousMs, answer $answerMs)',
      );
      // Subscribes to the same updates as the LAN WebSocket. Requests go at
      // once; only the link waits for it ([subscribed]).
      session.subscribed = session._subscribe()..ignore();
    }

    try {
      await negotiate().timeout(timeout);
      return session;
    } on Object catch (e) {
      ended = true;
      await session.close();
      if (e is AppFailure) rethrow;
      throw const AppFailure(
        FailureKind.offline,
        code: 'remote_connect_failed',
      );
    } finally {
      ended = true;
      if (!answer.isCompleted) {
        answer.completeError(const AppFailure(FailureKind.offline));
      }
      await signals?.cancel();
      await socket?.close();
    }
  }

  static Future<SignalSocket> _connect(Uri uri) => openSignalSocket(uri);

  @override
  Stream<String> get frames => _tunnel.updates;

  Future<ResponseBody> request(
    String method,
    String path,
    Object? body, {
    Duration? deadline,
    String? range,
  }) => _tunnel.request(method, path, body, deadline: deadline, range: range);

  @override
  Future<void> close() async {
    if (_closed) return;
    _closed = true;
    _tunnel.close();
    await _sub.cancel();
    await _peer.close();
  }
}

/// A WebSocket to the rendezvous ([rendezvousUri]).
Future<SignalSocket> openSignalSocket(Uri uri) async {
  final channel = IOWebSocketChannel.connect(
    uri,
    connectTimeout: const Duration(seconds: 5),
  );
  try {
    await channel.ready;
    return _SignalChannel(channel);
  } on Object {
    unawaited(channel.sink.close());
    rethrow;
  }
}

class _SignalChannel implements SignalSocket {
  _SignalChannel(this.channel);
  final IOWebSocketChannel channel;
  @override
  Stream<String> get frames =>
      channel.stream.where((f) => f is String).cast<String>();
  @override
  void send(String frame) => channel.sink.add(frame);
  @override
  Future<void> close() async {
    await channel.sink.close();
  }
}

/// Lets the existing typed API client decode JSON, JPEGs and clip downloads
/// identically on both transports. Bearer headers are never sent remotely.
class RemoteAdapter implements HttpClientAdapter {
  RemoteAdapter(this.connect);

  /// The open session, or one opened now.
  final Future<RemoteSession> Function() connect;
  bool _closed = false;
  @override
  Future<ResponseBody> fetch(
    RequestOptions options,
    Stream<Uint8List>? requestStream,
    Future<void>? cancelFuture,
  ) async {
    if (_closed) {
      throw DioException.connectionError(
        requestOptions: options,
        reason: 'closed',
      );
    }
    try {
      final session = await connect();
      final uri = options.uri;
      // A part of a large video (HubClient.download): the tunnel frame's
      // `range` (contracts/signaling.md).
      final range = options.headers.entries
          .where((h) => h.key.toLowerCase() == 'range')
          .map((h) => '${h.value}')
          .firstOrNull;
      return await session.request(
        options.method,
        '${uri.path}${uri.hasQuery ? '?${uri.query}' : ''}',
        options.data,
        deadline: options.receiveTimeout,
        range: range,
      );
    } on AppFailure catch (e) {
      throw DioException(
        requestOptions: options,
        type: DioExceptionType.connectionError,
        error: e,
      );
    }
  }

  @override
  void close({bool force = false}) {
    _closed = true;
  }
}

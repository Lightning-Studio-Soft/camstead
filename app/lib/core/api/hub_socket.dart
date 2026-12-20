import 'dart:async';
import 'dart:convert';

import 'package:camstead/core/api/cert_pinning.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:web_socket_channel/io.dart';

/// One open WebSocket: text frames in, close out.
abstract interface class SocketConnection {
  Stream<String> get frames;
  Future<void> close();
}

typedef SocketConnector = Future<SocketConnection> Function(Uri uri);

/// Live-update connection state.
enum SocketStatus {
  connecting,
  open,

  /// Waiting before the next attempt ([HubSocket.backoff]).
  waiting,
  stopped,
}

/// The hub's live updates (`GET /v1/ws`). Reconnects on its own with
/// backoff (1, 2, 5, 10 s, then every 10 s) and says when a connection
/// came back ([reconnects]) so callers refetch `/v1/cameras` and
/// `/v1/mode` (contracts/hub-api.md → Live updates).
class HubSocket {
  HubSocket({
    required Uri Function() uri,
    required SocketConnector connector,
    this.onFrame,
  }) : _uri = uri,
       _connector = connector;

  /// Anything came from the hub, its pings too.
  final void Function()? onFrame;

  /// The real connector: bearer token in the `Authorization` header, TLS
  /// through the pinned certificate.
  static SocketConnector pinned({required String token, required String pin}) =>
      (uri) async {
        final channel = IOWebSocketChannel.connect(
          uri,
          headers: {'Authorization': 'Bearer $token'},
          pingInterval: const Duration(seconds: 20),
          connectTimeout: const Duration(seconds: 6),
          customClient: pinnedHttpClient(pin),
        );
        await channel.ready;
        return _ChannelConnection(channel);
      };

  static const backoff = [
    Duration(seconds: 1),
    Duration(seconds: 2),
    Duration(seconds: 5),
    Duration(seconds: 10),
  ];

  final Uri Function() _uri;
  final SocketConnector _connector;

  final _messages = StreamController<WsMessage>.broadcast();
  final _status = StreamController<SocketStatus>.broadcast();
  final _reconnects = StreamController<void>.broadcast();

  SocketConnection? _connection;
  StreamSubscription<String>? _sub;
  Timer? _retry;
  var _attempt = 0;
  var _everOpened = false;
  var _running = false;
  var _generation = 0;
  SocketStatus _current = SocketStatus.stopped;

  Stream<WsMessage> get messages => _messages.stream;
  Stream<SocketStatus> get statusChanges => _status.stream;

  /// Fires each time a connection opens after an earlier one dropped.
  Stream<void> get reconnects => _reconnects.stream;
  SocketStatus get status => _current;

  void _setStatus(SocketStatus s) {
    if (s == _current) return;
    _current = s;
    if (!_status.isClosed) _status.add(s);
  }

  void start() {
    if (_running) return;
    _running = true;
    unawaited(_connect());
  }

  Future<void> _connect() async {
    if (!_running) return;
    final generation = _generation;
    _setStatus(SocketStatus.connecting);
    try {
      final conn = await _connector(_uri());
      if (!_running || generation != _generation) {
        await conn.close();
        return;
      }
      _connection = conn;
      // Open after failed tries: what callers fetched meanwhile failed too
      // (the hub was still starting, or out of reach), so this is a
      // reconnect even when it's the first connection.
      final retried = _attempt > 0;
      if (retried) Log.i('ws', 'open again after $_attempt tries');
      _attempt = 0;
      _setStatus(SocketStatus.open);
      if ((_everOpened || retried) && !_reconnects.isClosed) {
        _reconnects.add(null);
      }
      _everOpened = true;
      _sub = conn.frames.listen(
        _onFrame,
        onError: (Object e) {
          if (generation == _generation) _dropped('error: $e');
        },
        onDone: () {
          if (generation == _generation) _dropped('closed');
        },
        cancelOnError: true,
      );
    } on Object catch (e) {
      if (generation == _generation) _dropped('connect failed: $e');
    }
  }

  void _onFrame(String frame) {
    onFrame?.call();
    try {
      final msg = WsMessage.fromJson(asJson(jsonDecode(frame)));
      if (msg is WsPing || msg is WsUnknown) return;
      if (!_messages.isClosed) _messages.add(msg);
    } on Object catch (e) {
      Log.w('ws', 'bad frame', e);
    }
  }

  void _dropped(String why) {
    unawaited(_sub?.cancel());
    unawaited(_connection?.close());
    _sub = null;
    _connection = null;
    if (!_running) return;
    final wait = backoff[_attempt.clamp(0, backoff.length - 1)];
    _attempt++;
    // Every build logs the first tries after a drop; then debug builds
    // only, so a phone away from home doesn't log every 10 s.
    final line = '$why; retry in ${wait.inSeconds}s (try $_attempt)';
    if (_attempt <= backoff.length) {
      Log.i('ws', line);
    } else {
      Log.d('ws', line);
    }
    _setStatus(SocketStatus.waiting);
    _retry?.cancel();
    _retry = Timer(wait, () => unawaited(_connect()));
  }

  /// Retry now (the app came back to the foreground).
  void nudge() {
    if (!_running || _current != SocketStatus.waiting) return;
    _retry?.cancel();
    unawaited(_connect());
  }

  Future<void> stop() async {
    _running = false;
    _generation++;
    _retry?.cancel();
    _retry = null;
    final sub = _sub;
    final conn = _connection;
    _sub = null;
    _connection = null;
    unawaited(sub?.cancel());
    unawaited(conn?.close());
    _setStatus(SocketStatus.stopped);
  }

  Future<void> dispose() async {
    await stop();
    unawaited(_messages.close());
    unawaited(_status.close());
    unawaited(_reconnects.close());
  }
}

class _ChannelConnection implements SocketConnection {
  _ChannelConnection(this._channel);
  final IOWebSocketChannel _channel;

  @override
  Stream<String> get frames => _channel.stream.where((f) => f is String).cast();

  @override
  Future<void> close() async {
    await _channel.sink.close();
  }
}

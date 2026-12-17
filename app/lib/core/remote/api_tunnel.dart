import 'dart:async';
import 'dart:collection';
import 'dart:convert';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:dio/dio.dart';

/// Multiplexes HTTP responses and live updates on one ordered data channel.
/// Bounded requests, response sizes and deadlines also apply to broken peers.
///
/// At most [window] requests are on the channel at once; the rest wait in
/// order for a slot, within their own deadline. Opening the app from an
/// alert away from home sends every read of the screens at once when the
/// session opens (2026-12-17: more than the 16 then allowed, and the 17th
/// showed "Too many tries"): that's this phone's own pace, never the person's doing, so it
/// waits rather than fails. Actions (anything but a GET: live video, talk,
/// PTZ) wait ahead of reads (snapshots, lists).
class ApiTunnel {
  ApiTunnel({required this.send, this.timeout = const Duration(seconds: 15)});
  final Future<void> Function(String) send;

  /// A request's deadline when it gives none, its wait for a slot included.
  final Duration timeout;
  static const int maxBytes = 64 * 1024 * 1024;

  /// Requests on the channel at once (contracts/signaling.md). The hub
  /// serves each in its own task; 16 was too few for a camera screen opened
  /// over the screens behind it.
  static const int window = 64;

  /// Requests waiting for a slot; past this the phone itself is stuck, and
  /// a further one fails as out of reach (`remote_busy`).
  static const int maxWaiting = 256;

  final _pending = <int, _Response>{};
  final _actions = Queue<_Response>();
  final _reads = Queue<_Response>();
  final _updates = StreamController<String>.broadcast();
  var _nextId = 0;
  var _closed = false;
  bool get isClosed => _closed;
  var _buffered = 0;

  Stream<String> get updates => _updates.stream;

  /// Requests on the channel now, and waiting for a slot.
  int get inFlight => _pending.length;
  int get waiting => _actions.length + _reads.length;

  /// [range] is the request's `Range` header (`bytes=a-b`): a video larger
  /// than [maxBytes] comes in parts (contracts/signaling.md, 2026-10-17).
  Future<ResponseBody> request(
    String method,
    String path,
    Object? body, {
    Duration? deadline,
    String? range,
  }) async {
    if (_closed) throw const AppFailure(FailureKind.offline);
    final id = ++_nextId;
    final frame = jsonEncode({
      'id': id,
      'method': method,
      'path': path,
      'body': body,
      'range': ?range,
    });
    if (utf8.encode(frame).length > 60 * 1024) {
      throw const AppFailure(
        FailureKind.invalidRequest,
        code: 'request_too_large',
      );
    }
    final response = _Response(id, frame);
    if (_pending.length < window) {
      _dispatch(response);
    } else if (waiting >= maxWaiting) {
      throw const AppFailure(FailureKind.offline, code: 'remote_busy');
    } else {
      (method.toUpperCase() == 'GET' ? _reads : _actions).add(response);
    }
    // Attach the error handler before sending: a synchronous transport can
    // fail or even deliver an entire response from inside send().
    final result = response.done.future.timeout(deadline ?? timeout);
    try {
      return await result;
    } on TimeoutException {
      throw const AppFailure(FailureKind.offline, code: 'remote_timeout');
    } finally {
      _finish(response);
    }
  }

  void _dispatch(_Response response) {
    _pending[response.id] = response;
    unawaited(() async {
      try {
        await send(response.frame);
      } on Object {
        if (!response.done.isCompleted) {
          response.done.completeError(const AppFailure(FailureKind.offline));
        }
      }
    }());
  }

  /// A request is done (answered, failed or out of time): its slot goes to
  /// the next one waiting.
  void _finish(_Response response) {
    if (_pending.remove(response.id) == null) {
      // Out of time before it had a slot: it never reached the channel.
      _actions.remove(response);
      _reads.remove(response);
      return;
    }
    _buffered -= response.bytes.length;
    while (!_closed && _pending.length < window) {
      final next = _actions.isNotEmpty
          ? _actions.removeFirst()
          : _reads.isNotEmpty
          ? _reads.removeFirst()
          : null;
      if (next == null) return;
      if (!next.done.isCompleted) _dispatch(next);
    }
  }

  void receive(String frame) {
    if (_closed) return;
    try {
      if (frame.length > 64 * 1024) throw const FormatException('large frame');
      final j = asJson(jsonDecode(frame));
      if (j['ws'] is Map) {
        _updates.add(jsonEncode(j['ws']));
        return;
      }
      final response = _pending[j['id']];
      if (response == null || response.done.isCompleted) return;
      final part = j['part'] as int;
      final parts = j['parts'] as int;
      final status = j['status'] as int;
      final type = j['contentType'] as String;
      if (parts < 1 ||
          parts > 2048 ||
          part != response.nextPart ||
          part >= parts ||
          status < 100 ||
          status > 599 ||
          (response.parts != null &&
              (parts != response.parts ||
                  status != response.status ||
                  type != response.contentType))) {
        throw const FormatException('inconsistent response');
      }
      final bytes = base64Decode(j['data'] as String);
      if (_buffered + bytes.length > maxBytes) {
        throw const FormatException('large response');
      }
      response
        ..parts = parts
        ..status = status
        ..contentType = type;
      response.nextPart++;
      response.bytes.add(bytes);
      _buffered += bytes.length;
      if (part + 1 == parts) {
        response.done.complete(
          ResponseBody.fromBytes(
            response.bytes.toBytes(),
            status,
            headers: {
              Headers.contentTypeHeader: [type],
              Headers.contentLengthHeader: ['${response.bytes.length}'],
            },
          ),
        );
      }
    } on Object {
      close(const AppFailure(FailureKind.server, code: 'bad_remote_response'));
    }
  }

  void close([AppFailure failure = const AppFailure(FailureKind.offline)]) {
    if (_closed) return;
    _closed = true;
    for (final response in [..._pending.values, ..._actions, ..._reads]) {
      if (!response.done.isCompleted) response.done.completeError(failure);
    }
    _actions.clear();
    _reads.clear();
    unawaited(_updates.close());
  }
}

class _Response {
  _Response(this.id, this.frame);
  final int id;
  final String frame;
  final done = Completer<ResponseBody>();
  final bytes = BytesBuilder(copy: false);
  int nextPart = 0;
  int? parts;
  int? status;
  String? contentType;
}

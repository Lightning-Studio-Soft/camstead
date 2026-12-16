import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:dio/dio.dart';

/// Multiplexes HTTP responses and live updates on one ordered data channel.
/// Bounded requests, response sizes and deadlines also apply to broken peers.
class ApiTunnel {
  ApiTunnel({required this.send, this.timeout = const Duration(seconds: 15)});
  final Future<void> Function(String) send;
  final Duration timeout;
  static const int maxBytes = 64 * 1024 * 1024;
  final _pending = <int, _Response>{};
  final _updates = StreamController<String>.broadcast();
  var _nextId = 0;
  var _closed = false;
  bool get isClosed => _closed;
  var _buffered = 0;

  Stream<String> get updates => _updates.stream;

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
    if (_pending.length >= 16) {
      throw const AppFailure(FailureKind.rateLimited);
    }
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
    final response = _Response();
    _pending[id] = response;
    // Attach the error handler before sending: a synchronous transport can
    // fail or even deliver an entire response from inside send().
    final result = response.done.future.timeout(deadline ?? timeout);
    unawaited(() async {
      try {
        await send(frame);
      } on Object {
        if (!response.done.isCompleted) {
          response.done.completeError(const AppFailure(FailureKind.offline));
        }
      }
    }());
    try {
      return await result;
    } on TimeoutException {
      throw const AppFailure(FailureKind.offline, code: 'remote_timeout');
    } finally {
      _pending.remove(id);
      _buffered -= response.bytes.length;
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
    for (final response in _pending.values) {
      if (!response.done.isCompleted) response.done.completeError(failure);
    }
    unawaited(_updates.close());
  }
}

class _Response {
  final done = Completer<ResponseBody>();
  final bytes = BytesBuilder(copy: false);
  int nextPart = 0;
  int? parts;
  int? status;
  String? contentType;
}

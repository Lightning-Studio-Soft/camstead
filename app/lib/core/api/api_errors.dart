import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:dio/dio.dart';

/// Maps a hub `error.code` (contracts/hub-api.md → Errors) to a
/// [FailureKind], falling back on the HTTP status.
FailureKind kindForCode(String code, int? status) => switch (code) {
  'unauthorized' => FailureKind.unauthorized,
  'forbidden' => FailureKind.forbidden,
  'not_found' => FailureKind.notFound,
  'invalid_request' => FailureKind.invalidRequest,
  'pairing_code_invalid' => FailureKind.pairingCodeInvalid,
  'camera_offline' => FailureKind.cameraOffline,
  'camera_auth_failed' => FailureKind.cameraAuthFailed,
  'unsupported' => FailureKind.unsupported,
  'rate_limited' => FailureKind.rateLimited,
  'clip_recording' => FailureKind.clipRecording,
  'outside_hours' => FailureKind.outsideHours,
  'relay_limit' => FailureKind.relayLimit,
  'internal' => FailureKind.server,
  _ => switch (status) {
    401 => FailureKind.unauthorized,
    403 => FailureKind.forbidden,
    404 => FailureKind.notFound,
    400 => FailureKind.invalidRequest,
    429 => FailureKind.rateLimited,
    final int s when s >= 500 => FailureKind.server,
    _ => FailureKind.unknown,
  },
};

/// The hub's `{"error":{…}}` body. Byte endpoints (snapshots) get it from dio
/// undecoded.
Map<String, dynamic>? _errorJson(Object? data) {
  var d = data;
  if (d is List<int>) {
    try {
      d = jsonDecode(utf8.decode(d));
    } on FormatException {
      return null;
    }
  }
  return d is Map && d['error'] is Map ? d.cast<String, dynamic>() : null;
}

bool _isPinFailure(Object? error) =>
    error is HandshakeException || error is TlsException;

AppFailure failureFromDio(DioException e) {
  if (e.error case final AppFailure failure) return failure;
  switch (e.type) {
    case DioExceptionType.badCertificate:
      return AppFailure(FailureKind.pinMismatch, message: e.message);
    case DioExceptionType.connectionError:
    case DioExceptionType.connectionTimeout:
    case DioExceptionType.sendTimeout:
    case DioExceptionType.receiveTimeout:
      if (_isPinFailure(e.error)) {
        return AppFailure(FailureKind.pinMismatch, message: '${e.error}');
      }
      return AppFailure(FailureKind.offline, message: e.message);
    case DioExceptionType.cancel:
      return const AppFailure(FailureKind.unknown, code: 'cancelled');
    case DioExceptionType.badResponse:
    case DioExceptionType.unknown:
    case DioExceptionType.transformTimeout:
      if (_isPinFailure(e.error)) {
        return AppFailure(FailureKind.pinMismatch, message: '${e.error}');
      }
      final status = e.response?.statusCode;
      final data = _errorJson(e.response?.data);
      if (data != null) {
        final body = ErrorBody.fromJson(data);
        return AppFailure(
          kindForCode(body.code, status),
          code: body.code,
          message: body.message,
          status: status,
          detail: body.detail,
        );
      }
      if (status == null) {
        return AppFailure(FailureKind.offline, message: e.message);
      }
      return AppFailure(
        kindForCode('', status),
        status: status,
        message: e.message,
      );
  }
}

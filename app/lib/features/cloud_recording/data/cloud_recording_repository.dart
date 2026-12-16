import 'package:camstead/core/api/api_errors.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:camstead/features/cloud_recording/domain/clip_key_dto.dart';
import 'package:camstead/features/cloud_recording/domain/recording_cloud.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:dio/dio.dart';

/// [RecordingCloud] over Camstead cloud (contracts/recording.md), with the
/// account's [Dio]: `CLOUD_URL`, the bearer token and its refresh
/// (`CloudApi.dio`).
class CloudRecordingRepository implements RecordingCloud {
  CloudRecordingRepository({
    required Dio dio,
    required AccountRepository account,
  }) : _dio = dio,
       _account = account;

  final Dio _dio;
  final AccountRepository _account;

  static const _signedOut = AppFailure(
    FailureKind.unknown,
    code: RecordingErrors.signedOut,
  );

  static const _clipKey = '/v1/recording/clip-key';
  static const _clipKeys = '/v1/recording/clip-keys';

  static String _camera(String hubId, String cameraId) =>
      '/v1/recording/cameras/${Uri.encodeComponent(hubId)}/'
      '${Uri.encodeComponent(cameraId)}';

  /// One call: signed out sends nothing; a `404` is [missing] when given
  /// (an optional thing that isn't there), else a failure.
  Future<Result<T>> _run<T>(
    Future<Response<dynamic>> Function() request,
    T Function(Json json) decode, {
    Result<T>? missing,
  }) async {
    if (await _account.load() == null) return const Err(_signedOut);
    try {
      final res = await request();
      final data = res.data;
      try {
        return Ok(decode(data is Map ? asJson(data) : <String, dynamic>{}));
      } on Object catch (e) {
        return Err(
          AppFailure(
            FailureKind.server,
            code: 'bad_response',
            message: e.toString(),
          ),
        );
      }
    } on DioException catch (e) {
      final failure = failureFromDio(e);
      if (missing != null && failure.status == 404) return missing;
      return Err(failure);
    }
  }

  @override
  Future<Result<RecordingEntitlement>> plans() => _run(
    () => _dio.get<dynamic>('/v1/recording'),
    RecordingEntitlement.fromJson,
  );

  @override
  Future<Result<RecordingEntitlement>> put(
    String hubId,
    String cameraId,
    RecordingCameraRequest request,
  ) => _run(
    () => _dio.put<dynamic>(_camera(hubId, cameraId), data: request.toJson()),
    RecordingEntitlement.fromJson,
  );

  @override
  Future<Result<RecordingEntitlement>> remove(String hubId, String cameraId) =>
      _run(
        () => _dio.delete<dynamic>(_camera(hubId, cameraId)),
        RecordingEntitlement.fromJson,
      );

  @override
  Future<Result<RecordingEntitlement>> setCovered(
    String hubId,
    String cameraId, {
    required bool off,
  }) => _run(
    () => _dio.put<dynamic>(
      '/v1/recording/covered/${Uri.encodeComponent(hubId)}/'
      '${Uri.encodeComponent(cameraId)}',
      data: {'off': off},
    ),
    RecordingEntitlement.fromJson,
  );

  @override
  Future<Result<ClipKey?>> clipKey() => _run(
    () => _dio.get<dynamic>(_clipKey),
    ClipKey.fromJson,
    missing: const Ok(null),
  );

  @override
  Future<Result<ClipKey>> setClipKey(ClipKeyRequest request) => _run(
    () => _dio.put<dynamic>(_clipKey, data: request.toJson()),
    ClipKey.fromJson,
  );

  /// Already off is off.
  @override
  Future<Result<void>> deleteClipKey() => _run(
    () => _dio.delete<dynamic>(_clipKey),
    (_) {},
    missing: const Ok(null),
  );

  @override
  Future<Result<ClipKeys?>> clipKeys() => _run(
    () => _dio.get<dynamic>(_clipKeys),
    ClipKeys.fromJson,
    missing: const Ok(null),
  );

  @override
  Future<Result<void>> putClipKeys(ClipKeysRequest request) =>
      _run(() => _dio.put<dynamic>(_clipKeys, data: request.toJson()), (_) {});
}

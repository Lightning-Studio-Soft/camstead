import 'package:camstead/core/api/api_errors.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:camstead/features/cloud_ai/domain/ai_cloud.dart';
import 'package:dio/dio.dart';

/// [AiCloud] over Camstead cloud (contracts/ai.md), with the account's
/// [Dio] (`CloudApi.dio`: `CLOUD_URL`, the bearer token and its refresh).
class CloudAiRepository implements AiCloud {
  CloudAiRepository({required Dio dio, required AccountRepository account})
    : _dio = dio,
      _account = account;

  final Dio _dio;
  final AccountRepository _account;

  static const _signedOut = AppFailure(
    FailureKind.unknown,
    code: AiErrors.signedOut,
  );

  Future<Result<T>> _run<T>(
    Future<Response<dynamic>> Function() request,
    T Function(Json json) decode,
  ) async {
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
      return Err(failureFromDio(e));
    }
  }

  @override
  Future<Result<AiStatus>> status() =>
      _run(() => _dio.get<dynamic>('/v1/ai'), AiStatus.fromJson);

  @override
  Future<Result<AiHome>> setHome(
    String hubId, {
    required bool enabled,
    required int utcOffsetMinutes,
  }) => _run(
    () => _dio.put<dynamic>(
      '/v1/ai/homes/${Uri.encodeComponent(hubId)}',
      data: {'enabled': enabled, 'utcOffsetMinutes': utcOffsetMinutes},
    ),
    AiHome.fromJson,
  );

  @override
  Future<Result<Map<String, EventCaption>>> captions(
    String hubId, {
    required DateTime since,
  }) => _run(
    () => _dio.get<dynamic>(
      '/v1/ai/captions',
      queryParameters: {'hubId': hubId, 'since': formatTime(since)},
    ),
    captionsFromJson,
  );

  @override
  Future<Result<AiSummary>> summary(String hubId, {String? day}) => _run(
    () => _dio.get<dynamic>(
      '/v1/ai/summary',
      queryParameters: {'hubId': hubId, 'day': ?day},
    ),
    AiSummary.fromJson,
  );

  @override
  Future<Result<ChatAnswer>> ask({
    required String question,
    String? hubId,
    List<ChatTurn> history = const [],
  }) => _run(
    () => _dio.post<dynamic>(
      '/v1/ai/chat',
      data: {
        'hubId': ?hubId,
        'question': question,
        'history': [for (final t in historyToSend(history)) t.toJson()],
      },
    ),
    ChatAnswer.fromJson,
  );
}

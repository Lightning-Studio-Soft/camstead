import 'package:camstead/core/api/api_errors.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/account/data/cloud_api.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/domain/homes_repository.dart';
import 'package:dio/dio.dart';

/// [HomesRepository] over Camstead cloud (contracts/homes.md), with the
/// account's token from [CloudApi].
class CloudHomesRepository implements HomesRepository {
  CloudHomesRepository(this._dio);

  final Dio _dio;

  static String _e(String s) => Uri.encodeComponent(s);

  Future<Result<T>> _run<T>(
    Future<Response<dynamic>> Function() call,
    T Function(Json json) decode,
  ) async {
    try {
      final res = await call();
      try {
        final data = res.data;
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

  Future<Result<void>> _send(String method, String path, {Object? body}) =>
      _run(
        () => _dio.request<dynamic>(
          path,
          data: body,
          options: Options(method: method),
        ),
        (_) {},
      );

  @override
  Future<Result<LinkTicket>> linkTicket() => _run(
    () => _dio.post<dynamic>('/v1/homes/link-tickets'),
    LinkTicket.fromJson,
  );

  @override
  Future<Result<LinkTicket>> memberTicket(String hubId) => _run(
    () => _dio.post<dynamic>(
      '/v1/homes/member-tickets',
      data: MemberTicketRequest(hubId: hubId).toJson(),
    ),
    LinkTicket.fromJson,
  );

  @override
  Future<Result<List<Home>>> homes() => _run(
    () => _dio.get<dynamic>('/v1/me/homes'),
    (j) => HomeList.fromJson(j).homes,
  );

  @override
  Future<Result<void>> removeHome(String hubId) =>
      _send('DELETE', '/v1/me/homes/${_e(hubId)}');

  @override
  Future<Result<RejoinToken>> rejoinToken(String hubId, String publicKey) =>
      _run(
        () => _dio.post<dynamic>(
          '/v1/me/homes/${_e(hubId)}/rejoin',
          data: RejoinTokenRequest(publicKey: publicKey).toJson(),
        ),
        RejoinToken.fromJson,
      );

  @override
  Future<Result<OutgoingJoinRequest>> askToJoin(JoinRequestCreate request) =>
      _run(
        () =>
            _dio.post<dynamic>('/v1/me/join-requests', data: request.toJson()),
        OutgoingJoinRequest.fromJson,
      );

  @override
  Future<Result<JoinRequests>> joinRequests() => _run(
    () => _dio.get<dynamic>(
      '/v1/me/join-requests',
      // This app answers requests about a whole home too (§2a).
      queryParameters: const {'homes': 1},
    ),
    JoinRequests.fromJson,
  );

  @override
  Future<Result<void>> denyJoin(String id) =>
      _send('POST', '/v1/me/join-requests/${_e(id)}/deny');

  @override
  Future<Result<void>> sendJoinInvite(String id, String sealed) => _send(
    'POST',
    '/v1/me/join-requests/${_e(id)}/invite',
    body: {'invite': sealed},
  );

  @override
  Future<Result<void>> deleteJoin(String id) =>
      _send('DELETE', '/v1/me/join-requests/${_e(id)}');

  @override
  Future<Result<List<BackupMeta>>> backups() => _run(
    () => _dio.get<dynamic>('/v1/me/backups'),
    (j) => BackupList.fromJson(j).backups,
  );

  @override
  Future<Result<BackupMeta>> backup(String hubId) => _run(
    () => _dio.get<dynamic>(
      '/v1/me/backups/${_e(hubId)}',
      options: Options(receiveTimeout: const Duration(seconds: 60)),
    ),
    BackupMeta.fromJson,
  );

  @override
  Future<Result<void>> deleteBackup(String hubId) =>
      _send('DELETE', '/v1/me/backups/${_e(hubId)}');

  @override
  Future<Result<SyncedSettings>> settings() =>
      _run(() => _dio.get<dynamic>('/v1/me/settings'), SyncedSettings.fromJson);

  @override
  Future<Result<SyncedSettings>> putSettings(SettingsPut put) => _run(
    () => _dio.put<dynamic>('/v1/me/settings', data: put.toJson()),
    SyncedSettings.fromJson,
  );

  @override
  Future<Result<void>> deleteSettings() => _send('DELETE', '/v1/me/settings');

  @override
  Future<Result<HistoryPage>> history(
    String stream, {
    String? before,
    int limit = 50,
  }) => _run(
    () => _dio.get<dynamic>(
      '/v1/history/${_e(stream)}',
      queryParameters: {'before': ?before, 'limit': limit},
      options: CloudApi.anonymous,
    ),
    HistoryPage.fromJson,
  );
}

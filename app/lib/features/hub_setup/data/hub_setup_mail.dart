import 'package:camstead/core/api/api_errors.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/hub_setup/domain/hub_setup_email.dart';
import 'package:dio/dio.dart';

/// Camstead cloud emails the hub page to the signed-in account's own
/// address (contracts/homes.md §8, ADR 0103). The request carries no
/// address: the cloud mails only the account's verified one.
abstract interface class HubSetupMail {
  /// The masked address it went to (`o***@example.com`). `409 no_email`
  /// when the account has none, `429` after a few a day.
  Future<Result<String>> emailMe();
}

/// [HubSetupMail] over the account's dio (`CloudApi`, with its token).
class CloudHubSetupMail implements HubSetupMail {
  CloudHubSetupMail(this._dio);

  final Dio _dio;

  @override
  Future<Result<String>> emailMe() async {
    try {
      final res = await _dio.post<dynamic>('/v1/me/hub-setup-email');
      final data = res.data;
      if (data is! Map) {
        return const Err(AppFailure(FailureKind.server, code: 'bad_response'));
      }
      return Ok(HubSetupEmailSent.fromJson(asJson(data)).sentTo);
    } on DioException catch (e) {
      return Err(failureFromDio(e));
    } on Object catch (e) {
      return Err(
        AppFailure(
          FailureKind.server,
          code: 'bad_response',
          message: e.toString(),
        ),
      );
    }
  }
}

/// A build without Camstead cloud: nobody is ever signed in, so "Email me"
/// opens a mail draft and never calls this.
class NoHubSetupMail implements HubSetupMail {
  const NoHubSetupMail();

  @override
  Future<Result<String>> emailMe() async =>
      const Err(AppFailure(FailureKind.unsupported));
}

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/account/data/account_tokens.dart';
import 'package:camstead/features/account/data/cloud_api.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/hub_setup/data/hub_setup_mail.dart';
import 'package:camstead/features/hub_setup/domain/hub_setup_email.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../contracts/homes_fixtures_test.dart' show homesFixture;
import '../../helpers/fakes.dart';
import '../account/account_fakes.dart';

/// `POST /v1/me/hub-setup-email` (contracts/homes.md §8) from the app.
void main() {
  late FakeCloud cloud;
  late CloudHubSetupMail mail;

  setUp(() async {
    cloud = FakeCloud((o) => (202, homesFixture('hub_setup_email_sent.json')));
    final tokens = AccountTokens(
      secrets: MemorySecretStore(),
      refreshDio: Dio()..httpClientAdapter = cloud,
      clock: testClock,
    );
    await tokens.save(
      AccountSession(
        account: sam,
        accessToken: 'access',
        accessTokenExpiresAt: testNow.add(const Duration(minutes: 10)),
        refreshToken: 'refresh',
        isNewUser: false,
      ),
    );
    final dio = Dio(BaseOptions(baseUrl: 'https://api.test'))
      ..httpClientAdapter = cloud;
    dio.interceptors.add(AccountAuthInterceptor(tokens, dio));
    mail = CloudHubSetupMail(CloudApi(dio: dio, tokens: tokens).dio);
  });

  test('signed in, with no address, link or text in the request', () async {
    final r = await mail.emailMe();
    expect(r.valueOrNull, 'o***@example.com');
    final req = cloud.requests.single;
    expect(req.method, 'POST');
    expect(req.path, '/v1/me/hub-setup-email');
    expect(req.headers['Authorization'], 'Bearer access');
    expect(req.data, isNull);
  });

  test("the cloud's refusals keep their codes", () async {
    cloud.handler = (o) => (
      409,
      {
        'error': {'code': 'no_email', 'message': 'Your account has no email'},
      },
    );
    final none = await mail.emailMe();
    expect((none as Err).failure.code, 'no_email');
    cloud.handler = (o) => (
      429,
      {
        'error': {'code': 'rate_limited', 'message': 'Too many tries'},
      },
    );
    final limited = await mail.emailMe();
    expect((limited as Err).failure.kind, FailureKind.rateLimited);
  });

  test('an answer of the wrong shape is a failure, not a crash', () async {
    cloud.handler = (o) => (202, null);
    expect((await mail.emailMe()).isOk, isFalse);
  });

  test('without Camstead cloud nothing is ever sent', () async {
    final r = await const NoHubSetupMail().emailMe();
    expect((r as Err).failure.kind, FailureKind.unsupported);
  });

  test('the answer reads like the fixture', () {
    expect(
      HubSetupEmailSent.fromJson(homesFixture('hub_setup_email_sent.json')),
      const HubSetupEmailSent(sentTo: 'o***@example.com'),
    );
  });
}

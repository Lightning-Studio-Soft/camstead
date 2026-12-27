import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/account/data/account_tokens.dart';
import 'package:camstead/features/account/data/cloud_api.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/homes/data/cloud_homes_repository.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../contracts/homes_fixtures_test.dart' show homesFixture;
import '../../helpers/fakes.dart';
import '../account/account_fakes.dart';

void main() {
  late FakeCloud cloud;
  late CloudHomesRepository repo;

  setUp(() async {
    cloud = FakeCloud((o) => (200, <String, dynamic>{}));
    final secrets = MemorySecretStore();
    final tokens = AccountTokens(
      secrets: secrets,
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
    repo = CloudHomesRepository(CloudApi(dio: dio, tokens: tokens).dio);
  });

  RequestOptions last() => cloud.requests.last;

  test("lists the account's homes, signed in", () async {
    cloud.handler = (o) => (200, homesFixture('home_list.json'));
    final r = await repo.homes();
    expect(r.valueOrNull?.single.name, 'Home');
    expect(last().path, '/v1/me/homes');
    expect(last().headers['Authorization'], 'Bearer access');
  });

  test("a link ticket and a rejoin token for this phone's key", () async {
    cloud.handler = (o) => (
      201,
      o.path.endsWith('link-tickets')
          ? homesFixture('link_ticket.json')
          : homesFixture('rejoin_token.json'),
    );
    expect((await repo.linkTicket()).isOk, isTrue);
    expect(last().method, 'POST');
    expect(last().path, '/v1/homes/link-tickets');
    final t = await repo.rejoinToken('hub 1', 'pk');
    expect(t.valueOrNull?.expiresAt, DateTime.utc(2026, 10, 12, 16, 5));
    expect(last().path, '/v1/me/homes/hub%201/rejoin');
    expect(last().data, {'publicKey': 'pk'});
  });

  test('a member ticket names the one hub it is for', () async {
    cloud.handler = (o) => (201, homesFixture('link_ticket.json'));
    expect((await repo.memberTicket('hub-1')).isOk, isTrue);
    expect(last().method, 'POST');
    expect(last().path, '/v1/homes/member-tickets');
    expect(last().data, {'hubId': 'hub-1'});
  });

  test('asks to join, lists, denies and removes requests', () async {
    cloud.handler = (o) => switch (o.path) {
      '/v1/me/join-requests' when o.method == 'GET' => (
        200,
        homesFixture('join_requests.json'),
      ),
      '/v1/me/join-requests' => (
        201,
        (homesFixture('join_requests.json')['outgoing'] as List).last,
      ),
      _ => (204, null),
    };
    final asked = await repo.askToJoin(
      const JoinRequestCreate(ask: 'a', publicKey: 'x', deviceName: 'Pixel'),
    );
    expect(asked.valueOrNull?.state, JoinState.pending);
    expect(last().data, {'ask': 'a', 'publicKey': 'x', 'deviceName': 'Pixel'});
    expect((await repo.joinRequests()).valueOrNull?.pendingIncoming, 1);
    expect((await repo.denyJoin('r1')).isOk, isTrue);
    expect(
      (last().method, last().path),
      ('POST', '/v1/me/join-requests/r1/deny'),
    );
    expect((await repo.deleteJoin('r1')).isOk, isTrue);
    expect((last().method, last().path), ('DELETE', '/v1/me/join-requests/r1'));
  });

  test('asks to join a home, reads such requests, sends the invite', () async {
    cloud.handler = (o) => switch (o.method) {
      'GET' => (200, homesFixture('join_requests_home.json')),
      _ when o.path.endsWith('/invite') => (204, null),
      _ => (
        201,
        (homesFixture('join_requests_home.json')['outgoing'] as List).first,
      ),
    };
    final asked = await repo.askToJoin(
      const JoinRequestCreate.home(
        hubId: 'h1',
        publicKey: 'x',
        deviceName: 'Pixel',
      ),
    );
    expect(asked.valueOrNull?.home, isTrue);
    expect(last().data, {
      'hubId': 'h1',
      'publicKey': 'x',
      'deviceName': 'Pixel',
    });
    expect(
      (await repo.joinRequests()).valueOrNull?.incoming.single.home,
      isTrue,
    );
    expect(last().queryParameters, {'homes': 1});
    expect((await repo.sendJoinInvite('r1', 'sealed')).isOk, isTrue);
    expect(
      (last().method, last().path),
      ('POST', '/v1/me/join-requests/r1/invite'),
    );
    expect(last().data, {'invite': 'sealed'});
  });

  test('backups: the list, one with its sealed bytes', () async {
    cloud.handler = (o) => (
      200,
      o.path == '/v1/me/backups'
          ? homesFixture('backup_list.json')
          : homesFixture('backup.json'),
    );
    expect((await repo.backups()).valueOrNull, hasLength(2));
    final one = await repo.backup('0192a8f0-0000-7000-8000-000000000001');
    expect(one.valueOrNull?.sealed, isNotEmpty);
  });

  test('plan_required and conflicts come back as failures', () async {
    cloud.handler = (o) => (
      o.method == 'GET' ? 403 : 409,
      {
        'error': {
          'code': o.method == 'GET' ? 'plan_required' : 'conflict',
          'message': 'no',
        },
      },
    );
    final get = await repo.settings();
    expect(get.failureOrNull?.code, 'plan_required');
    expect(get.failureOrNull?.kind, FailureKind.forbidden);
    final put = await repo.putSettings(
      const SettingsPut(settings: {'a': 1}, revision: 2),
    );
    expect(put.failureOrNull?.code, 'conflict');
    expect(last().data, {
      'settings': {'a': 1},
      'revision': 2,
    });

    cloud.handler = (o) => (204, <String, dynamic>{});
    expect((await repo.deleteSettings()).isOk, isTrue);
    expect(last().method, 'DELETE');
    expect(last().path, '/v1/me/settings');
  });

  test('history needs no account: no bearer, the stream is the key', () async {
    cloud.handler = (o) => (200, homesFixture('history_page.json'));
    final page = await repo.history('str/eam', before: 'b', limit: 20);
    expect(page.valueOrNull?.entries, hasLength(1));
    expect(last().path, '/v1/history/str%2Feam');
    expect(last().queryParameters, {'before': 'b', 'limit': 20});
    expect(last().headers.containsKey('Authorization'), isFalse);
  });

  test('offline is a failure, never a throw', () async {
    cloud.handler = (o) =>
        throw DioException.connectionError(requestOptions: o, reason: 'down');
    final r = await repo.homes();
    expect(r.failureOrNull?.kind, FailureKind.offline);
  });
}

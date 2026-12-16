import 'dart:convert';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/remote/remote_pair.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:camstead/features/pairing/domain/pending_pair.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../core/hub/real_hub_repository_test.dart'
    show FakeAdapter, down, fixture;
import '../../helpers/fakes.dart';

const _key = 'Zm9vYmFyYmF6cXV4Zm9vYmFyYmF6cXV4Zm9vYmFyYmE';
const _token = 'phone-made-token';

/// Access requests from the asking phone's side (ADR 0107): `requests: 1`
/// and the hash of a token it made; a long poll with that token; the
/// request kept in the secret store across launches.
void main() {
  late AppDatabase db;
  late MemorySecretStore secrets;
  late HubSessions sessions;
  late List<RequestOptions> sent;

  /// The hub at home: what each request gets, by `METHOD path`.
  late Map<String, (int, Object?)> answers;
  var home = true;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await LocalPrefs.open();
    db = AppDatabase.memory();
    secrets = MemorySecretStore();
    sent = [];
    home = true;
    answers = {'GET /v1/hub': (200, fixture('hub.json'))};
    sessions = HubSessions(
      store: HubStore(dao: db.hubsDao, secrets: secrets),
      prefs: prefs,
      open: (
        hub,
        token, {
        required onAddressChanged,
        required onUnauthorized,
        required onReachChanged,
      }) => fakeHub(role: hub.role),
      openDemo: fakeHub,
    );
  });
  tearDown(() => db.close());

  HubClient client(HubAddress a, String pin, [String? token]) => HubClient(
    address: a,
    pin: pin,
    dio:
        Dio(
            BaseOptions(
              baseUrl: a.baseUri.toString(),
              headers: {
                'Authorization': ?(token == null ? null : 'Bearer $token'),
              },
            ),
          )
          ..httpClientAdapter = FakeAdapter(a, (a, o) async {
            if (!home) throw down(o);
            sent.add(o);
            final answer = answers['${o.method} ${o.path}'];
            if (answer == null) throw StateError('${o.method} ${o.path}');
            return answer;
          }),
  );

  PairingRepository repo({RemoteAsker? ask, RemoteStatus? status}) =>
      PairingRepository(
        identity: DeviceIdentity(secrets: MemorySecretStore()),
        sessions: sessions,
        clock: testClock,
        secrets: secrets,
        clientFor: client,
        tokenClientFor: client,
        askRemotely: ask,
        statusRemotely: status,
        newToken: () => _token,
      );

  final link = PairLink.parse(
    'camstead://pair?v=1&h=0192a8f0-0000-7000-8000-000000000001&n=Home'
    '&a=192.168.1.76:8443&fp=AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE'
    '&c=q83vEjRWeJq83vEjRWeJq83vEjRWeJq83vEjRWeJq80&k=$_key'
    '&r=https%3A%2F%2Fhelper.test',
  );
  const requestId = '0192a8f0-0000-7000-8000-0000000000f1';
  const statusPath = 'GET /v1/pair/requests/$requestId';

  test('the link is kept as it was given', () {
    expect(PairLink.parse(link.raw), link);
  });

  test('a console code asks, with the hash of a token it made', () async {
    answers['POST /v1/pair'] = (202, fixture('pair_requested.json'));
    final r = await repo().start(link);
    final step = r.valueOrNull;
    expect(step, isA<Waiting>());
    final pending = (step! as Waiting).pending;
    expect(pending.requestId, requestId);
    expect(pending.address, const HubAddress('192.168.1.76'));
    final body = asJson(sent.last.data);
    expect(body['requests'], 1);
    expect(body['tokenHash'], remoteTokenHash(_token));
    expect(jsonEncode(body), isNot(contains(_token)), reason: 'never sent');
    expect(sessions.hasHub, isFalse, reason: 'not paired yet');
    // Kept (token and all) for the next launch.
    final kept = await repo().pending();
    expect(kept, pending);
    expect(kept.toString(), isNot(contains(_token)));
    expect(
      await secrets.read(PairingRepository.pendingKey),
      contains(_token),
      reason: 'the secret store holds it',
    );
  });

  test('an invite still pairs at once with the hub token', () async {
    answers['POST /v1/pair'] = (200, fixture('pair_response.json'));
    final step = (await repo().start(link)).valueOrNull;
    expect(step, isA<PairedNow>());
    expect(sessions.activeHub?.role, HubRole.owner);
    expect(await repo().pending(), isNull);
  });

  test('it long polls with its own token, then pairs with it', () async {
    answers['POST /v1/pair'] = (202, fixture('pair_requested.json'));
    final r = repo();
    final pending = ((await r.start(link)).valueOrNull! as Waiting).pending;
    answers[statusPath] = (200, fixture('pair_request_status.json'));
    final waiting = await r.status(pending, wait: const Duration(seconds: 25));
    expect(waiting.valueOrNull?.state, PairRequestState.pending);
    final poll = sent.last;
    expect(poll.queryParameters['wait'], 25);
    expect(poll.headers['Authorization'], 'Bearer $_token');
    expect(poll.receiveTimeout, greaterThan(const Duration(seconds: 25)));

    answers[statusPath] = (200, fixture('pair_request_status_approved.json'));
    final approved = (await r.status(pending)).valueOrNull!;
    expect(approved.state, PairRequestState.approved);
    final hub = (await r.complete(pending, approved)).valueOrNull!;
    expect(hub.role, HubRole.viewer);
    expect(hub.deviceId, '0192a8f0-0000-7000-8000-0000000000d4');
    expect(sessions.activeHub?.id, hub.id);
    expect(await secrets.read(HubStore.tokenKey(hub.id)), _token);
    expect(await r.pending(), isNull, reason: 'done with');
  });

  group('a link naming a hub this phone has (2026-12-10)', () {
    final impostor = PairLink.parse(
      link.raw.replaceFirst(
        link.fingerprint,
        'ZZZZEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE',
      ),
    );

    test('another certificate: refused before anything is sent', () async {
      answers['POST /v1/pair'] = (200, fixture('pair_response.json'));
      expect((await repo().start(link)).valueOrNull, isA<PairedNow>());
      final before = sessions.activeHub;
      sent.clear();
      var asked = 0;
      final r = repo(
        ask: (_) async {
          asked++;
          return const Err(AppFailure(FailureKind.offline));
        },
      );
      expect(r.pinnedElsewhere(impostor), isTrue);
      expect((await r.start(impostor)).failureOrNull, hubPinnedElsewhere);
      expect((await r.pair(impostor)).failureOrNull, hubPinnedElsewhere);
      expect(sent, isEmpty);
      expect(asked, 0);
      expect(sessions.hubs.single, before);
      expect(await secrets.read(HubStore.tokenKey(link.hubId)), isNotNull);
    });

    test('the same hub pairs again', () async {
      answers['POST /v1/pair'] = (200, fixture('pair_response.json'));
      expect((await repo().start(link)).valueOrNull, isA<PairedNow>());
      expect(repo().pinnedElsewhere(link), isFalse);
      expect((await repo().start(link)).valueOrNull, isA<PairedNow>());
      expect(sessions.hubs, hasLength(1));
    });

    test('an approval for an id paired meanwhile is refused', () async {
      answers['POST /v1/pair'] = (202, fixture('pair_requested.json'));
      final r = repo();
      final pending =
          ((await r.start(impostor)).valueOrNull! as Waiting).pending;
      answers['POST /v1/pair'] = (200, fixture('pair_response.json'));
      expect((await r.start(link)).valueOrNull, isA<PairedNow>());
      answers[statusPath] = (200, fixture('pair_request_status_approved.json'));
      final approved = (await r.status(pending)).valueOrNull!;
      expect(
        (await r.complete(pending, approved)).failureOrNull,
        hubPinnedElsewhere,
      );
      expect(sessions.hubs.single.fingerprint, link.fingerprint);
      expect(await r.pending(), isNull);
    });
  });

  test('a denial or a forgotten request reads as such', () async {
    answers['POST /v1/pair'] = (202, fixture('pair_requested.json'));
    final r = repo();
    final pending = ((await r.start(link)).valueOrNull! as Waiting).pending;
    answers[statusPath] = (200, fixture('pair_request_status_denied.json'));
    expect(
      (await r.status(pending)).valueOrNull?.state,
      PairRequestState.denied,
    );
    answers[statusPath] = (
      404,
      {
        'error': {'code': 'not_found', 'message': 'request not found'},
      },
    );
    expect((await r.status(pending)).failureOrNull?.kind, FailureKind.notFound);
  });

  test('Cancel tells the hub with its token, and forgets it', () async {
    answers['POST /v1/pair'] = (202, fixture('pair_requested.json'));
    final r = repo();
    final pending = ((await r.start(link)).valueOrNull! as Waiting).pending;
    answers['DELETE /v1/pair/requests/$requestId'] = (204, null);
    await r.cancel(pending);
    expect(sent.last.method, 'DELETE');
    expect(sent.last.headers['Authorization'], 'Bearer $_token');
    expect(await r.pending(), isNull);
  });

  test('away from home it asks and polls through the helper', () async {
    home = false;
    PendingPair? polled;
    final r = repo(
      ask: (l) async => Ok(
        RemotePairRequested(
          requested: PairRequested.fromJson(
            asJson(fixture('pair_requested.json')),
          ),
          token: 'away-token',
        ),
      ),
      status: (p) async {
        polled = p;
        return const Ok(PairRequestStatus(state: PairRequestState.pending));
      },
    );
    final pending = ((await r.start(link)).valueOrNull! as Waiting).pending;
    expect(pending.away, isTrue);
    expect(pending.token, 'away-token');
    expect(
      (await r.status(pending)).valueOrNull?.state,
      PairRequestState.pending,
    );
    expect(polled, pending);
  });

  test(
    'a phone that left home after asking polls through the helper',
    () async {
      answers['POST /v1/pair'] = (202, fixture('pair_requested.json'));
      var remote = 0;
      final r = repo(
        status: (p) async {
          remote++;
          return const Ok(PairRequestStatus(state: PairRequestState.pending));
        },
      );
      final pending = ((await r.start(link)).valueOrNull! as Waiting).pending;
      home = false;
      expect(
        (await r.status(pending)).valueOrNull?.state,
        PairRequestState.pending,
      );
      expect(remote, 1);
    },
  );

  test('Cancel away from home only forgets it here', () async {
    final pending = PendingPair(
      link: link.raw,
      requestId: requestId,
      token: _token,
      expiresAt: testNow.add(const Duration(hours: 24)),
      hub: HubInfo.fromJson(asJson(fixture('hub.json'))),
    );
    await secrets.write(PairingRepository.pendingKey, pending.encode());
    final r = repo();
    await r.cancel(pending);
    expect(sent, isEmpty);
    expect(await r.pending(), isNull);
  });
}

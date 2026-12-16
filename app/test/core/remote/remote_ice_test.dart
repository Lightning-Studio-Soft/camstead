import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/remote/relay.dart';
import 'package:camstead/core/remote/remote_ice.dart';
import 'package:camstead/core/remote/remote_session.dart';
import 'package:camstead/core/remote/signed_envelope.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';

import '../hub/real_hub_repository_test.dart' show FakeAdapter, fixture;
import 'fakes.dart';

/// ICE through the rendezvous and the relay allowance (ADR 0015).
void main() {
  final iceFixture = asJson(
    jsonDecode(
      File('../contracts/fixtures/signaling/ice.json').readAsStringSync(),
    ),
  );

  late RemoteHarness h;
  setUp(() async {
    h = RemoteHarness();
    await h.prepare();
  });

  /// The hub: checks the device's `ice` request, answers [body] signed by
  /// [by].
  void hubAnswers(Json body, {DeviceIdentity? by}) {
    h.signal.onSend = (j) async {
      final request = await SignedEnvelope(clock: remoteClock).open(
        envelope: j['envelope'] as Json,
        from: h.hub.deviceId,
        publicKey: await h.identity.publicKey(),
        sessionId: j['sessionId'] as String,
        afterSeq: 0,
      );
      expect(request, iceFixture['request']);
      final reply = await SignedEnvelope(clock: remoteClock).seal(
        identity: by ?? h.hubIdentity,
        from: h.hub.id,
        sessionId: j['sessionId'] as String,
        seq: 1,
        body: body,
      );
      h.signal.input.add(
        jsonEncode({
          'type': 'signal',
          'sessionId': j['sessionId'],
          'envelope': reply,
        }),
      );
    };
  }

  Future<Result<IceConfig>> fetch() => fetchRemoteIce(
    hub: h.hub,
    identity: h.identity,
    clock: remoteClock,
    rendezvous: Uri.parse('ws://rv.test/v1/device?role=device'),
    connectSignal: (_) async => h.signal,
    newSessionId: () => 's-ice',
    timeout: const Duration(milliseconds: 300),
  );

  test("the hub's signed ice body, as in the fixture", () async {
    hubAnswers(asJson(iceFixture['reply']));
    final ice = (await fetch()).valueOrNull!;
    expect(ice.hasTurn, isTrue);
    expect(ice.relay?.state, RelayState.ok);
    expect(ice.relay?.used, closeTo(0.12, 0.001));
    expect(h.signal.sent.single['type'], 'connect');
    expect(h.signal.closed, isTrue);
  });

  test(
    'a relay error before the connect is sent is answered, never thrown',
    () async {
      // The hub is off: the rendezvous says so while the ask is being signed.
      h.signal.onSend = null;
      h.signal.input.add(jsonEncode({'type': 'error', 'code': 'hub_offline'}));
      final r = await fetch();
      expect(r.failureOrNull?.code, 'rendezvous_unavailable');
    },
  );

  test('a guest outside their hours hears so from the hub', () async {
    hubAnswers({'kind': 'error', 'code': 'outside_hours'});
    expect((await fetch()).failureOrNull?.kind, FailureKind.outsideHours);
  });

  test('an answer from another key, or of another kind, fails', () async {
    hubAnswers(
      asJson(iceFixture['reply']),
      by: DeviceIdentity(secrets: MemorySecretStore()),
    );
    expect((await fetch()).failureOrNull?.kind, FailureKind.pinMismatch);
    h = RemoteHarness();
    await h.prepare();
    hubAnswers({'kind': 'ack'});
    expect((await fetch()).isOk, isFalse);
  });

  test(
    'away with expired credentials: fresh ones first, then the session',
    () async {
      h.peer.response = (r) => fixture('camera_list.json');
      final fetched = <Uri>[];
      final targets = <RemoteTarget>[];
      final repo = RealHubRepository(
        hub: h.hub,
        token: 'token',
        clock: remoteClock,
        openRemote: (to) {
          targets.add(to);
          return h.open();
        },
        fetchIce: (hub, rendezvous) async {
          fetched.add(rendezvous);
          return Ok(IceConfig.fromJson(asJson(iceFixture['reply'])));
        },
        clientFactory: (a, {token}) => HubClient(
          address: a,
          pin: h.hub.fingerprint,
          dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
            ..httpClientAdapter = FakeAdapter(
              a,
              (a, o) async => throw DioException.connectionError(
                requestOptions: o,
                reason: 'away',
              ),
            ),
        ),
      );
      expect((await repo.cameras()).isOk, isTrue);
      expect(fetched, hasLength(1));
      // The session used the TURN server the hub just gave.
      expect(
        targets.single.iceServers.toString(),
        contains('turn:turn.cloudflare.com'),
      );
      expect(repo.relay?.state, RelayState.ok);
      await repo.dispose();
    },
  );

  group('selectedPairIsRelayed', () {
    StatsReport r(String id, String type, Map<String, dynamic> v) =>
        StatsReport(id, type, 0, v);

    test('reads the transport, else the nominated pair', () {
      final relayed = [
        r('t', 'transport', {'selectedCandidatePairId': 'p'}),
        r('p', 'candidate-pair', {
          'localCandidateId': 'l',
          'state': 'succeeded',
        }),
        r('l', 'local-candidate', {'candidateType': 'relay'}),
      ];
      expect(selectedPairIsRelayed(relayed), isTrue);
      final direct = [
        r('p', 'candidate-pair', {
          'localCandidateId': 'l',
          'state': 'succeeded',
          'nominated': true,
        }),
        r('l', 'local-candidate', {'candidateType': 'srflx'}),
      ];
      expect(selectedPairIsRelayed(direct), isFalse);
      expect(selectedPairIsRelayed(const []), isFalse);
    });
  });
}

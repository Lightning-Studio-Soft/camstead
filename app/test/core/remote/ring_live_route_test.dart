import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_read_cache.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/remote/remote_session.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';

import '../hub/real_hub_repository_test.dart'
    show FakeAdapter, Handler, fixture;
import 'fakes.dart';

/// The live view opened from a ring, the link down (ADR 0023, 2026-12-17):
/// the live request goes home as before and through the helper the moment
/// its session is up; the first answer wins, and the hub keeps one session.
void main() {
  // An offer gathered with STUN: it can connect from away too.
  const awayOffer = LiveOffer(
    stream: 'sub',
    sdp:
        'v=0\r\n'
        'a=candidate:1 1 udp 2122260223 10.0.2.16 40000 typ host\r\n'
        'a=candidate:2 1 udp 1686052607 203.0.113.7 40000 typ srflx '
        'raddr 10.0.2.16 rport 40000\r\n',
  );
  const lanSession = '0192a8f0-0000-7000-8000-0000000000a1';

  late RemoteHarness h;
  late List<String> lan;
  late int opened;

  RealHubRepository repo(
    Handler handler, {
    Future<RemoteSession> Function()? open,
  }) => RealHubRepository(
    hub: h.hub,
    token: 'token',
    cache: HubReadCache(hubId: h.hub.id)..lastRoute = LastRoute.lan,
    openRemote: (_) {
      opened++;
      return (open ?? h.open)();
    },
    clientFactory: (a, {token}) => HubClient(
      address: a,
      pin: h.hub.fingerprint,
      dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
        ..httpClientAdapter = FakeAdapter(a, (a, o) {
          lan.add('${o.method} ${o.path}');
          return handler(a, o);
        }),
    ),
    // The link stays down: the socket never connects.
    connector: (_) => Completer<Never>().future,
  );

  setUp(() async {
    h = RemoteHarness();
    await h.prepare();
    h.peer.response = (r) => switch (r['path']) {
      '/v1/cameras/c1/live' => {'sessionId': 'helper-session', 'sdp': 'a'},
      _ => <String, dynamic>{},
    };
    lan = [];
    opened = 0;
  });

  List<Object?> helperPaths() => [
    for (final r in h.peer.requests)
      if (r['path'] != '/v1/ws') '${r['method']} ${r['path']}',
  ];

  test('away, the link down: the live request goes through the helper '
      "the moment it's up, not after home's timeout", () async {
    // The phone is on 5G: home never answers.
    final r = repo((a, o) => Completer<(int, Object?)>().future);
    expect(r.iceServers, isNotEmpty, reason: 'the offer must work away');
    final answer = await r
        .startLive('c1', awayOffer)
        .timeout(const Duration(seconds: 2));
    expect(answer.valueOrNull?.sessionId, 'helper-session');
    expect(r.isRemote, isTrue);
    expect(helperPaths(), ['POST /v1/cameras/c1/live']);
    expect(lan, ['POST /v1/cameras/c1/live'], reason: 'home tried as before');
    await r.dispose();
  });

  test('at home: home answers first, the live session is there and the '
      "helper's late session is closed", () async {
    final helperLate = Completer<void>();
    final r = repo(
      (a, o) async => (200, fixture('live_answer.json')),
      open: () async {
        await helperLate.future;
        return await h.open();
      },
    );
    final answer = await r
        .startLive('c1', awayOffer)
        .timeout(const Duration(seconds: 2));
    expect(answer.valueOrNull?.sessionId, lanSession);
    expect(r.isRemote, isFalse);
    helperLate.complete();
    await pumpEventQueue(times: 50);
    await Future<void>.delayed(const Duration(milliseconds: 50));
    expect(h.peer.closed, isTrue);
    expect(r.isRemote, isFalse);
    expect(helperPaths(), isEmpty, reason: 'one session, at home');
    await r.dispose();
  });

  test('home answers after the helper won: its session is ended there, '
      'the hub keeps one', () async {
    final homeLate = Completer<void>();
    final r = repo((a, o) async {
      if (o.method == 'POST') await homeLate.future;
      return o.method == 'POST'
          ? (200, fixture('live_answer.json'))
          : (204, null);
    });
    final answer = await r
        .startLive('c1', awayOffer)
        .timeout(const Duration(seconds: 2));
    expect(answer.valueOrNull?.sessionId, 'helper-session');
    homeLate.complete();
    await pumpEventQueue(times: 50);
    expect(lan, ['POST /v1/cameras/c1/live', 'DELETE /v1/live/$lanSession']);
    expect(helperPaths(), ['POST /v1/cameras/c1/live']);
    expect(r.isRemote, isTrue);
    await r.dispose();
  });

  test('home answered lately: the live request goes there alone', () async {
    final r = repo((a, o) async {
      if (o.path.endsWith('/live')) return (200, fixture('live_answer.json'));
      return (200, fixture('camera_list.json'));
    });
    expect((await r.cameras()).isOk, isTrue);
    expect(r.iceServers, isEmpty);
    final answer = await r.startLive('c1', awayOffer);
    expect(answer.valueOrNull?.sessionId, lanSession);
    expect(opened, 0, reason: 'no helper session at home');
    await r.dispose();
  });

  test('an offer for home only goes home, never through the helper', () async {
    final r = repo((a, o) async => (200, fixture('live_answer.json')));
    final answer = await r.startLive(
      'c1',
      const LiveOffer(stream: 'sub', sdp: 'v=0'),
    );
    expect(answer.valueOrNull?.sessionId, lanSession);
    expect(opened, 0);
    await r.dispose();
  });

  test('neither answers: the request fails as offline', () async {
    final r = repo(
      (a, o) async => throw DioException.connectionTimeout(
        timeout: const Duration(seconds: 5),
        requestOptions: o,
      ),
      open: () async => throw const AppFailure(FailureKind.offline),
    );
    final answer = await r
        .startLive('c1', awayOffer)
        .timeout(const Duration(seconds: 2));
    expect(answer.failureOrNull?.kind, FailureKind.offline);
    expect(helperPaths(), isEmpty);
    await r.dispose();
  });
}

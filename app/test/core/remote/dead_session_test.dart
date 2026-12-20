import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_read_cache.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/remote/remote_session.dart';
import 'package:clock/clock.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';

import '../hub/real_hub_repository_test.dart'
    show FakeAdapter, Handler, fixture;
import 'fakes.dart';

/// The app back in front, or opened from an alert, away from home (ADR
/// 0125): the hub ended the session while the phone slept and the phone
/// doesn't know. Nothing waits on it; one that still works stays.
void main() {
  late DateTime now;
  late List<RemoteHarness> hubs;
  late int opened;
  late Completer<void> homeUp;

  const offer = LiveOffer(
    stream: 'sub',
    sdp:
        'v=0\r\n'
        'a=candidate:2 1 udp 1686052607 203.0.113.7 40000 typ srflx '
        'raddr 10.0.2.16 rport 40000\r\n',
  );

  setUp(() async {
    now = DateTime.utc(2026, 10, 5, 12);
    opened = 0;
    homeUp = Completer();
    hubs = [];
    for (var i = 0; i < 2; i++) {
      final h = RemoteHarness(clock: Clock(() => now));
      await h.prepare();
      h.peer.response = (r) => switch (r['path']) {
        '/v1/cameras/c1/live' => {'sessionId': 'live-$i', 'sdp': 'a'},
        '/v1/cameras' => fixture('camera_list.json'),
        _ => <String, dynamic>{},
      };
      hubs.add(h);
    }
  });

  RealHubRepository repo({Future<RemoteSession> Function(int n)? open}) {
    Future<(int, Object?)> lan(Object? a, RequestOptions o) async {
      await homeUp.future; // out of reach until the test says
      return (200, fixture('hub.json'));
    }

    final Handler handler = lan;
    return RealHubRepository(
      hub: hubs.first.hub,
      token: 'token',
      clock: Clock(() => now),
      cache: HubReadCache(hubId: hubs.first.hub.id)
        ..lastRoute = LastRoute.remote,
      openRemote: (_) {
        final n = opened++;
        return open?.call(n) ?? hubs[n].open();
      },
      clientFactory: (a, {token}) => HubClient(
        address: a,
        pin: hubs.first.hub.fingerprint,
        dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
          ..httpClientAdapter = FakeAdapter(a, handler),
      ),
      connector: (_) => Completer<Never>().future,
    );
  }

  /// Online through the helper, then asleep for [slept].
  Future<RealHubRepository> asleep(
    Duration slept, {
    Future<RemoteSession> Function(int n)? open,
  }) async {
    final r = repo(open: open);
    final online = r.updates.firstWhere(
      (u) => u is LinkChanged && u.link == HubLink.online,
    );
    r.connect();
    await online;
    await pumpEventQueue();
    hubs.first.peer.requests.clear();
    now = now.add(slept);
    return r;
  }

  List<Object?> live(RemoteHarness h) => [
    for (final r in h.peer.requests)
      if ('${r['path']}'.endsWith('/live')) r['path'],
  ];

  test('a dead session: the live request goes through a new one, never '
      'into the old', () async {
    final r = await asleep(const Duration(minutes: 2));
    hubs.first.peer.silent = true;
    r.hurry();
    final answer = await r
        .startLive('c1', offer)
        .timeout(const Duration(seconds: 2));
    expect(answer.valueOrNull?.sessionId, 'live-1');
    expect(live(hubs.first), isEmpty);
    expect(live(hubs.last), hasLength(1), reason: 'sent once');
    expect(opened, 2);
    expect(hubs.first.peer.closed, isTrue);
    await pumpEventQueue();
    expect(r.link, HubLink.online, reason: 'live updates moved too');
    await r.dispose();
  });

  test('just back in front, no alert: the same, a moment later', () async {
    final r = await asleep(const Duration(seconds: 11));
    hubs.first.peer.silent = true;
    r.hurry(helperAfter: const Duration(milliseconds: 20));
    // Not one of the reads this phone keeps: the hub must answer.
    final picture = await r.snapshot('c1').timeout(const Duration(seconds: 2));
    expect(picture.isOk, isTrue);
    expect(opened, 2);
    await r.dispose();
  });

  group('a try from before the phone slept', () {
    const unreachable = AppFailure(
      FailureKind.offline,
      code: rendezvousUnreachable,
    );

    /// The session ended in the background and [second] is what became of
    /// the try that followed, under way when the phone slept.
    Future<RealHubRepository> trying(Future<RemoteSession> second) async {
      final r = await asleep(
        Duration.zero,
        open: (n) => switch (n) {
          0 => hubs.first.open(),
          1 => second,
          _ => hubs.last.open(),
        },
      );
      await hubs.first.peer.close();
      await until(() => opened == 2);
      now = now.add(const Duration(minutes: 2));
      return r;
    }

    test('it never ends: an alert does not wait for it', () async {
      final r = await trying(Completer<RemoteSession>().future);
      r.hurry();
      final answer = await r
          .startLive('c1', offer)
          .timeout(const Duration(seconds: 2));
      expect(answer.valueOrNull?.sessionId, 'live-1');
      expect(live(hubs.last), hasLength(1));
      expect(opened, 3);
      await until(() => r.link == HubLink.online);
      await r.dispose();
    });

    test('it fails as the phone wakes: the request does not', () async {
      final second = Completer<RemoteSession>();
      final r = await trying(second.future);
      r.hurry();
      final answer = r.startLive('c1', offer);
      second.completeError(unreachable);
      expect(
        (await answer.timeout(const Duration(seconds: 2)))
            .valueOrNull
            ?.sessionId,
        'live-1',
      );
      await r.dispose();
    });

    test('it comes up after all: closed, the first one up stays', () async {
      final second = Completer<RemoteSession>();
      final r = await trying(second.future);
      r.hurry();
      expect((await r.startLive('c1', offer)).isOk, isTrue);
      final late = RemoteHarness(clock: Clock(() => now));
      await late.prepare();
      second.complete(await late.open());
      await until(() => late.peer.closed);
      expect(hubs.last.peer.closed, isFalse);
      await r.dispose();
    });
  });

  test('the network is not back yet when the phone wakes: tried again, '
      'while someone waits only', () async {
    final r = await asleep(
      Duration.zero,
      open: (n) async => switch (n) {
        0 => await hubs.first.open(),
        1 || 2 => throw const AppFailure(
          FailureKind.offline,
          code: rendezvousUnreachable,
        ),
        _ => await hubs.last.open(),
      },
    );
    now = now.add(const Duration(minutes: 2));
    r.hurry();
    await hubs.first.peer.close();
    final answer = await r
        .startLive('c1', offer)
        .timeout(const Duration(seconds: 3));
    expect(answer.valueOrNull?.sessionId, 'live-1');
    expect(opened, 4);
    await until(() => r.link == HubLink.online);
    await r.dispose();
  });

  test('a session that still answers stays', () async {
    final r = await asleep(const Duration(minutes: 2));
    r.hurry(helperAfter: const Duration(seconds: 1));
    final answer = await r
        .startLive('c1', offer)
        .timeout(const Duration(seconds: 2));
    expect(answer.valueOrNull?.sessionId, 'live-0');
    expect(opened, 1, reason: 'no second session');
    expect(hubs.first.peer.closed, isFalse);
    expect(hubs.first.peer.requests.first['path'], '/v1/mode');
    await r.dispose();
  });

  test('heard from a moment ago: not even asked', () async {
    final r = await asleep(const Duration(seconds: 3));
    r
      ..hurry()
      ..nudge();
    await pumpEventQueue();
    expect(hubs.first.peer.requests, isEmpty);
    expect(opened, 1);
    await r.dispose();
  });

  test('the old one answers first: the new one is closed', () async {
    final slow = Completer<void>();
    final r = await asleep(
      const Duration(minutes: 2),
      open: (n) async {
        if (n == 1) await slow.future;
        return await hubs[n].open();
      },
    );
    r.hurry();
    expect((await r.startLive('c1', offer)).valueOrNull?.sessionId, 'live-0');
    slow.complete();
    await until(() => opened == 1 || hubs.last.peer.closed);
    expect(hubs.first.peer.closed, isFalse);
    await r.dispose();
  });

  test('neither answers: the request fails as offline, not stuck', () async {
    final r = await asleep(
      const Duration(minutes: 2),
      open: (n) async => n == 0
          ? await hubs.first.open()
          : throw const AppFailure(FailureKind.offline),
    );
    final gone = hubs.first.peer..silent = true;
    r.hurry();
    // libwebrtc notices meanwhile.
    Timer(const Duration(milliseconds: 50), () => unawaited(gone.close()));
    final answer = await r
        .startLive('c1', offer)
        .timeout(const Duration(seconds: 2));
    expect(answer.failureOrNull?.kind, FailureKind.offline);
    await r.dispose();
  });

  test('an action already sent on the dead session is not sent again; a '
      'read is', () async {
    final r = await asleep(Duration.zero);
    hubs.first.peer.silent = true;
    final action = r.startLive('c1', offer);
    final read = r.snapshot('c1');
    await pumpEventQueue();
    now = now.add(const Duration(minutes: 2));
    r.hurry();
    expect(
      (await action.timeout(const Duration(seconds: 2))).failureOrNull?.kind,
      FailureKind.offline,
    );
    expect((await read.timeout(const Duration(seconds: 2))).isOk, isTrue);
    expect(live(hubs.last), isEmpty);
    await r.dispose();
  });

  test('home answers while a live request is on the session: it is '
      'answered before the session closes', () async {
    final r = await asleep(const Duration(seconds: 1));
    final peer = hubs.first.peer..silent = true;
    final answer = r.startLive('c1', offer);
    await pumpEventQueue();
    final request = peer.requests.last;
    r.nudge();
    homeUp.complete();
    await until(() => !r.isRemote);
    expect(peer.closed, isFalse);
    peer.silent = false;
    await peer.send('{"id":${request['id']},"path":"/v1/cameras/c1/live"}');
    expect((await answer).valueOrNull?.sessionId, 'live-0');
    await until(() => peer.closed);
    await r.dispose();
  });
}

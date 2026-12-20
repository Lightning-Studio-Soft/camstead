import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_read_cache.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';

import '../hub/real_hub_repository_test.dart'
    show FakeAdapter, Handler, fixture;
import 'fakes.dart';

/// Opened from a ring (ADR 0023, 2026-12-17): the home network and the
/// helper at once, whichever answers first.
void main() {
  RealHubRepository repo(
    RemoteHarness h,
    HubReadCache cache,
    Handler lan, {
    void Function()? onOpen,
  }) => RealHubRepository(
    hub: h.hub,
    token: 'token',
    cache: cache,
    openRemote: (_) {
      onOpen?.call();
      return h.open();
    },
    clientFactory: (a, {token}) => HubClient(
      address: a,
      pin: h.hub.fingerprint,
      dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
        ..httpClientAdapter = FakeAdapter(a, lan),
    ),
    connector: (_) => Completer<Never>().future,
  );

  test('at home last time but away now: the helper answers at once, not '
      "after the home network's timeouts", () async {
    final h = RemoteHarness();
    await h.prepare();
    h.peer.response = (r) => switch (r['path']) {
      '/v1/cameras' => fixture('camera_list.json'),
      _ => <String, dynamic>{},
    };
    final cache = HubReadCache(hubId: h.hub.id)..lastRoute = LastRoute.lan;
    // The home network never answers (the phone is on 5G).
    final never = Completer<(int, Object?)>();
    final r = repo(h, cache, (a, o) => never.future)..hurry();
    final cams = await r.cameras().timeout(const Duration(seconds: 3));
    expect(cams.valueOrNull?.single.name, 'Living Room');
    expect(r.isRemote, isTrue);
    await r.dispose();
  });

  test('an ordinary launch at home: home answers within its head start, no '
      'session through the helper', () async {
    final h = RemoteHarness();
    await h.prepare();
    var opened = 0;
    final cache = HubReadCache(hubId: h.hub.id)..lastRoute = LastRoute.lan;
    final r = repo(
      h,
      cache,
      (a, o) async => (
        200,
        o.path == '/v1/hub' ? fixture('hub.json') : fixture('mode.json'),
      ),
      onOpen: () => opened++,
    )..connect();
    expect((await r.mode()).isOk, isTrue);
    await Future<void>.delayed(
      HubRepository.homeHeadStart + const Duration(milliseconds: 200),
    );
    expect(opened, 0);
    expect(r.isRemote, isFalse);
    await r.dispose();
  });

  test('an ordinary launch away: the helper after the head start, not after '
      "home's timeouts", () async {
    final h = RemoteHarness();
    await h.prepare();
    h.peer.response = (_) => fixture('mode.json');
    final cache = HubReadCache(hubId: h.hub.id)..lastRoute = LastRoute.lan;
    final r = repo(h, cache, (a, o) => Completer<(int, Object?)>().future)
      ..connect();
    final mode = await r.mode().timeout(const Duration(seconds: 2));
    expect(mode.isOk, isTrue);
    expect(r.isRemote, isTrue);
    await r.dispose();
  });

  test("an alert's tap ends the head start of the launch", () async {
    final h = RemoteHarness();
    await h.prepare();
    var opened = 0;
    final cache = HubReadCache(hubId: h.hub.id)..lastRoute = LastRoute.lan;
    final r = repo(
      h,
      cache,
      (a, o) => Completer<(int, Object?)>().future,
      onOpen: () => opened++,
    )..hurry(helperAfter: const Duration(minutes: 1));
    await pumpEventQueue();
    expect(opened, 0);
    r.hurry();
    await pumpEventQueue();
    expect(opened, 1);
    await r.dispose();
  });

  test('a hub with another certificate at home is never gone around by a '
      'launch', () async {
    final h = RemoteHarness();
    await h.prepare();
    var opened = 0;
    final cache = HubReadCache(hubId: h.hub.id)..lastRoute = LastRoute.lan;
    final r = repo(
      h,
      cache,
      (a, o) async => throw DioException.badCertificate(requestOptions: o),
      onOpen: () => opened++,
    )..connect();
    expect((await r.cameras()).failureOrNull?.kind, FailureKind.pinMismatch);
    expect(opened, 0);
    await r.dispose();
  });

  test('a request sent home before the helper won fails late: the new link '
      'stays up', () async {
    final h = RemoteHarness();
    await h.prepare();
    final sent = Completer<void>();
    final timeout = Completer<void>();
    final cache = HubReadCache(hubId: h.hub.id)..lastRoute = LastRoute.lan;
    final r = repo(h, cache, (a, o) async {
      if (o.method == 'GET') return await Completer<(int, Object?)>().future;
      sent.complete();
      await timeout.future;
      throw DioException.connectionError(requestOptions: o, reason: 'late');
    });
    final early = r.setMode(HubMode.away);
    await sent.future;
    r
      ..connect()
      ..hurry();
    await until(() => r.link == HubLink.online);
    timeout.complete();
    expect((await early).failureOrNull?.kind, FailureKind.offline);
    expect(r.link, HubLink.online);
    expect(r.isRemote, isTrue);
    await r.dispose();
  });

  test('home answers after the helper won: back home', () async {
    final h = RemoteHarness();
    await h.prepare();
    final late = Completer<void>();
    final cache = HubReadCache(hubId: h.hub.id)..lastRoute = LastRoute.lan;
    final r = repo(h, cache, (a, o) async {
      await late.future;
      return (200, fixture('hub.json'));
    })..hurry();
    await r.setMode(HubMode.away);
    expect(r.isRemote, isTrue);
    late.complete();
    await until(() => h.peer.closed);
    expect(r.isRemote, isFalse);
    await r.dispose();
  });

  test(
    'home answers first: the helper session is closed, the LAN used',
    () async {
      final h = RemoteHarness();
      await h.prepare();
      // The helper takes longer than home.
      h.signal.onSend = (_) async {};
      final cache = HubReadCache(hubId: h.hub.id)..lastRoute = LastRoute.lan;
      final lan = <String>[];
      final r = repo(h, cache, (a, o) async {
        lan.add(o.path);
        return (
          200,
          o.path == '/v1/hub' ? fixture('hub.json') : fixture('mode.json'),
        );
      })..hurry();
      expect((await r.mode().timeout(const Duration(seconds: 3))).isOk, isTrue);
      expect(r.isRemote, isFalse);
      expect(lan, contains('/v1/mode'));
      await r.dispose();
    },
  );
}

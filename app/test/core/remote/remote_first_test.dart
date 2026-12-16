import 'dart:async';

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

/// Which way first (ADR 0120): the way that worked last.
void main() {
  RealHubRepository repo(
    RemoteHarness h,
    HubReadCache cache,
    Handler lan, {
    Future<RemoteSession> Function()? open,
  }) => RealHubRepository(
    hub: h.hub,
    token: 'token',
    cache: cache,
    openRemote: (_) => (open ?? h.open)(),
    clientFactory: (a, {token}) => HubClient(
      address: a,
      pin: h.hub.fingerprint,
      dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
        ..httpClientAdapter = FakeAdapter(a, lan),
    ),
    connector: (_) => Completer<Never>().future,
  );

  test("away last time: through the helper first, not after the LAN's "
      'timeouts; home is checked in the background', () async {
    final h = RemoteHarness();
    await h.prepare();
    h.peer.response = (r) => switch (r['path']) {
      '/v1/cameras' => fixture('camera_list.json'),
      _ => <String, dynamic>{},
    };
    final cache = HubReadCache(hubId: h.hub.id)..lastRoute = LastRoute.remote;
    final lan = <String>[];
    // The home network never answers (on 5G): the old order waited here.
    final never = Completer<(int, Object?)>();
    final r = repo(h, cache, (a, o) {
      lan.add(o.path);
      return never.future;
    });
    final cams = await r.cameras().timeout(const Duration(seconds: 3));
    expect(cams.valueOrNull?.single.name, 'Living Room');
    expect(r.isRemote, isTrue);
    expect(lan, isNot(contains('/v1/cameras')));
    expect(lan, contains('/v1/hub'), reason: 'home probed in the background');
    expect(cache.lastRoute, LastRoute.remote);
    await r.dispose();
  });

  test('the helper fails first: home, as before, and remembered', () async {
    final h = RemoteHarness();
    await h.prepare();
    final cache = HubReadCache(hubId: h.hub.id)..lastRoute = LastRoute.remote;
    var opened = 0;
    final r = repo(
      h,
      cache,
      (a, o) async => (200, fixture('mode.json')),
      open: () {
        opened++;
        throw const AppFailure(FailureKind.offline, message: 'no helper');
      },
    );
    final mode = await r.mode();
    expect(mode.isOk, isTrue);
    expect(opened, greaterThanOrEqualTo(1));
    expect(r.isRemote, isFalse);
    expect(cache.lastRoute, LastRoute.lan);
    await r.dispose();
  });

  test('at home last time: the LAN first and no helper', () async {
    final h = RemoteHarness();
    await h.prepare();
    final cache = HubReadCache(hubId: h.hub.id)..lastRoute = LastRoute.lan;
    var opened = 0;
    final r = repo(
      h,
      cache,
      (a, o) async => (200, fixture('mode.json')),
      open: () {
        opened++;
        return h.open();
      },
    );
    expect((await r.mode()).isOk, isTrue);
    expect(opened, 0);
    expect(r.isRemote, isFalse);
    await r.dispose();
  });

  test('the LAN failing then the helper answering is remembered', () async {
    final h = RemoteHarness();
    await h.prepare();
    h.peer.response = (r) => fixture('mode.json');
    final cache = HubReadCache(hubId: h.hub.id);
    final r = repo(h, cache, (a, o) async {
      throw DioException.connectionError(requestOptions: o, reason: 'off');
    });
    expect((await r.mode()).isOk, isTrue);
    expect(cache.lastRoute, LastRoute.remote);
    await r.dispose();
  });
}

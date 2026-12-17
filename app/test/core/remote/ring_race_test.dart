import 'dart:async';

import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/hub/hub_read_cache.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';

import '../hub/real_hub_repository_test.dart'
    show FakeAdapter, Handler, fixture;
import 'fakes.dart';

/// Opened from a ring (ADR 0023, 2026-12-17): the home network and the
/// helper at once, whichever answers first.
void main() {
  RealHubRepository repo(RemoteHarness h, HubReadCache cache, Handler lan) =>
      RealHubRepository(
        hub: h.hub,
        token: 'token',
        cache: cache,
        openRemote: (_) => h.open(),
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

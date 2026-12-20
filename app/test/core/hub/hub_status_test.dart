import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/api/hub_socket.dart';
import 'package:camstead/core/hub/hub_read_cache.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_status.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/network/phone_network.dart';
import 'package:dio/dio.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../api/hub_socket_test.dart' show FakeConnection;
import 'real_hub_repository_test.dart' show FakeAdapter, Handler, fixture, home;

/// One connection status for the whole app (ADR 0121).
void main() {
  group('HubStatus.from', () {
    HubStatus? from(
      HubLink link, {
      HubRoute route = HubRoute.lan,
      bool demo = false,
      bool onDevice = false,
      DateTime? lastSeen,
    }) => HubStatus.from(
      link: link,
      route: route,
      demo: demo,
      onDevice: onDevice,
      lastSeen: lastSeen,
    );

    test('online: home, VPN or away by route', () {
      expect(from(HubLink.online)?.reach, HubReach.home);
      expect(from(HubLink.online, route: HubRoute.vpn)?.reach, HubReach.vpn);
      expect(from(HubLink.online, route: HubRoute.relay)?.reach, HubReach.away);
      for (final r in [HubReach.home, HubReach.vpn, HubReach.away]) {
        expect(r.connected, isTrue);
      }
    });

    test('connecting, unreachable with last seen, signed out', () {
      expect(from(HubLink.connecting)?.reach, HubReach.connecting);
      final seen = testNow.subtract(const Duration(minutes: 5));
      expect(
        from(HubLink.offline, lastSeen: seen),
        HubStatus(HubReach.unreachable, lastSeen: seen),
      );
      expect(from(HubLink.unauthorized)?.reach, HubReach.signedOut);
      // Last seen only matters while it can't be reached.
      expect(from(HubLink.online, lastSeen: seen)?.lastSeen, isNull);
      for (final r in [
        HubReach.connecting,
        HubReach.unreachable,
        HubReach.signedOut,
      ]) {
        expect(r.connected, isFalse);
      }
    });

    test('the demo and the hub inside this app say nothing', () {
      for (final link in HubLink.values) {
        expect(from(link, demo: true), isNull);
        expect(from(link, onDevice: true), isNull);
      }
    });

    test('of() reads the repository', () {
      final hub = fakeHub();
      expect(HubStatus.of(hub), isNull, reason: 'demo');
    });
  });

  group('hubWhy', () {
    test('a phone with no network first', () {
      expect(
        hubWhy(
          HubReach.unreachable,
          network: PhoneNetwork.none,
          cloud: CloudMode.off,
        ),
        HubWhy.phoneOffline,
      );
      expect(
        hubWhy(HubReach.connecting, network: PhoneNetwork.none),
        HubWhy.phoneOffline,
      );
    });

    test('Home only from the saved away setting', () {
      expect(
        hubWhy(
          HubReach.unreachable,
          network: PhoneNetwork.mobile,
          cloud: CloudMode.off,
        ),
        HubWhy.homeOnly,
      );
    });

    test('else the hub is off or offline', () {
      expect(
        hubWhy(
          HubReach.unreachable,
          network: PhoneNetwork.wifi,
          cloud: CloudMode.camstead,
        ),
        HubWhy.hubOff,
      );
      expect(hubWhy(HubReach.unreachable), HubWhy.hubOff);
    });

    test('nothing while connected, connecting on a network or signed out', () {
      for (final r in [HubReach.home, HubReach.vpn, HubReach.away]) {
        expect(hubWhy(r, network: PhoneNetwork.none), isNull);
      }
      expect(hubWhy(HubReach.connecting, network: PhoneNetwork.wifi), isNull);
      expect(hubWhy(HubReach.signedOut, cloud: CloudMode.off), isNull);
    });
  });

  group('RealHubRepository', () {
    RealHubRepository repo(HubReadCache? cache, Handler handler) {
      final r = RealHubRepository(
        hub: home,
        token: 'tok',
        clock: testClock,
        cache: cache,
        clientFactory: (a, {token}) => HubClient(
          address: a,
          pin: home.fingerprint,
          dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
            ..httpClientAdapter = FakeAdapter(a, handler),
        ),
        connector: (_) => Completer<Never>().future,
      );
      addTearDown(r.dispose);
      return r;
    }

    test('last seen is when the newest saved read was fresh', () async {
      final at = testNow.subtract(const Duration(minutes: 7));
      final cache = HubReadCache(hubId: home.id, clock: testClock)
        ..put('/v1/hub', asJson(fixture('hub.json')), at: at)
        ..put(
          '/v1/hub/mode',
          asJson(fixture('mode.json')),
          at: at.subtract(const Duration(hours: 1)),
        );
      final r = repo(
        cache,
        (a, o) async =>
            throw DioException.connectionError(requestOptions: o, reason: 'x'),
      );
      expect(r.lastSeen, at);
      expect(r.onDevice, isFalse);
      await r.mode();
      await Future<void>.delayed(Duration.zero);
      expect(r.link, HubLink.offline);
      expect(HubStatus.of(r), HubStatus(HubReach.unreachable, lastSeen: at));
    });

    test('an answer is the newest last seen', () async {
      final r = repo(
        HubReadCache(hubId: home.id, clock: testClock),
        (a, o) async => (200, fixture('hub.json')),
      );
      expect(r.lastSeen, isNull);
      await r.hub();
      expect(r.lastSeen, testNow);
    });

    test('a slow read from before the link came up does not take it '
        'down', () {
      fakeAsync((async) {
        final never = Completer<(int, Object?)>();
        final up = Completer<SocketConnection>();
        final r = RealHubRepository(
          hub: home,
          token: 'tok',
          clock: testClock,
          cache: HubReadCache(hubId: home.id, clock: testClock),
          clientFactory: (a, {token}) => HubClient(
            address: a,
            pin: home.fingerprint,
            dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
              ..httpClientAdapter = FakeAdapter(a, (a, o) => never.future),
          ),
          connector: (_) => up.future,
        )..connect();
        unawaited(r.cameras());
        async.elapse(const Duration(seconds: 4));
        up.complete(FakeConnection());
        async.flushMicrotasks();
        expect(r.link, HubLink.online);
        async.elapse(const Duration(seconds: 2));
        expect(r.link, HubLink.online);
        unawaited(r.dispose());
        async.flushMicrotasks();
      });
    });

    test("no answer within 5 s and nothing saved: can't reach", () {
      fakeAsync((async) {
        final never = Completer<(int, Object?)>();
        final r = RealHubRepository(
          hub: home,
          token: 'tok',
          clock: testClock,
          cache: HubReadCache(hubId: home.id, clock: testClock),
          clientFactory: (a, {token}) => HubClient(
            address: a,
            pin: home.fingerprint,
            dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
              ..httpClientAdapter = FakeAdapter(a, (a, o) => never.future),
          ),
          connector: (_) => Completer<Never>().future,
        );
        final links = <HubLink>[];
        r.updates.listen((u) {
          if (u is LinkChanged) links.add(u.link);
        });
        unawaited(r.cameras());
        async.elapse(const Duration(seconds: 4));
        expect(r.link, isNot(HubLink.offline));
        async.elapse(const Duration(seconds: 2));
        expect(r.link, HubLink.offline);
        expect(links, contains(HubLink.offline));
        expect(HubStatus.of(r)?.reach, HubReach.unreachable);
        unawaited(r.dispose());
        async.flushMicrotasks();
      });
    });
  });
}

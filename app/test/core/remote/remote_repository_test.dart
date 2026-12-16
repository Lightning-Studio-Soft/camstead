import 'dart:io';

import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_probe.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:web_socket_channel/web_socket_channel.dart';

import '../api/hub_socket_test.dart' show FakeConnection;
import '../hub/real_hub_repository_test.dart' show FakeAdapter, fixture;
import 'fakes.dart';

void main() {
  test('a healthy LAN never opens remote access or uses STUN', () async {
    final h = RemoteHarness();
    await h.prepare();
    var opened = 0;
    final repo = RealHubRepository(
      hub: h.hub,
      token: 'token',
      openRemote: (_) {
        opened++;
        return h.open();
      },
      clientFactory: (a, {token}) => HubClient(
        address: a,
        pin: h.hub.fingerprint,
        dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
          ..httpClientAdapter = FakeAdapter(
            a,
            (_, o) async => (200, fixture('camera_list.json')),
          ),
      ),
    );
    expect((await repo.cameras()).isOk, isTrue);
    expect(repo.iceServers, isEmpty);
    expect(opened, 0);
    await repo.dispose();
  });

  test(
    'WebSocket wrapper preserves TLS failures without opening remote',
    () async {
      final h = RemoteHarness();
      await h.prepare();
      var opened = 0;
      final repo = RealHubRepository(
        hub: h.hub,
        token: 'token',
        connector: (_) async => throw WebSocketChannelException.from(
          const HandshakeException('pin'),
        ),
        openRemote: (_) {
          opened++;
          return h.open();
        },
        clientFactory: (a, {token}) => HubClient(
          address: a,
          pin: h.hub.fingerprint,
          dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
            ..httpClientAdapter = FakeAdapter(
              a,
              (_, o) async =>
                  throw DioException.badCertificate(requestOptions: o),
            ),
        ),
      );
      final offline = repo.updates.firstWhere(
        (u) => u is LinkChanged && u.link == HubLink.offline,
      );
      repo.connect();
      await offline;
      expect(opened, 0);
      await repo.dispose();
    },
  );

  test(
    'an alternate LAN address with a bad pin also prevents fallback',
    () async {
      final h = RemoteHarness();
      await h.prepare();
      var opened = 0;
      final repo = RealHubRepository(
        hub: h.hub,
        token: 'token',
        openRemote: (_) {
          opened++;
          return h.open();
        },
        clientFactory: (a, {token}) => HubClient(
          address: a,
          pin: h.hub.fingerprint,
          dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
            ..httpClientAdapter = FakeAdapter(a, (_, o) async {
              if (a == h.hub.addresses.first) {
                throw DioException.connectionError(
                  requestOptions: o,
                  reason: 'offline',
                );
              }
              throw DioException.badCertificate(requestOptions: o);
            }),
        ),
      );
      expect(
        (await repo.cameras()).failureOrNull?.kind,
        FailureKind.pinMismatch,
      );
      expect(opened, 0);
      await repo.dispose();
    },
  );

  test('concurrent reads share one remote session after LAN failure', () async {
    final h = RemoteHarness();
    await h.prepare();
    h.peer.response = (r) => switch (r['path']) {
      '/v1/cameras' => fixture('camera_list.json'),
      '/v1/mode' => fixture('mode.json'),
      _ => <String, dynamic>{},
    };
    var opened = 0;
    final repo = RealHubRepository(
      hub: h.hub,
      token: 'LAN-only-secret',
      openRemote: (_) {
        opened++;
        return h.open();
      },
      clientFactory: (a, {token}) => HubClient(
        address: a,
        pin: h.hub.fingerprint,
        dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
          ..httpClientAdapter = FakeAdapter(
            a,
            (a, o) async => throw DioException.connectionError(
              requestOptions: o,
              reason: 'offline',
            ),
          ),
      ),
    );
    final results = await Future.wait([repo.cameras(), repo.mode()]);
    expect(results.every((r) => r.isOk), isTrue);
    expect(opened, 1);
    expect(repo.isRemote, isTrue);
    expect(repo.iceServers, isNotEmpty);
    expect(h.peer.requests.toString(), isNot(contains('LAN-only-secret')));
    await repo.dispose();
    expect(h.peer.closed, isTrue);
  });

  test('a mutation with a lost reply is never replayed', () async {
    final h = RemoteHarness();
    await h.prepare();
    var attempts = 0;
    var opened = 0;
    final repo = RealHubRepository(
      hub: h.hub,
      token: 'token',
      openRemote: (_) {
        opened++;
        return h.open();
      },
      clientFactory: (a, {token}) => HubClient(
        address: a,
        pin: h.hub.fingerprint,
        dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
          ..httpClientAdapter = FakeAdapter(a, (a, o) async {
            attempts++;
            throw DioException(
              requestOptions: o,
              type: DioExceptionType.receiveTimeout,
            );
          }),
      ),
    );
    expect((await repo.createPairingCode()).isOk, isFalse);
    expect(attempts, 1);
    expect(opened, 0);
    await repo.dispose();
  });

  test(
    'LAN certificate mismatch cannot downgrade into a remote retry',
    () async {
      final h = RemoteHarness();
      await h.prepare();
      var opened = 0;
      final repo = RealHubRepository(
        hub: h.hub,
        token: 'token',
        openRemote: (_) {
          opened++;
          return h.open();
        },
        clientFactory: (a, {token}) => HubClient(
          address: a,
          pin: h.hub.fingerprint,
          dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
            ..httpClientAdapter = FakeAdapter(
              a,
              (a, o) async =>
                  throw DioException.badCertificate(requestOptions: o),
            ),
        ),
      );
      expect(
        (await repo.cameras()).failureOrNull?.kind,
        FailureKind.pinMismatch,
      );
      expect(opened, 0);
      await repo.dispose();
    },
  );

  /// A LAN that answers `GET /v1/hub` only while [lan] says so.
  HubClientFactory lanClients(RemoteHarness h, bool Function() lan) =>
      (a, {token}) => HubClient(
        address: a,
        pin: h.hub.fingerprint,
        dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
          ..httpClientAdapter = FakeAdapter(a, (a, o) async {
            if (!lan()) {
              throw DioException(
                requestOptions: o,
                type: DioExceptionType.connectionTimeout,
              );
            }
            return (200, fixture('hub.json'));
          }),
      );

  test('foreground retry returns to LAN and closes the remote peer', () async {
    final h = RemoteHarness();
    await h.prepare();
    var lan = false;
    var opened = 0;
    final local = FakeConnection();
    final repo = RealHubRepository(
      hub: h.hub,
      token: 'token',
      connector: (_) async {
        if (lan) return local;
        throw const SocketException('offline');
      },
      clientFactory: lanClients(h, () => lan),
      openRemote: (_) {
        opened++;
        return h.open();
      },
    );
    final online = repo.updates.firstWhere(
      (u) => u is LinkChanged && u.link == HubLink.online,
    );
    repo.connect();
    await online;
    expect(repo.isRemote, isTrue);
    lan = true;
    final resynced = repo.updates.firstWhere((u) => u is Resynced);
    repo.nudge();
    await resynced;
    expect(repo.isRemote, isFalse);
    expect(repo.iceServers, isEmpty);
    expect(h.peer.closed, isTrue);
    expect(opened, 1);
    await repo.dispose();
  });

  test('a retry while the LAN stays silent keeps the remote session', () async {
    final h = RemoteHarness();
    await h.prepare();
    var opened = 0;
    final repo = RealHubRepository(
      hub: h.hub,
      token: 'token',
      connector: (_) async => throw const SocketException('offline'),
      clientFactory: lanClients(h, () => false),
      openRemote: (_) {
        opened++;
        return h.open();
      },
    );
    final online = repo.updates.firstWhere(
      (u) => u is LinkChanged && u.link == HubLink.online,
    );
    repo.connect();
    await online;
    expect(repo.isRemote, isTrue);
    repo.nudge(); // the camera grid came back, still away from home
    await Future<void>.delayed(const Duration(milliseconds: 200));
    expect(repo.isRemote, isTrue);
    expect(h.peer.closed, isFalse, reason: 'the working session stays');
    expect(opened, 1);
    await repo.dispose();
  });

  group('the hub inside this app (onDevice)', () {
    // As after Use as hub: the hub reported its home-network addresses and
    // a helper, and once answered on one of them.
    Future<(RemoteHarness, PairedHub)> asHubOfTheHome() async {
      final h = RemoteHarness();
      await h.prepare();
      final hub = PairedHub(
        id: h.hub.id,
        name: h.hub.name,
        addresses: const [
          HubAddress('10.0.2.16', 47443),
          HubAddress('10.0.2.15', 47443),
          HubAddress('127.0.0.1', 47443),
        ],
        helperUrl: 'https://helper.test',
        fingerprint: h.hub.fingerprint,
        publicKey: h.hub.publicKey,
        deviceId: h.hub.deviceId,
        role: h.hub.role,
        pairedAt: h.hub.pairedAt,
        lastAddress: const HubAddress('10.0.2.16', 47443),
      );
      return (h, hub);
    }

    test('is reached on loopback, not the addresses it learned', () async {
      final (h, hub) = await asHubOfTheHome();
      final asked = <HubAddress>[];
      final repo = RealHubRepository(
        hub: hub,
        token: 'token',
        onDevice: true,
        openRemote: (_) => h.open(),
        clientFactory: (a, {token}) => HubClient(
          address: a,
          pin: hub.fingerprint,
          dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
            ..httpClientAdapter = FakeAdapter(a, (a, o) async {
              asked.add(a);
              return (200, fixture('camera_list.json'));
            }),
        ),
      );
      expect(repo.address, const HubAddress('127.0.0.1', 47443));
      expect((await repo.cameras()).isOk, isTrue);
      expect(asked, [const HubAddress('127.0.0.1', 47443)]);
      expect(repo.isRemote, isFalse);
      await repo.dispose();
    });

    test(
      'while it restarts: no other address, no helper, back on a nudge',
      () async {
        final (h, hub) = await asHubOfTheHome();
        var up = false;
        var opened = 0;
        final asked = <HubAddress>[];
        final sockets = <Uri>[];
        final local = FakeConnection();
        final repo = RealHubRepository(
          hub: hub,
          token: 'token',
          onDevice: true,
          connector: (uri) async {
            sockets.add(uri);
            if (up) return local;
            throw const SocketException('connection refused');
          },
          openRemote: (_) {
            opened++;
            return h.open();
          },
          clientFactory: (a, {token}) => HubClient(
            address: a,
            pin: hub.fingerprint,
            dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
              ..httpClientAdapter = FakeAdapter(a, (a, o) async {
                asked.add(a);
                if (!up) {
                  throw DioException.connectionError(
                    requestOptions: o,
                    reason: 'refused',
                  );
                }
                return (200, fixture('camera_list.json'));
              }),
          ),
        );
        final offline = repo.updates.firstWhere(
          (u) => u is LinkChanged && u.link == HubLink.offline,
        );
        repo.connect();
        await offline;
        expect((await repo.cameras()).failureOrNull?.kind, FailureKind.offline);
        expect(opened, 0, reason: 'never a session to its own process');
        expect(asked.toSet(), {const HubAddress('127.0.0.1', 47443)});

        // Use as hub turned off: the hub is back, and the app says so.
        up = true;
        final online = repo.updates.firstWhere(
          (u) => u is LinkChanged && u.link == HubLink.online,
        );
        repo.nudge();
        await online.timeout(const Duration(milliseconds: 500));
        expect(sockets.map((u) => u.host).toSet(), {'127.0.0.1'});
        expect(repo.isRemote, isFalse);
        expect(opened, 0);
        await repo.dispose();
      },
    );

    test('another hub with the same addresses still uses them', () async {
      final (h, hub) = await asHubOfTheHome();
      final repo = RealHubRepository(
        hub: hub,
        token: 'token',
        openRemote: (_) => h.open(),
      );
      expect(repo.address, const HubAddress('10.0.2.16', 47443));
      await repo.dispose();
    });

    test('its port went dead (iOS in the background): restarted, then the '
        'request runs again', () async {
      final (h, hub) = await asHubOfTheHome();
      var up = false;
      var revives = 0;
      final repo = RealHubRepository(
        hub: hub,
        token: 'token',
        onDevice: true,
        openRemote: (_) => h.open(),
        revive: () async {
          revives++;
          up = true;
          return true;
        },
        clientFactory: (a, {token}) => HubClient(
          address: a,
          pin: hub.fingerprint,
          dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
            ..httpClientAdapter = FakeAdapter(a, (a, o) async {
              if (!up) {
                throw DioException.connectionError(
                  requestOptions: o,
                  reason: 'connection refused',
                );
              }
              return (200, fixture('camera_list.json'));
            }),
        ),
      );
      expect((await repo.cameras()).isOk, isTrue);
      expect(revives, 1);
      await repo.dispose();
    });

    test('it still answers (another failure): no restart, no retry', () async {
      final (h, hub) = await asHubOfTheHome();
      var asked = 0;
      var revives = 0;
      final repo = RealHubRepository(
        hub: hub,
        token: 'token',
        onDevice: true,
        openRemote: (_) => h.open(),
        revive: () async {
          revives++;
          return false;
        },
        clientFactory: (a, {token}) => HubClient(
          address: a,
          pin: hub.fingerprint,
          dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
            ..httpClientAdapter = FakeAdapter(a, (a, o) async {
              asked++;
              throw DioException.connectionError(
                requestOptions: o,
                reason: 'connection refused',
              );
            }),
        ),
      );
      expect((await repo.cameras()).failureOrNull?.kind, FailureKind.offline);
      expect(revives, 1);
      expect(asked, 1);
      await repo.dispose();
    });
  });

  test('loopback addresses', () {
    expect(const HubAddress('127.0.0.1', 47443).isLoopback, isTrue);
    expect(const HubAddress('localhost').isLoopback, isTrue);
    expect(const HubAddress('::1').isLoopback, isTrue);
    expect(const HubAddress('10.0.2.15').isLoopback, isFalse);
    expect(const HubAddress('192.168.1.76').isLoopback, isFalse);
  });
}

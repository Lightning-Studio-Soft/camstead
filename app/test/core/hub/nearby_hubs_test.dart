import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/hub/nearby_hubs.dart';
import 'package:flutter_test/flutter_test.dart';

/// Real sockets on loopback: a hub as it answers, and what isn't one.
void main() {
  Future<HttpServer> serve(
    String address,
    Object? answer, {
    int port = 0,
  }) async {
    final server = await HttpServer.bindSecure(
      address,
      port,
      SecurityContext()
        ..useCertificateChain('test/fixtures/tls/test_cert.pem')
        ..usePrivateKey('test/fixtures/tls/test_key.pem'),
    );
    addTearDown(() => server.close(force: true));
    server.listen((r) async {
      expect(r.headers.value('authorization'), isNull);
      r.response.statusCode = r.uri.path == '/v1/hub' ? 200 : 404;
      r.response.write(answer is String ? answer : jsonEncode(answer));
      await r.response.close();
    });
    return server;
  }

  Map<String, Object> hub(String id, String name) => {
    'id': id,
    'name': name,
    'publicKey': 'k',
  };

  NearbyHubFinder finder(int port, List<String> hosts) => NearbyHubFinder(
    ports: [port],
    connectTimeout: const Duration(milliseconds: 500),
    hosts: () async => hosts,
  );

  test('finds the hubs that answer, but those of this phone', () async {
    final a = await serve('127.0.0.1', hub('h1', 'Lake house'));
    await serve('127.0.0.2', hub('h2', ' Home '), port: a.port);
    // On the hubs' port, but not hubs; and nothing at .5.
    await serve('127.0.0.3', '<html>a router</html>', port: a.port);
    await serve('127.0.0.4', {'status': 'ok'}, port: a.port);
    final all = [for (var i = 1; i < 6; i++) '127.0.0.$i'];
    expect(await finder(a.port, all).find(), const [
      NearbyHub(id: 'h2', name: 'Home'),
      NearbyHub(id: 'h1', name: 'Lake house'),
    ]);
    expect(await finder(a.port, all).find(except: {'h2'}), const [
      NearbyHub(id: 'h1', name: 'Lake house'),
    ]);
  }, onPlatform: const {'!linux': Skip('127.0.0.2 is up by itself on Linux')});

  // An old Android phone that is the hub of the home has a port of its own.
  test('finds a hub on either port', () async {
    final pc = await serve('127.0.0.1', hub('h1', 'Computer'));
    final phone = await serve('127.0.0.1', hub('h2', 'Old phone'));
    final f = NearbyHubFinder(
      ports: [pc.port, phone.port],
      hosts: () async => ['127.0.0.1'],
    );
    expect((await f.find()).map((h) => h.name), ['Computer', 'Old phone']);
    expect(NearbyHubFinder.homePorts, [8443, 47443]);
  });

  test('a hub at two addresses is one', () async {
    final a = await serve('127.0.0.1', hub('h1', 'Home'));
    await serve('127.0.0.2', hub('h1', 'Home'), port: a.port);
    expect(
      await finder(a.port, ['127.0.0.1', '127.0.0.2']).find(),
      hasLength(1),
    );
  }, onPlatform: const {'!linux': Skip('127.0.0.2 is up by itself on Linux')});

  test('looks at the home network only, never at itself failing', () async {
    final asked = <String>[];
    final f = NearbyHubFinder(
      ports: [1],
      connectTimeout: const Duration(milliseconds: 20),
      addresses: () async {
        asked.add('addresses');
        return [('pdp_ip0', '10.1.2.3'), ('utun4', '10.8.0.2')];
      },
    );
    expect(await f.find(), isEmpty);
    expect(asked, ['addresses']);
    final broken = NearbyHubFinder(
      addresses: () async => throw const SocketException('no interfaces'),
    );
    expect(await broken.find(), isEmpty);
  });

  // eero and Deco routers give a home four /24s: the hub at 192.168.4.20,
  // the phone at 192.168.5.9.
  test('a wider look covers the rest of the four networks around', () {
    final near = NearbyHubFinder.hostsAround(['192.168.5.9'], wider: false);
    expect(near, hasLength(254));
    expect(near.first, '192.168.5.1');
    expect(near.last, '192.168.5.254');
    final wider = NearbyHubFinder.hostsAround(['192.168.5.9'], wider: true);
    expect(wider, hasLength(3 * 254));
    expect(wider, contains('192.168.4.20'));
    expect(wider.first, '192.168.4.1');
    expect(wider.last, '192.168.7.254');
    expect(wider.toSet().intersection(near.toSet()), isEmpty);
    // A cable and Wi-Fi side by side: nothing is asked twice.
    final both = ['10.0.0.2', '10.0.3.4'];
    expect(
      NearbyHubFinder.hostsAround(both, wider: true).toSet(),
      hasLength(2 * 254),
    );
    expect(NearbyHubFinder.hostsAround(const [], wider: true), isEmpty);
  });

  test('which networks count as home', () {
    for (final name in ['en0', 'wlan0', 'eth0', 'enp4s0', 'Wi-Fi', 'wlp3s0']) {
      expect(NearbyHubFinder.isHomeInterface(name), isTrue, reason: name);
    }
    for (final name in [
      'pdp_ip0',
      'rmnet_data1',
      'utun3',
      'docker0',
      'wg0',
      'tailscale0',
      'lo',
    ]) {
      expect(NearbyHubFinder.isHomeInterface(name), isFalse, reason: name);
    }
    for (final a in ['192.168.1.4', '10.0.0.9', '172.16.0.1', '172.31.9.9']) {
      expect(NearbyHubFinder.isPrivateV4(a), isTrue, reason: a);
    }
    for (final a in [
      '172.32.0.1',
      '100.64.0.1',
      '8.8.8.8',
      '169.254.1.1',
      'x',
    ]) {
      expect(NearbyHubFinder.isPrivateV4(a), isFalse, reason: a);
    }
  });
}

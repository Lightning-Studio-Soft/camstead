import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/cert_pinning.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:crypto/crypto.dart';
import 'package:flutter_test/flutter_test.dart';

/// test/fixtures/tls: a self-signed test certificate (not a secret) and its
/// pin as computed by openssl:
///   openssl x509 -outform der | openssl dgst -sha256 -binary | base64url
const opensslPin = 'dmErTEHbWnHchcuu4bowty6xLqIF89jmfQta9OPt9-w';

List<int> derOf(String pem) {
  final body = pem
      .split('\n')
      .where((l) => l.isNotEmpty && !l.startsWith('-----'))
      .join();
  return base64.decode(body);
}

void main() {
  final pem = File('test/fixtures/tls/test_cert.pem').readAsStringSync();
  final der = derOf(pem);

  test(
    'fingerprint is base64url(SHA-256(DER)) without padding, like openssl',
    () {
      expect(certificateFingerprint(der), opensslPin);
      expect(certificateFingerprint(der), isNot(contains('=')));
      expect(
        certificateFingerprint(utf8.encode('abc')),
        base64Url
            .encode(sha256.convert(utf8.encode('abc')).bytes)
            .replaceAll('=', ''),
      );
    },
  );

  test('matchesPin accepts only the pinned certificate', () {
    expect(matchesPin(der, opensslPin), isTrue);
    expect(
      matchesPin(der, '$opensslPin='),
      isTrue,
      reason: 'padding is ignored',
    );
    expect(matchesPin(der, ' $opensslPin\n'), isTrue);
    expect(matchesPin(der, opensslPin.replaceFirst('d', 'e')), isFalse);
    expect(matchesPin(der, opensslPin.substring(1)), isFalse);
    expect(matchesPin(der, ''), isFalse);
    expect(matchesPin([...der, 0], opensslPin), isFalse);
  });

  group('over real TLS (self-signed hub)', () {
    late HttpServer server;
    late HubAddress address;
    var requests = 0;
    String? lastAuth;

    setUpAll(() async {
      final context = SecurityContext()
        ..useCertificateChain('test/fixtures/tls/test_cert.pem')
        ..usePrivateKey('test/fixtures/tls/test_key.pem');
      server = await HttpServer.bindSecure(
        InternetAddress.loopbackIPv4,
        0,
        context,
      );
      address = HubAddress('127.0.0.1', server.port);
      server.listen((req) async {
        requests++;
        lastAuth = req.headers.value('authorization');
        req.response.headers.contentType = ContentType.json;
        req.response.write(
          File('../contracts/fixtures/hub/hub.json').readAsStringSync(),
        );
        await req.response.close();
      });
    });

    tearDownAll(() => server.close(force: true));
    setUp(() {
      requests = 0;
      lastAuth = null;
    });

    test(
      'the pinned certificate connects (no CA, hostname not checked)',
      () async {
        final client = HubClient(
          address: address,
          pin: opensslPin,
          token: 'tok',
        );
        final r = await client.get('/v1/hub', HubInfo.fromJson);
        client.close();
        expect(r.valueOrNull?.name, 'Home');
        expect(lastAuth, 'Bearer tok');
      },
    );

    test('another pin fails before any request (and token) is sent', () async {
      final client = HubClient(
        address: address,
        pin: 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA',
        token: 'tok',
      );
      final r = await client.get('/v1/hub', HubInfo.fromJson);
      client.close();
      expect(r.failureOrNull?.kind, FailureKind.pinMismatch);
      expect(requests, 0);
    });

    test(
      'a plain HttpClient (system trust) refuses the self-signed cert',
      () async {
        final c = HttpClient();
        await expectLater(() async {
          final req = await c.getUrl(address.baseUri.resolve('/v1/hub'));
          await req.close();
        }, throwsA(isA<HandshakeException>()));
        c.close(force: true);
      },
    );
  });
}

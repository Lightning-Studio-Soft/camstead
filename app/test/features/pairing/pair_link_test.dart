import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:flutter_test/flutter_test.dart';

const fp = 'AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE';
const code = 'q83vEjRWeJq83vEjRWeJq83vEjRWeJq83vEjRWeJq80';
const hub = '0192a8f0-0000-7000-8000-000000000001';

String link({
  String scheme = 'camstead',
  String host = 'pair',
  String v = '1',
  String h = hub,
  String n = 'Home',
  String a = '192.168.1.76:8443',
  String f = fp,
  String c = code,
}) => '$scheme://$host?v=$v&h=$h&n=$n&a=$a&fp=$f&c=$c';

Matcher throwsLink(PairLinkError e) =>
    throwsA(isA<PairLinkException>().having((x) => x.error, 'error', e));

void main() {
  test('an invite names the hub key and helper for pairing away', () {
    const key = 'Zm9vYmFyYmF6cXV4Zm9vYmFyYmF6cXV4Zm9vYmFyYmE';
    final l = PairLink.parse(
      '${link()}&k=$key&r=https%3A%2F%2Fapi.mycamstead.com',
    );
    expect(l.hubPublicKey, key);
    expect(l.helperUrl, 'https://api.mycamstead.com');
    expect(l.canPairRemotely, isTrue);
    // Older links, or a bad key or helper: LAN pairing only.
    expect(PairLink.parse(link()).canPairRemotely, isFalse);
    final bad = PairLink.parse('${link()}&k=short&r=ftp%3A%2F%2Fx');
    expect(bad.hubPublicKey, isNull);
    expect(bad.helperUrl, isNull);
  });

  test('parses the contract fixture link', () {
    final json = jsonDecode(
      File('../contracts/fixtures/hub/pairing_code.json').readAsStringSync(),
    ) as Map;
    final l = PairLink.parse(json['uri'] as String);
    expect(l.hubId, hub);
    expect(l.hubName, 'Home');
    expect(l.addresses, [const HubAddress('192.168.1.76', 8443)]);
    expect(l.fingerprint, fp);
    expect(l.code, code);
    expect(l.version, 1);
  });

  test(
    'every address, IPv6 included; port defaults to 8443; duplicates dropped',
    () {
      final l = PairLink.parse(
        link(a: '192.168.1.76:8443,10.0.0.5,[fe80::1]:9443,192.168.1.76:8443'),
      );
      expect(l.addresses, const [
        HubAddress('192.168.1.76', 8443),
        HubAddress('10.0.0.5', 8443),
        HubAddress('fe80::1', 9443),
      ]);
      expect(l.addresses[2].baseUri.toString(), 'https://[fe80::1]:9443');
    },
  );

  test('decodes the hub name and trims surrounding space', () {
    final l = PairLink.parse('  ${link(n: 'Grandma%27s%20House')}\n');
    expect(l.hubName, "Grandma's House");
  });

  test('an empty name falls back to "Hub"', () {
    expect(PairLink.parse(link(n: '')).hubName, 'Hub');
  });

  test('accepts padded base64url', () {
    final l = PairLink.parse(link(f: '$fp=', c: '$code='));
    expect(l.fingerprint, fp);
    expect(l.code, code);
  });

  test('rejects other links and text', () {
    expect(
      () => PairLink.parse('hello'),
      throwsLink(PairLinkError.notCamstead),
    );
    expect(
      () => PairLink.parse(link(scheme: 'https')),
      throwsLink(PairLinkError.notCamstead),
    );
    expect(
      () => PairLink.parse(link(host: 'invite')),
      throwsLink(PairLinkError.notCamstead),
    );
  });

  test('rejects unknown versions', () {
    expect(
      () => PairLink.parse(link(v: '2')),
      throwsLink(PairLinkError.unsupportedVersion),
    );
    expect(
      () => PairLink.parse(link(v: '')),
      throwsLink(PairLinkError.unsupportedVersion),
    );
  });

  test('needs a hub id and an address', () {
    expect(
      () => PairLink.parse(link(h: '')),
      throwsLink(PairLinkError.missingHub),
    );
    expect(
      () => PairLink.parse(link(a: '')),
      throwsLink(PairLinkError.noAddress),
    );
    expect(
      () => PairLink.parse(link(a: 'host:0,:99')),
      throwsLink(PairLinkError.noAddress),
    );
  });

  test('the fingerprint and code must be 32 bytes of base64url', () {
    expect(
      () => PairLink.parse(link(f: 'short')),
      throwsLink(PairLinkError.badFingerprint),
    );
    expect(
      () => PairLink.parse(link(f: '${fp}AA')),
      throwsLink(PairLinkError.badFingerprint),
    );
    expect(
      () => PairLink.parse(link(f: fp.replaceAll('-', '+'))),
      throwsLink(PairLinkError.badFingerprint),
    );
    expect(
      () => PairLink.parse(link(c: '')),
      throwsLink(PairLinkError.badCode),
    );
  });

  test('tryParse returns null instead of throwing', () {
    expect(PairLink.tryParse('nope'), isNull);
    expect(PairLink.tryParse(link()), isNotNull);
  });

  group('HubAddress', () {
    test('parses host, host:port and [v6]:port', () {
      expect(HubAddress.tryParse('hub.local'), const HubAddress('hub.local'));
      expect(HubAddress.tryParse('1.2.3.4:1'), const HubAddress('1.2.3.4', 1));
      expect(HubAddress.tryParse('[::1]:8443'), const HubAddress('::1'));
      expect(HubAddress.tryParse('::1'), const HubAddress('::1'));
    });

    test('rejects junk', () {
      for (final bad in [
        '',
        ' ',
        'a b',
        'host:x',
        'host:70000',
        '[::1',
        'a/b',
      ]) {
        expect(HubAddress.tryParse(bad), isNull, reason: bad);
      }
    });

    test('formats IPv6 with brackets', () {
      expect(const HubAddress('fe80::1').toString(), '[fe80::1]:8443');
      expect(
        const HubAddress('fe80::1').socketUri.toString(),
        'wss://[fe80::1]:8443/v1/ws',
      );
    });
  });
}

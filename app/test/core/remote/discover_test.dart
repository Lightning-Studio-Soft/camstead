import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/remote/remote_session.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';

import '../hub/real_hub_repository_test.dart' show FakeAdapter;

/// One helper URL is enough (ADR 0014): hosted, the helper names its
/// WebSocket API; an older or self-hosted helper serves its own path.
void main() {
  Dio helper(Object? Function(String path) answer) => Dio()
    ..httpClientAdapter = FakeAdapter(const HubAddress('helper'), (a, o) async {
      final body = answer(o.uri.toString());
      if (body == null) {
        throw DioException.badResponse(
          statusCode: 404,
          requestOptions: o,
          response: Response(requestOptions: o, statusCode: 404),
        );
      }
      return (200, body);
    });

  test('the hosted helper names its rendezvous', () async {
    final asked = <String>[];
    final rv = await discoverRendezvous(
      'https://api.example-hosted.test/',
      dio: helper((path) {
        asked.add(path);
        return {'rendezvousUrl': 'wss://rv.example-hosted.test/v1'};
      }),
    );
    expect(asked, ['https://api.example-hosted.test/v1/helper']);
    expect(rv.toString(), 'wss://rv.example-hosted.test/v1?role=device');
    // Asked once per helper.
    final again = await discoverRendezvous(
      'https://api.example-hosted.test/',
      dio: helper((_) => fail('cached')),
    );
    expect(again, rv);
  });

  test('a custom domain without a path gets one before the role', () async {
    final rv = await discoverRendezvous(
      'https://api.custom-domain.test',
      dio: helper(
        (_) => {'rendezvousUrl': 'wss://rendezvous.custom-domain.test'},
      ),
    );
    expect(rv.toString(), 'wss://rendezvous.custom-domain.test/?role=device');
  });

  test('an older helper: its own /v1/device path', () async {
    final rv = await discoverRendezvous(
      'http://10.0.2.2:8787',
      dio: helper((_) => null),
    );
    expect(rv.toString(), 'ws://10.0.2.2:8787/v1/device?role=device');
  });

  test('a bad answer is ignored; a bad helper URL throws', () async {
    final rv = await discoverRendezvous(
      'https://bad-answer.test',
      dio: helper((_) => {'rendezvousUrl': 'https://not-a-socket.test'}),
    );
    expect(rv.toString(), 'wss://bad-answer.test/v1/device?role=device');
    expect(
      () => discoverRendezvous('ftp://x', dio: helper((_) => null)),
      throwsFormatException,
    );
  });

  test('reads the contract fixture', () async {
    final fixture = jsonDecode(
      File('../contracts/fixtures/signaling/helper.json').readAsStringSync(),
    );
    final rv = await discoverRendezvous(
      'https://fixture-helper.test',
      dio: helper((_) => fixture),
    );
    expect(rv.toString(), 'wss://rendezvous.mycamstead.com/?role=device');
  });
}

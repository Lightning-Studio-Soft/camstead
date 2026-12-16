import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/features/cameras/domain/stream_link.dart';
import 'package:flutter_test/flutter_test.dart';

/// contracts/fixtures/links/splits.json: the app splits a pasted link the
/// way the hub does (`camstead-rtsp`'s `tests/link_splits.rs`, ADR 0052).
void main() {
  final fixture = asJson(
    jsonDecode(
      File('../contracts/fixtures/links/splits.json').readAsStringSync(),
    ),
  );

  for (final c in asJsonList(fixture['cases'])) {
    test('splits ${c['raw']}', () {
      final s = splitLink(c['raw'] as String);
      expect(s.url, c['url']);
      expect(s.username, c['username']);
      expect(s.password, c['password']);
      expect(s.hadLogin, c['username'] != null || c['password'] != null);
    });
  }

  test('a split link never prints its password', () {
    final s = splitLink('rtsp://admin:s3cret@h/stream1');
    expect(s.toString(), isNot(contains('s3cret')));
    expect(s.toString(), contains('***'));
  });

  test('an odd percent sign in a password stays as typed', () {
    final s = splitLink('rtsp://admin:50%off@h/stream1');
    expect(s.password, '50%off');
  });
}

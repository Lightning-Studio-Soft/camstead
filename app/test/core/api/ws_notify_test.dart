import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:flutter_test/flutter_test.dart';

/// Desktop alerts from the live updates (ADR 0109): `notify` on `event` and
/// `ring` (contracts/hub-api.md → Live updates). The hub asserts the same
/// fixtures from Rust.
void main() {
  Json read(String name) => asJson(
    jsonDecode(File('../contracts/fixtures/hub/$name').readAsStringSync()),
  );

  test('a new event the hub says alerts this device', () {
    final m = WsMessage.fromJson(read('ws_event_notify.json'));
    expect(m, isA<WsEvent>().having((e) => e.notify, 'notify', isTrue));
    expect(m.toJson(), read('ws_event_notify.json'));
  });

  test('an update that does not alert', () {
    final m = WsMessage.fromJson(read('ws_event.json'));
    expect(m, isA<WsEvent>().having((e) => e.notify, 'notify', isFalse));
  });

  test('a ring that alerts', () {
    final m = WsMessage.fromJson(read('ws_ring.json'));
    expect(
      m,
      isA<WsRing>()
          .having((r) => r.notify, 'notify', isTrue)
          .having((r) => r.quiet, 'quiet', isFalse),
    );
  });

  test("an older hub's messages, without notify, alert nothing", () {
    final event = read('ws_event_notify.json')..remove('notify');
    expect(
      WsMessage.fromJson(event),
      isA<WsEvent>().having((e) => e.notify, 'notify', isFalse),
    );
    final ring = read('ws_ring.json')..remove('notify');
    expect(
      WsMessage.fromJson(ring),
      isA<WsRing>().having((r) => r.notify, 'notify', isFalse),
    );
  });
}

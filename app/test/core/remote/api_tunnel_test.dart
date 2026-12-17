import 'dart:convert';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/remote/api_tunnel.dart';
import 'package:flutter_test/flutter_test.dart';

import 'signed_envelope_test.dart' show signalingFixture;

Json part(
  int id,
  List<int> bytes, {
  int index = 0,
  int count = 1,
  int status = 200,
  String type = 'application/json',
}) => {
  'id': id,
  'status': status,
  'contentType': type,
  'part': index,
  'parts': count,
  'data': base64Encode(bytes),
};

void main() {
  test('shared multipart fixture and live updates interleave', () async {
    final f = signalingFixture();
    final sent = <Json>[];
    final tunnel = ApiTunnel(
      send: (frame) async {
        sent.add(asJson(jsonDecode(frame)));
      },
    );
    final updates = <String>[];
    tunnel.updates.listen(updates.add);
    final request = asJson(f['request']);
    final response = tunnel.request(
      request['method'] as String,
      request['path'] as String,
      null,
    );
    expect(sent.single, {...request, 'id': 1});
    for (final chunk in f['responses'] as List) {
      tunnel
        ..receive(jsonEncode({...asJson(chunk), 'id': 1}))
        ..receive(jsonEncode(f['update']));
    }
    final r = await response;
    expect(
      jsonDecode(utf8.decode(await r.stream.expand((b) => b).toList())),
      f['responseBody'],
    );
    expect(updates, hasLength(2));
    tunnel.close();
  });

  test(
    'concurrent JSON, binary and empty responses retain their ids',
    () async {
      final tunnel = ApiTunnel(send: (_) async {});
      final a = tunnel.request('GET', '/snapshot', null);
      final b = tunnel.request('DELETE', '/clip', null);
      tunnel
        ..receive(jsonEncode(part(2, [], status: 204)))
        ..receive(jsonEncode(part(1, [0, 255, 1], type: 'image/jpeg')));
      expect((await b).statusCode, 204);
      expect(await (await a).stream.expand((b) => b).toList(), [0, 255, 1]);
      tunnel.close();
    },
  );

  for (final bad in ['parts', 'order', 'base64', 'metadata', 'json']) {
    test('rejects malformed $bad and releases pending requests', () async {
      final tunnel = ApiTunnel(send: (_) async {});
      final response = tunnel.request('GET', '/test', null);
      final failed = expectLater(response, throwsA(isA<AppFailure>()));
      final j = part(1, [1], count: 2);
      tunnel.receive(jsonEncode(j));
      final next = {...j, 'part': 1};
      switch (bad) {
        case 'parts':
          next['parts'] = 999999;
        case 'order':
          next['part'] = 0;
        case 'base64':
          next['data'] = '!!!';
        case 'metadata':
          next['status'] = 404;
        case 'json':
          break;
      }
      tunnel.receive(bad == 'json' ? '{' : jsonEncode(next));
      await failed;
      expect(tunnel.isClosed, isTrue);
    });
  }

  test('timeout ignores late parts and a later request still works', () async {
    final tunnel = ApiTunnel(
      send: (_) async {},
      timeout: const Duration(milliseconds: 5),
    );
    await expectLater(
      tunnel.request('GET', '/test', null),
      throwsA(
        isA<AppFailure>().having((e) => e.code, 'code', 'remote_timeout'),
      ),
    );
    tunnel.receive(jsonEncode(part(1, [1])));
    final next = tunnel.request('GET', '/test', null);
    tunnel.receive(jsonEncode(part(2, [])));
    expect((await next).statusCode, 200);
    tunnel.close();
  });

  test('channel closes and send failures settle every waiting call', () async {
    final tunnel = ApiTunnel(
      send: (_) async {
        throw StateError('disconnected');
      },
    );
    await expectLater(
      tunnel.request('GET', '/test', null),
      throwsA(isA<AppFailure>()),
    );
    tunnel.close();
    await expectLater(
      tunnel.request('GET', '/test', null),
      throwsA(isA<AppFailure>()),
    );
    final waiting = ApiTunnel(send: (_) async {});
    final result = waiting.request('GET', '/test', null);
    final failed = expectLater(result, throwsA(isA<AppFailure>()));
    waiting.close();
    await failed;
  });

  group('more requests than the window', () {
    test('wait for a slot in order instead of failing', () async {
      const total = ApiTunnel.window + 24;
      final sent = <int>[];
      final tunnel = ApiTunnel(
        send: (frame) async => sent.add(asJson(jsonDecode(frame))['id'] as int),
      );
      final all = List.generate(
        total,
        (i) => tunnel.request('GET', '/v1/cameras/c$i/snapshot', null),
      );
      await pumpEventQueue();
      expect(sent, List.generate(ApiTunnel.window, (i) => i + 1));
      expect(tunnel.waiting, total - ApiTunnel.window);
      // Each answer frees a slot for the next one waiting, never more than
      // the window on the channel.
      while (sent.isNotEmpty) {
        expect(tunnel.inFlight, lessThanOrEqualTo(ApiTunnel.window));
        final id = sent.removeAt(0);
        tunnel.receive(jsonEncode(part(id, [id])));
        await pumpEventQueue();
      }
      final bodies = [
        for (final r in await Future.wait(all))
          (await r.stream.expand((b) => b).toList()).single,
      ];
      expect(bodies, List.generate(total, (i) => i + 1));
      expect(tunnel.inFlight, 0);
      expect(tunnel.waiting, 0);
      tunnel.close();
    });

    test('an action waits ahead of queued reads', () async {
      final sent = <String>[];
      final tunnel = ApiTunnel(
        send: (frame) async => sent.add(
          '${asJson(jsonDecode(frame))['method']} '
          '${asJson(jsonDecode(frame))['path']}',
        ),
      );
      final reads = List.generate(
        ApiTunnel.window + 3,
        (i) => tunnel.request('GET', '/read$i', null),
      );
      final live = tunnel.request('POST', '/v1/cameras/door/live', {});
      await pumpEventQueue();
      expect(sent, hasLength(ApiTunnel.window));
      tunnel.receive(jsonEncode(part(1, [])));
      await pumpEventQueue();
      expect(sent.last, 'POST /v1/cameras/door/live');
      tunnel.receive(jsonEncode(part(ApiTunnel.window + 4, [], status: 201)));
      expect((await live).statusCode, 201);
      tunnel.close();
      for (final r in reads.skip(1)) {
        await expectLater(r, throwsA(isA<AppFailure>()));
      }
    });

    test('a waiting request keeps its deadline and never reaches the '
        'channel once out of time', () async {
      var sends = 0;
      final tunnel = ApiTunnel(send: (_) async => sends++);
      final held = List.generate(
        ApiTunnel.window,
        (_) => tunnel.request('GET', '/slow', null),
      );
      await expectLater(
        tunnel.request(
          'GET',
          '/late',
          null,
          deadline: const Duration(milliseconds: 5),
        ),
        throwsA(
          isA<AppFailure>()
              .having((e) => e.kind, 'kind', FailureKind.offline)
              .having((e) => e.code, 'code', 'remote_timeout'),
        ),
      );
      expect(tunnel.waiting, 0);
      tunnel.receive(jsonEncode(part(1, [])));
      await held.first;
      await pumpEventQueue();
      expect(sends, ApiTunnel.window);
      tunnel.close();
      for (final r in held.skip(1)) {
        await expectLater(r, throwsA(isA<AppFailure>()));
      }
    });

    test(
      'closing fails waiting requests as offline, never rate limited',
      () async {
        final tunnel = ApiTunnel(send: (_) async {});
        final all = List.generate(
          ApiTunnel.window + 5,
          (_) => expectLater(
            tunnel.request('GET', '/test', null),
            throwsA(
              isA<AppFailure>().having(
                (e) => e.kind,
                'kind',
                FailureKind.offline,
              ),
            ),
          ),
        );
        await pumpEventQueue();
        tunnel.close();
        await Future.wait(all);
        expect(tunnel.waiting, 0);
      },
    );

    test('a phone stuck past the waiting bound is out of reach', () async {
      final tunnel = ApiTunnel(send: (_) async {});
      final all = List.generate(
        ApiTunnel.window + ApiTunnel.maxWaiting,
        (_) => expectLater(
          tunnel.request('GET', '/test', null),
          throwsA(isA<AppFailure>()),
        ),
      );
      await expectLater(
        tunnel.request('GET', '/test', null),
        throwsA(
          isA<AppFailure>()
              .having((e) => e.kind, 'kind', FailureKind.offline)
              .having((e) => e.code, 'code', 'remote_busy'),
        ),
      );
      tunnel.close();
      await Future.wait(all);
    });
  });
}

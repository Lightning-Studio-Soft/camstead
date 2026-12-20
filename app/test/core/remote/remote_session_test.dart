import 'dart:async';
import 'dart:convert';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/remote/remote_session.dart';
import 'package:camstead/core/remote/signed_envelope.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fakes.dart';

void main() {
  test('helper URLs include role and preserve an AWS stage path', () {
    expect(
      rendezvousUri('https://rv.example/dev/').toString(),
      'wss://rv.example/dev/v1/device?role=device',
    );
    expect(rendezvousUri('http://127.0.0.1:8787').scheme, 'ws');
    expect(() => rendezvousUri('ftp://rv.example'), throwsFormatException);
    expect(
      () => rendezvousUri('https://user:secret@rv.example'),
      throwsFormatException,
    );
  });

  test(
    'signs offer, verifies hub before SDP, then subscribes to updates',
    () async {
      final h = RemoteHarness();
      await h.prepare();
      final session = await h.open();
      final connect = h.signal.sent.single;
      expect(connect['type'], 'connect');
      expect(connect['hubId'], h.hub.id);
      final offer = await SignedEnvelope(clock: remoteClock).open(
        envelope: asJson(connect['envelope']),
        from: h.hub.deviceId,
        publicKey: await h.identity.publicKey(),
        sessionId: 'test-session',
        afterSeq: 0,
      );
      expect(offer['sdp'], 'test offer');
      expect(h.peer.accepted, 'authenticated answer');
      expect(h.peer.requests.single['path'], '/v1/ws');
      expect(h.signal.closed, isTrue);
      expect(
        h.peer.closed,
        isFalse,
        reason: 'relay closure leaves DTLS running',
      );
      final frame = session.frames.first;
      h.peer.input.add(
        jsonEncode({
          'ws': {'type': 'ping'},
        }),
      );
      expect(jsonDecode(await frame), {'type': 'ping'});
      await session.close();
      expect(h.peer.closed, isTrue);
    },
  );

  test('forged answer never reaches native SDP and closes resources', () async {
    final h = RemoteHarness();
    await h.prepare();
    h.signal.onSend = (j) async {
      final envelope = await SignedEnvelope(clock: remoteClock).seal(
        identity: h.identity,
        from: h.hub.id,
        sessionId: 'test-session',
        seq: 1,
        body: {'kind': 'answer', 'sdp': 'forged'},
      );
      h.signal.input.add(
        jsonEncode({
          'type': 'signal',
          'sessionId': 'test-session',
          'envelope': envelope,
        }),
      );
    };
    await expectLater(
      h.open(),
      throwsA(
        isA<AppFailure>().having(
          (e) => e.kind,
          'kind',
          FailureKind.pinMismatch,
        ),
      ),
    );
    expect(h.peer.accepted, isNull);
    expect(h.peer.closed, isTrue);
    expect(h.signal.closed, isTrue);
  });

  test('unauthenticated relay errors cannot revoke a pairing', () async {
    final h = RemoteHarness();
    await h.prepare();
    h.signal.onSend = (_) async {
      h.signal.input.add('{"type":"error","code":"unauthorized"}');
    };
    await expectLater(
      h.open(),
      throwsA(
        isA<AppFailure>().having((e) => e.kind, 'kind', FailureKind.offline),
      ),
    );
  });

  test('missing answer and stalled ICE both time out with cleanup', () async {
    for (final stallIce in [false, true]) {
      final h = RemoteHarness();
      await h.prepare();
      if (stallIce) {
        h.peer.becomeReady = false;
      } else {
        h.signal.onSend = (_) async {};
      }
      await expectLater(
        h.open(timeout: const Duration(milliseconds: 30)),
        throwsA(isA<AppFailure>()),
      );
      expect(h.peer.closed, isTrue);
      expect(h.signal.closed, isTrue);
      if (stallIce) h.peer.readySignal.complete();
    }
  });

  test('a native offer completing after timeout sends nothing', () async {
    final h = RemoteHarness();
    await h.prepare();
    final offer = Completer<String>();
    h.peer.offerResult = offer.future;
    await expectLater(
      h.open(timeout: const Duration(milliseconds: 5)),
      throwsA(isA<AppFailure>()),
    );
    offer.complete('late');
    await Future<void>.delayed(Duration.zero);
    expect(h.signal.sent, isEmpty);
    expect(h.signal.closed, isTrue);
    expect(h.peer.closed, isTrue);
  });

  Future<RemoteSession> openWith(
    RemoteHarness h,
    Future<SignalSocket> Function() connect, {
    Duration timeout = const Duration(seconds: 1),
  }) => RemoteSession.open(
    hub: h.hub,
    identity: h.identity,
    clock: remoteClock,
    rendezvous: rendezvousUri('https://rv.example'),
    createPeer: () => h.peer,
    connectSignal: (_) => connect(),
    newSessionId: () => 'test-session',
    timeout: timeout,
  );

  test('the rendezvous is connected while the offer is gathered', () async {
    final h = RemoteHarness();
    await h.prepare();
    final offer = Completer<String>();
    h.peer.offerResult = offer.future;
    var connected = false;
    final opening = openWith(h, () async {
      connected = true;
      return h.signal;
    });
    await pumpEventQueue();
    expect(connected, isTrue, reason: 'not after the offer');
    expect(h.signal.sent, isEmpty);
    offer.complete('test offer');
    final session = await opening;
    expect(h.signal.sent, hasLength(1));
    await session.close();
  });

  test('an unreachable rendezvous fails at once, and says so', () async {
    final h = RemoteHarness();
    await h.prepare();
    h.peer.offerResult = Completer<String>().future; // still gathering
    await expectLater(
      openWith(
        h,
        () async => throw const FormatException('no such host'),
        timeout: const Duration(minutes: 1),
      ),
      throwsA(
        isA<AppFailure>().having((e) => e.code, 'code', rendezvousUnreachable),
      ),
    );
    expect(h.peer.closed, isTrue);
  });

  test('a rendezvous that connects after the timeout is closed', () async {
    final h = RemoteHarness();
    await h.prepare();
    final late = Completer<SignalSocket>();
    await expectLater(
      openWith(h, () => late.future, timeout: const Duration(milliseconds: 5)),
      throwsA(isA<AppFailure>()),
    );
    late.complete(h.signal);
    await pumpEventQueue();
    expect(h.signal.closed, isTrue);
  });

  test('requests go before the live updates are confirmed', () async {
    final h = RemoteHarness();
    await h.prepare();
    h.peer.silent = true;
    final session = await h.open();
    expect(h.peer.requests.single['path'], '/v1/ws');
    var subscribed = false;
    session.subscribed.then((_) => subscribed = true).ignore();
    h.peer.silent = false;
    expect((await session.request('GET', '/v1/mode', null)).statusCode, 200);
    expect(subscribed, isFalse);
    await session.close();
  });
}

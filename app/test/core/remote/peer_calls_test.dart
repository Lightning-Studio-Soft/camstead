import 'dart:async';

import 'package:camstead/core/remote/peer_calls.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('calls run one at a time, in the order they came', () async {
    final calls = PeerCalls();
    final log = <String>[];
    final first = Completer<void>();
    final a = calls.run(() async {
      log.add('a start');
      await first.future;
      log.add('a end');
      return 1;
    });
    final b = calls.run(() async {
      log.add('b');
      return 2;
    });
    await pumpEventQueue();
    expect(log, ['a start']);
    first.complete();
    expect(await a, 1);
    expect(await b, 2);
    expect(log, ['a start', 'a end', 'b']);
  });

  test('an error reaches its caller and the next call still runs', () async {
    final calls = PeerCalls();
    final failing = calls.run<void>(() async => throw StateError('native'));
    final next = calls.run(() async => 'ok');
    await expectLater(failing, throwsStateError);
    expect(await next, 'ok');
  });

  test(
    'close waits for the call in flight, then skips the queued ones',
    () async {
      final calls = PeerCalls();
      final log = <String>[];
      final release = Completer<void>();
      final inFlight = calls.run(() async {
        await release.future;
        log.add('in flight');
      });
      await pumpEventQueue();
      var queuedRan = false;
      final queued = calls.run(() async => queuedRan = true);
      final closing = calls.close(() async => log.add('teardown'));
      expect(calls.closed, isTrue);
      await pumpEventQueue();
      expect(log, isEmpty, reason: 'the teardown waits for the call');
      release.complete();
      await closing;
      await inFlight;
      expect(log, ['in flight', 'teardown']);
      await expectLater(queued, throwsA(isA<PeerClosed>()));
      expect(queuedRan, isFalse);
    },
  );

  test('a call after close is skipped without running', () async {
    final calls = PeerCalls();
    await calls.close(() async {});
    var ran = false;
    await expectLater(
      calls.run(() async => ran = true),
      throwsA(isA<PeerClosed>()),
    );
    expect(ran, isFalse);
  });

  test('only the first close tears down; the others wait for it', () async {
    final calls = PeerCalls();
    var teardowns = 0;
    final release = Completer<void>();
    final first = calls.close(() async {
      teardowns++;
      await release.future;
    });
    var secondDone = false;
    final second = calls
        .close(() async => teardowns += 10)
        .then((_) => secondDone = true);
    await pumpEventQueue();
    expect(secondDone, isFalse);
    release.complete();
    await Future.wait([first, second]);
    expect(teardowns, 1);
  });

  test('a call that never ends holds the teardown for a while only', () async {
    final calls = PeerCalls();
    unawaited(calls.run(() => Completer<void>().future));
    await pumpEventQueue();
    var tornDown = false;
    await calls.close(
      () async => tornDown = true,
      wait: const Duration(milliseconds: 20),
    );
    expect(tornDown, isTrue);
  });

  test('fire drops a skipped call quietly', () async {
    final calls = PeerCalls();
    await calls.close(() async {});
    var ran = false;
    calls.fire('test', () async => ran = true);
    await pumpEventQueue();
    expect(ran, isFalse);
  });
}

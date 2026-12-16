import 'dart:async';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/hub_socket.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';

class FakeConnection implements SocketConnection {
  final controller = StreamController<String>();
  bool closed = false;

  @override
  Stream<String> get frames => controller.stream;

  @override
  Future<void> close() async {
    closed = true;
    await controller.close();
  }
}

String fixture(String name) =>
    File('../contracts/fixtures/hub/$name').readAsStringSync();

void main() {
  test(
    'reconnects with backoff 1, 2, 5, 10, 10 s and says when it is back',
    () {
      fakeAsync((async) {
        final attempts = <Duration>[];
        var fail = true;
        FakeConnection? conn;
        final socket = HubSocket(
          uri: () => Uri.parse('wss://hub:8443/v1/ws'),
          connector: (uri) async {
            attempts.add(async.elapsed);
            if (fail) throw const SocketException('down');
            return conn = FakeConnection();
          },
        );
        final statuses = <SocketStatus>[];
        var reconnects = 0;
        socket.statusChanges.listen(statuses.add);
        socket.reconnects.listen((_) => reconnects++);

        socket.start();
        async
          ..flushMicrotasks()
          ..elapse(const Duration(seconds: 1 + 2 + 5 + 10 + 10));
        expect(attempts, const [
          Duration.zero,
          Duration(seconds: 1),
          Duration(seconds: 3),
          Duration(seconds: 8),
          Duration(seconds: 18),
          Duration(seconds: 28),
        ]);
        expect(socket.status, SocketStatus.waiting);

        fail = false;
        async.elapse(const Duration(seconds: 10));
        expect(socket.status, SocketStatus.open);
        // Open after failed tries: what was fetched meanwhile failed, so
        // callers refetch (the desktop hub still starting, 2026-12-04).
        expect(reconnects, 1);

        // The hub restarts: the stream ends; back after 1 s, as a reconnect.
        unawaited(conn!.controller.close());
        async.flushMicrotasks();
        expect(socket.status, SocketStatus.waiting);
        async.elapse(const Duration(seconds: 1));
        expect(socket.status, SocketStatus.open);
        expect(reconnects, 2);
        expect(
          statuses,
          containsAllInOrder([
            SocketStatus.connecting,
            SocketStatus.waiting,
            SocketStatus.open,
          ]),
        );

        unawaited(socket.dispose());
        async.flushMicrotasks();
      });
    },
  );

  test('a first connection on the first try is not a reconnect', () {
    fakeAsync((async) {
      final socket = HubSocket(
        uri: () => Uri.parse('wss://hub:8443/v1/ws'),
        connector: (uri) async => FakeConnection(),
      );
      var reconnects = 0;
      socket.reconnects.listen((_) => reconnects++);
      socket.start();
      async.flushMicrotasks();
      expect(socket.status, SocketStatus.open);
      expect(reconnects, 0);
      unawaited(socket.dispose());
      async.flushMicrotasks();
    });
  });

  test('forwards camera/event/mode messages; ignores ping and junk', () async {
    final conn = FakeConnection();
    final socket = HubSocket(
      uri: () => Uri.parse('wss://hub:8443/v1/ws'),
      connector: (_) async => conn,
    );
    final got = <WsMessage>[];
    socket.messages.listen(got.add);
    socket.start();
    await Future<void>.delayed(Duration.zero);
    conn.controller
      ..add(fixture('ws_ping.json'))
      ..add('{not json')
      ..add(fixture('ws_camera.json'))
      ..add(fixture('ws_event.json'))
      ..add(fixture('ws_mode.json'))
      ..add('{"type":"later"}');
    await Future<void>.delayed(Duration.zero);
    expect(got.map((m) => m.runtimeType), [WsCamera, WsEvent, WsMode]);
    await socket.stop();
    expect(conn.closed, isTrue);
    await socket.dispose();
  });

  test('stop cancels a pending retry', () {
    fakeAsync((async) {
      var attempts = 0;
      final socket = HubSocket(
        uri: () => Uri.parse('wss://hub:8443/v1/ws'),
        connector: (_) async {
          attempts++;
          throw const SocketException('down');
        },
      )..start();
      async.flushMicrotasks();
      unawaited(socket.stop());
      async.elapse(const Duration(minutes: 1));
      expect(attempts, 1);
      expect(socket.status, SocketStatus.stopped);
    });
  });

  test(
    'late connection from before stop cannot replace the restarted one',
    () async {
      final pending = Completer<SocketConnection>();
      final old = FakeConnection();
      final current = FakeConnection();
      var attempts = 0;
      final socket = HubSocket(
        uri: () => Uri.parse('wss://hub:8443/v1/ws'),
        connector: (_) =>
            attempts++ == 0 ? pending.future : Future.value(current),
      )..start();
      await socket.stop();
      socket.start();
      await Future<void>.delayed(Duration.zero);
      pending.complete(old);
      await Future<void>.delayed(Duration.zero);
      expect(old.closed, isTrue);
      expect(current.closed, isFalse);
      expect(socket.status, SocketStatus.open);
      await socket.dispose();
    },
  );
}

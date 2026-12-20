import 'dart:async';
import 'dart:convert';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/remote/remote_peer.dart';
import 'package:camstead/core/remote/remote_session.dart';
import 'package:camstead/core/remote/signed_envelope.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:clock/clock.dart';

import '../hub/real_hub_repository_test.dart' show home;
import 'api_tunnel_test.dart' show part;

final remoteClock = Clock.fixed(DateTime.utc(2026, 10, 5, 12));

/// Waits for [check] itself, not for a time a busy machine can miss.
Future<void> until(bool Function() check) async {
  final waited = Stopwatch()..start();
  while (!check()) {
    if (waited.elapsed > const Duration(seconds: 10)) {
      throw StateError('it never happened');
    }
    await Future<void>.delayed(const Duration(milliseconds: 5));
  }
}

class FakeRemotePeer implements RemotePeer {
  final input = StreamController<String>.broadcast();
  final requests = <Json>[];
  final readySignal = Completer<void>();
  Future<String>? offerResult;
  Object? Function(Json request)? response;
  bool closed = false;
  String? accepted;
  bool becomeReady = true;

  /// The hub ended the session and the phone wasn't told: what is sent
  /// here is never answered.
  bool silent = false;

  @override
  Future<String> offer() async =>
      await (offerResult ?? Future.value('test offer'));
  @override
  Future<void> answer(String sdp) async {
    accepted = sdp;
    if (becomeReady) readySignal.complete();
  }

  @override
  Future<void> get ready => readySignal.future;
  @override
  Stream<String> get frames => input.stream;
  @override
  Future<void> send(String frame) async {
    final request = asJson(jsonDecode(frame));
    requests.add(request);
    if (silent) return;
    final body = response?.call(request) ?? <String, dynamic>{};
    input.add(
      jsonEncode(part(request['id'] as int, utf8.encode(jsonEncode(body)))),
    );
  }

  @override
  Future<void> close() async {
    if (closed) return;
    closed = true;
    await input.close();
  }
}

class FakeSignal implements SignalSocket {
  final input = StreamController<String>();
  final sent = <Json>[];
  Future<void> Function(Json)? onSend;
  bool closed = false;
  @override
  Stream<String> get frames => input.stream;
  @override
  void send(String frame) {
    final json = asJson(jsonDecode(frame));
    sent.add(json);
    unawaited(onSend?.call(json));
  }

  @override
  Future<void> close() async {
    closed = true;
    unawaited(input.close());
  }
}

class RemoteHarness {
  RemoteHarness({FakeRemotePeer? peer, Clock? clock})
    : peer = peer ?? FakeRemotePeer(),
      clock = clock ?? remoteClock;
  final Clock clock;
  final FakeRemotePeer peer;
  final signal = FakeSignal();
  final identity = DeviceIdentity(secrets: MemorySecretStore());
  final hubIdentity = DeviceIdentity(secrets: MemorySecretStore());
  late PairedHub hub;

  Future<void> prepare() async {
    hub = PairedHub(
      id: home.id,
      name: home.name,
      addresses: home.addresses,
      helperUrl: 'https://helper.test',
      fingerprint: home.fingerprint,
      publicKey: await hubIdentity.publicKey(),
      deviceId: home.deviceId,
      role: home.role,
      pairedAt: home.pairedAt,
    );
    signal.onSend = (j) async {
      final envelope = await SignedEnvelope(clock: clock).seal(
        identity: hubIdentity,
        from: hub.id,
        sessionId: j['sessionId'] as String,
        seq: 1,
        body: {'kind': 'answer', 'sdp': 'authenticated answer'},
      );
      signal.input.add(
        jsonEncode({
          'type': 'signal',
          'sessionId': j['sessionId'],
          'envelope': envelope,
        }),
      );
    };
  }

  Future<RemoteSession> open({Duration timeout = const Duration(seconds: 1)}) =>
      RemoteSession.open(
        hub: hub,
        identity: identity,
        clock: clock,
        rendezvous: rendezvousUri('https://rv.example'),
        createPeer: () => peer,
        connectSignal: (_) async => signal,
        newSessionId: () => 'test-session',
        timeout: timeout,
      );
}

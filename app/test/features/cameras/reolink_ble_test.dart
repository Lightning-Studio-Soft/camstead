import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/features/cameras/provisioning/reolink_ble.dart';
import 'package:flutter_test/flutter_test.dart';

/// Stand-in crypto, no native library (the real handshake is proven in
/// Rust, `camstead-reolink-ble`). The hello is 30 bytes of 0xAA; the
/// camera's hello is complete at 130 bytes; an answer starting 0 is "joined",
/// 1 a refusal, anything else not an answer.
class _FakeCrypto implements ReolinkBleCrypto {
  int? helloMtu;

  @override
  String name(String uid) => 'Reolink_$uid';

  @override
  Uint8List hello({required int mtu}) {
    helloMtu = mtu;
    return Uint8List.fromList(List.filled(30, 0xAA));
  }

  @override
  BleWrites provision({
    required Uint8List serverHello,
    required String ssid,
    required String password,
    required String country,
  }) {
    if (serverHello.length < 130) throw const BleHelloIncomplete();
    return (
      clientAuth: Uint8List.fromList([10, 10]),
      wifiCommand: Uint8List.fromList([20, 20, 20]),
      session: Uint8List(32),
    );
  }

  @override
  BleAnswer answer({required Uint8List session, required Uint8List reply}) =>
      switch (reply.first) {
        0 => (ok: true, code: 0, result: 0),
        1 => (ok: false, code: 0, result: -1),
        _ => throw const FormatException('not an answer'),
      };
}

/// What the fake camera does once the Wi-Fi command is in.
enum _After { joined, refuses, hangsUp, silent, strayThenJoined }

Uint8List _frame(List<int> payload) => Uint8List.fromList([
  ...(ByteData(
    4,
  )..setUint32(0, payload.length, Endian.little)).buffer.asUint8List(),
  ...payload,
]);

/// A camera that answers the hello (in one or two messages, the second
/// split across notifications) and then does what [after] says.
class _FakeDevice implements BleDevice {
  _FakeDevice({
    this.mtu = 185,
    this.after = _After.joined,
    this.helloParts = 1,
    this.sendsHello = true,
  });

  final int mtu;
  final _After after;
  final int helloParts;
  final bool sendsHello;
  final List<Uint8List> writes = <Uint8List>[];
  final _notify = StreamController<Uint8List>.broadcast();
  final _gone = Completer<void>();
  bool connected = false;
  int _helloBytes = 0;

  @override
  Future<void> get disconnected => _gone.future;
  @override
  Future<void> connect() async => connected = true;
  @override
  Future<void> disconnect() async => connected = false;
  @override
  Future<int> requestMtu(int mtu) async => this.mtu;
  @override
  Future<Stream<Uint8List>> open() async => _notify.stream;

  void _say(List<int> payload, {int split = 1}) {
    final f = _frame(payload);
    final step = (f.length / split).ceil();
    for (var i = 0; i < f.length; i += step) {
      _notify.add(Uint8List.sublistView(f, i, (i + step).clamp(0, f.length)));
    }
  }

  @override
  Future<void> write(Uint8List bytes) async {
    writes.add(bytes);
    if (bytes.every((b) => b == 0xAA)) {
      _helloBytes += bytes.length;
      if (_helloBytes == 30 && sendsHello) {
        if (helloParts == 1) {
          _say(List.filled(130, 7));
        } else {
          _say(List.filled(65, 7));
          _say(List.filled(65, 8), split: 3);
        }
      }
    }
    if (bytes.length == 3 && bytes.every((b) => b == 20)) {
      switch (after) {
        case _After.joined:
          _say([0]);
        case _After.refuses:
          _say([1]);
        case _After.hangsUp:
          _gone.complete();
        case _After.silent:
          break;
        case _After.strayThenJoined:
          _say([9]);
          _say([0]);
      }
    }
  }
}

class _FakeTransport implements BleTransport {
  _FakeTransport({this.on = true, this.device, this.deny = false});
  bool on;
  BleDevice? device;
  bool deny;

  @override
  Future<bool> ready() async => on;
  @override
  Future<BleDevice?> find(String name, {required Duration timeout}) async {
    if (deny) throwBleDenied();
    return device;
  }
}

void main() {
  test('BleReassembler joins a payload split across notifications', () {
    final r = BleReassembler();
    final bytes = _frame([9, 8, 7]);
    expect(r.push(Uint8List.sublistView(bytes, 0, 5)), isNull);
    expect(r.push(Uint8List.sublistView(bytes, 5)), [9, 8, 7]);
  });

  test('bleChunks cuts writes to the MTU minus the ATT header', () {
    final frame = Uint8List(45);
    expect(bleChunks(frame, 23).map((c) => c.length), [20, 20, 5]);
    expect(bleChunks(frame, 185).map((c) => c.length), [45]);
    // Never below the BLE minimum, whatever the stack says.
    expect(bleChunks(frame, 5).map((c) => c.length), [20, 20, 5]);
  });

  group('ReolinkBleProvisioning', () {
    late _FakeCrypto crypto;
    setUp(() => crypto = _FakeCrypto());

    Future<BleOutcome> run(
      _FakeTransport transport, {
      List<BleStage>? stages,
      Duration answerWithin = const Duration(seconds: 30),
      Duration helloWithin = const Duration(seconds: 5),
    }) =>
        ReolinkBleProvisioning(
          transport: transport,
          crypto: crypto,
          answerWithin: answerWithin,
          helloWithin: helloWithin,
        ).run(
          uid: 'U',
          ssid: 'Net',
          password: 'pw',
          country: 'US',
          onStage: stages?.add,
        );

    test('bluetooth off', () async {
      expect(await run(_FakeTransport(on: false)), BleOutcome.bluetoothOff);
    });

    test('permission denied', () async {
      expect(await run(_FakeTransport(deny: true)), BleOutcome.denied);
    });

    test('no camera found', () async {
      expect(await run(_FakeTransport()), BleOutcome.notFound);
    });

    test('joined: the negotiated MTU, cut writes, then the answer', () async {
      final device = _FakeDevice(mtu: 23);
      final stages = <BleStage>[];
      final outcome = await run(_FakeTransport(device: device), stages: stages);
      expect(outcome, BleOutcome.joined);
      expect(crypto.helloMtu, 23, reason: 'the hello says the real MTU');
      expect(device.writes.map((w) => w.length), [20, 10, 2, 3]);
      expect(stages.last, BleStage.trying);
      expect(device.connected, isFalse, reason: 'it hangs up after');
    });

    test(
      "the camera's hello in two messages, split across notifications",
      () async {
        final outcome = await run(
          _FakeTransport(device: _FakeDevice(helloParts: 2)),
        );
        expect(outcome, BleOutcome.joined);
      },
    );

    test('a refusal (a wrong password, most often)', () async {
      expect(
        await run(_FakeTransport(device: _FakeDevice(after: _After.refuses))),
        BleOutcome.rejected,
      );
    });

    test('it hangs up after the Wi-Fi: no answer, at once', () async {
      final watch = Stopwatch()..start();
      final outcome = await run(
        _FakeTransport(device: _FakeDevice(after: _After.hangsUp)),
      );
      expect(outcome, BleOutcome.noAnswer);
      expect(watch.elapsed, lessThan(const Duration(seconds: 5)));
    });

    test('silence after the Wi-Fi: no answer when the wait ends', () async {
      final outcome = await run(
        _FakeTransport(device: _FakeDevice(after: _After.silent)),
        answerWithin: const Duration(milliseconds: 50),
      );
      expect(outcome, BleOutcome.noAnswer);
    });

    test('a stray message before the answer is skipped', () async {
      expect(
        await run(
          _FakeTransport(device: _FakeDevice(after: _After.strayThenJoined)),
        ),
        BleOutcome.joined,
      );
    });

    test(
      'no hello from the camera: it failed before any Wi-Fi went out',
      () async {
        final device = _FakeDevice(sendsHello: false);
        final outcome = await run(
          _FakeTransport(device: device),
          helloWithin: const Duration(milliseconds: 50),
        );
        expect(outcome, BleOutcome.failed);
        expect(device.writes.every((w) => w.every((b) => b == 0xAA)), isTrue);
      },
    );
  });
}

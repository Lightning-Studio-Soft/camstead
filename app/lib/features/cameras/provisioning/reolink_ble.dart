import 'dart:async';
import 'dart:collection';
import 'dart:math';
import 'dart:typed_data';

import 'package:camstead/core/logging/log.dart';
import 'package:camstead_hub_native/camstead_hub_native.dart';
import 'package:clock/clock.dart';

/// Reolink BLE Wi-Fi provisioning for a factory-reset camera (ADR 0031).
///
/// Some Reolink cameras (the E1 Pro / E330) take their Wi-Fi over Bluetooth
/// at first setup, not a QR code. The handshake crypto is in the hub's
/// `camstead-reolink-ble` crate, reached through [ReolinkBleCrypto]; this
/// orchestrates it over a [BleTransport]. Both are interfaces so the flow
/// tests on the host without a radio or the native library.
///
/// Kept apart from the rest of the camera code: a vendor-specific,
/// reverse-engineered integration in its own place.

/// The GATT ids the camera offers in setup mode.
const reolinkBleService = '3d24bfff-0bcb-08bd-e5fc-0647025b2dce';
const reolinkBleCharacteristic = '0000aaaa-0000-1000-8000-00805f9b34fb';
const reolinkBleNamePrefix = 'Reolink_';

/// The smallest BLE MTU. Writes are cut to the one negotiated (minus the
/// 3-byte ATT header), as the camera expects: it reassembles them by the
/// length prefix.
const bleMinMtu = 23;

/// What the camera is sent after its hello.
typedef BleWrites = ({
  Uint8List clientAuth,
  Uint8List wifiCommand,
  Uint8List session,
});

/// The camera's answer to the Wi-Fi command.
typedef BleAnswer = ({bool ok, int code, int result});

/// The camera's hello isn't complete yet (it can come in several messages).
class BleHelloIncomplete implements Exception {
  const BleHelloIncomplete();
}

/// The handshake crypto (the native `camstead_reolink_ble_*`).
abstract interface class ReolinkBleCrypto {
  /// The name the camera with this sticker UID advertises in setup mode.
  String name(String uid);

  /// The first client write: the version and the negotiated [mtu].
  Uint8List hello({required int mtu});

  /// After the camera's hello (every message so far, joined): the client
  /// auth, the encrypted Wi-Fi command and the session to read the answer
  /// with. Throws [BleHelloIncomplete] while the hello lacks a part.
  BleWrites provision({
    required Uint8List serverHello,
    required String ssid,
    required String password,
    required String country,
  });

  /// The camera's answer, read with [session]. Throws when it isn't one.
  BleAnswer answer({required Uint8List session, required Uint8List reply});
}

/// The real crypto, through the bundled hub library.
class NativeReolinkBleCrypto implements ReolinkBleCrypto {
  const NativeReolinkBleCrypto();

  @override
  String name(String uid) => PhoneHubNative.reolinkBleName(uid);

  @override
  Uint8List hello({required int mtu}) =>
      PhoneHubNative.reolinkBleHello(mtu: mtu);

  @override
  BleWrites provision({
    required Uint8List serverHello,
    required String ssid,
    required String password,
    required String country,
  }) {
    try {
      return PhoneHubNative.reolinkBleProvision(
        serverHello: serverHello,
        ssid: ssid,
        password: password,
        country: country,
      );
    } on PhoneHubException catch (e) {
      // `ble:the camera's hello is missing …`: more is on its way.
      if (e.message.contains('is missing')) throw const BleHelloIncomplete();
      rethrow;
    }
  }

  @override
  BleAnswer answer({required Uint8List session, required Uint8List reply}) =>
      PhoneHubNative.reolinkBleReply(session: session, reply: reply);
}

/// A camera found over BLE, ready to talk to.
abstract interface class BleDevice {
  Future<void> connect();
  Future<void> disconnect();

  /// Open the Reolink characteristic (enable notifications) and return the
  /// stream of raw notification chunks.
  Future<Stream<Uint8List>> open();

  /// Ask for a larger MTU; returns what was negotiated.
  Future<int> requestMtu(int mtu);

  Future<void> write(Uint8List bytes);

  /// Completes when the link drops (a camera that joined may drop it before
  /// it answers).
  Future<void> get disconnected;
}

/// The Bluetooth the provisioner needs; the real one wraps universal_ble,
/// tests fake it.
abstract interface class BleTransport {
  /// This platform has Bluetooth and it's on.
  Future<bool> ready();

  /// Scan for a camera advertising exactly [name], up to [timeout]. Null if
  /// none appears.
  Future<BleDevice?> find(String name, {required Duration timeout});
}

/// How a provisioning attempt ended.
enum BleOutcome {
  /// The camera answered: it's on the Wi-Fi.
  joined,

  /// The camera answered: it couldn't join (a wrong password, most often).
  rejected,

  /// The Wi-Fi was sent but no answer came: the camera may have joined and
  /// dropped the link first (PROTOCOL.md). Look for it on the network.
  noAnswer,

  /// Bluetooth is off or unavailable on this phone.
  bluetoothOff,

  /// No camera in setup mode appeared.
  notFound,

  /// Scanning or connecting wasn't allowed (permission).
  denied,

  /// It connected but the exchange broke before the Wi-Fi was sent.
  failed,
}

/// Progress for the UI.
enum BleStage { scanning, connecting, handshake, sending, trying }

/// Reassembles the `[uint32_le len][payload]` messages the camera sends
/// across several notifications.
class BleReassembler {
  final _buf = BytesBuilder();

  Uint8List? push(Uint8List chunk) {
    _buf.add(chunk);
    final bytes = _buf.toBytes();
    if (bytes.length < 4) return null;
    final len = bytes.buffer.asByteData().getUint32(0, Endian.little);
    if (bytes.length < 4 + len) return null;
    final payload = Uint8List.sublistView(bytes, 4, 4 + len);
    _buf
      ..clear()
      ..add(Uint8List.sublistView(bytes, 4 + len));
    return Uint8List.fromList(payload);
  }
}

/// A framed message cut into writes that fit [mtu].
List<Uint8List> bleChunks(Uint8List frame, int mtu) {
  final size = (mtu - 3).clamp(bleMinMtu - 3, 509);
  return [
    for (var i = 0; i < frame.length; i += size)
      Uint8List.sublistView(frame, i, min(i + size, frame.length)),
  ];
}

/// Sets a new camera up over Bluetooth. An interface so the cubit and its
/// tests don't depend on the radio.
abstract interface class CameraBleSetup {
  Future<BleOutcome> run({
    required String uid,
    required String ssid,
    required String password,
    required String country,
    void Function(BleStage)? onStage,
  });
}

/// The camera's messages in order, read one at a time with a timeout.
class _Inbox {
  _Inbox(Stream<Uint8List> notifications) {
    _sub = notifications.listen((chunk) {
      final payload = _reassembler.push(chunk);
      if (payload == null) return;
      final w = _waiter;
      if (w != null && !w.isCompleted) {
        _waiter = null;
        w.complete(payload);
      } else {
        _queue.add(payload);
      }
    });
  }

  final _reassembler = BleReassembler();
  final _queue = Queue<Uint8List>();
  Completer<Uint8List?>? _waiter;
  late final StreamSubscription<Uint8List> _sub;

  /// The next message, or null after [within].
  Future<Uint8List?> next(Duration within) {
    if (_queue.isNotEmpty) return Future.value(_queue.removeFirst());
    final w = _waiter = Completer<Uint8List?>();
    return w.future.timeout(
      within,
      onTimeout: () {
        if (identical(_waiter, w)) _waiter = null;
        return null;
      },
    );
  }

  Future<void> close() => _sub.cancel();
}

/// Runs the handshake: scan by the camera's advertised name, connect, agree
/// on the MTU, write the hello, read the camera's reply, write the client
/// auth and the encrypted Wi-Fi command, then wait for the camera's answer
/// while it tries the network (as the reference client does: hanging up
/// first can stop it). Returns how it ended; never throws for an expected
/// failure.
class ReolinkBleProvisioning implements CameraBleSetup {
  ReolinkBleProvisioning({
    required BleTransport transport,
    ReolinkBleCrypto crypto = const NativeReolinkBleCrypto(),
    this.scanFor = const Duration(seconds: 30),
    this.helloWithin = const Duration(seconds: 12),
    this.answerWithin = const Duration(seconds: 45),
  }) : _transport = transport,
       _crypto = crypto;

  final BleTransport _transport;
  final ReolinkBleCrypto _crypto;
  final Duration scanFor;
  final Duration helloWithin;

  /// A factory-fresh camera can take a while to try the network.
  final Duration answerWithin;

  @override
  Future<BleOutcome> run({
    required String uid,
    required String ssid,
    required String password,
    required String country,
    void Function(BleStage)? onStage,
  }) async {
    if (!await _transport.ready()) return BleOutcome.bluetoothOff;
    onStage?.call(BleStage.scanning);
    final BleDevice? device;
    try {
      device = await _transport.find(_crypto.name(uid), timeout: scanFor);
    } on _DeniedException {
      return BleOutcome.denied;
    }
    if (device == null) return BleOutcome.notFound;

    _Inbox? inbox;
    var sent = false;
    try {
      onStage?.call(BleStage.connecting);
      await device.connect();
      inbox = _Inbox(await device.open());
      final mtu = max(bleMinMtu, await device.requestMtu(512));
      Log.i('reolink-ble', 'connected, mtu $mtu');

      onStage?.call(BleStage.handshake);
      await _send(device, _crypto.hello(mtu: mtu), mtu);
      final hello = BytesBuilder();
      BleWrites? writes;
      final helloBy = clock.now().add(helloWithin);
      while (writes == null) {
        final left = helloBy.difference(clock.now());
        final message = left.isNegative ? null : await inbox.next(left);
        if (message == null) {
          Log.w('reolink-ble', 'the camera did not finish its hello');
          return BleOutcome.failed;
        }
        hello.add(message);
        try {
          writes = _crypto.provision(
            serverHello: hello.toBytes(),
            ssid: ssid,
            password: password,
            country: country,
          );
        } on BleHelloIncomplete {
          continue;
        }
      }

      onStage?.call(BleStage.sending);
      await _send(device, writes.clientAuth, mtu);
      await _send(device, writes.wifiCommand, mtu);
      sent = true;

      onStage?.call(BleStage.trying);
      return await _awaitAnswer(device, inbox, writes.session);
    } on Object catch (e) {
      Log.w('reolink-ble', 'provisioning stopped', e);
      // After the Wi-Fi went out, a broken link is what a camera that joined
      // looks like too.
      return sent ? BleOutcome.noAnswer : BleOutcome.failed;
    } finally {
      await inbox?.close();
      await device.disconnect();
    }
  }

  Future<BleOutcome> _awaitAnswer(
    BleDevice device,
    _Inbox inbox,
    Uint8List session,
  ) async {
    final by = clock.now().add(answerWithin);
    final dropped = device.disconnected.then((_) => true);
    while (true) {
      final left = by.difference(clock.now());
      if (left.isNegative) break;
      final first = await Future.any<Object?>([inbox.next(left), dropped]);
      if (first == true) {
        Log.i('reolink-ble', 'the camera dropped the link before answering');
        return BleOutcome.noAnswer;
      }
      final message = first as Uint8List?;
      if (message == null) break;
      try {
        final a = _crypto.answer(session: session, reply: message);
        Log.i('reolink-ble', 'the camera answered ${a.code}/${a.result}');
        return a.ok ? BleOutcome.joined : BleOutcome.rejected;
      } on Object {
        // Not the answer (a late part of the hello): keep waiting.
        continue;
      }
    }
    Log.i('reolink-ble', 'no answer within ${answerWithin.inSeconds} s');
    return BleOutcome.noAnswer;
  }

  Future<void> _send(BleDevice device, Uint8List frame, int mtu) async {
    for (final chunk in bleChunks(frame, mtu)) {
      await device.write(chunk);
    }
  }
}

/// A transport throws this from [BleTransport.find] when scanning isn't
/// permitted, so the flow can tell the owner.
class _DeniedException implements Exception {
  const _DeniedException();
}

/// For transports to signal a permission refusal.
Never throwBleDenied() => throw const _DeniedException();

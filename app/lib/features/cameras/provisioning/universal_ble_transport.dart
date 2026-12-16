import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/cameras/provisioning/reolink_ble.dart';
import 'package:universal_ble/universal_ble.dart' as ub;

/// The real [BleTransport], the only place a Bluetooth plugin is used
/// (ADR 0031). Isolated so the plugin stays out of the rest of the app and
/// the provisioning flow stays testable without a radio. Uses universal_ble
/// (BSD-3-Clause).
class UniversalBleTransport implements BleTransport {
  const UniversalBleTransport();

  @override
  Future<bool> ready() async {
    if (!PlatformCaps.current.bluetoothSetup) return false;
    return await ub.UniversalBle.getBluetoothAvailabilityState() ==
        ub.AvailabilityState.poweredOn;
  }

  @override
  Future<BleDevice?> find(String name, {required Duration timeout}) async {
    try {
      if (!await ub.UniversalBle.hasPermissions()) {
        await ub.UniversalBle.requestPermissions();
      }
    } on Object {
      throwBleDenied();
    }
    final found = Completer<String?>();
    // The advertisement carries the name but not the service UUID, so filter
    // on the exact name (PROTOCOL.md).
    ub.UniversalBle.onScanResult = (device) {
      if (device.name == name && !found.isCompleted) {
        found.complete(device.deviceId);
      }
    };
    try {
      await ub.UniversalBle.startScan(
        scanFilter: ub.ScanFilter(withNamePrefix: [name]),
      );
      final id = await found.future.timeout(timeout, onTimeout: () => null);
      return id == null ? null : _Device(id);
    } finally {
      ub.UniversalBle.onScanResult = null;
      await ub.UniversalBle.stopScan();
    }
  }
}

bool _sameUuid(String a, String b) =>
    ub.BleUuidParser.string(a) == ub.BleUuidParser.string(b);

class _Device implements BleDevice {
  _Device(this._id);
  final String _id;
  StreamController<Uint8List>? _notify;
  final _gone = Completer<void>();
  StreamSubscription<bool>? _link;

  @override
  Future<void> get disconnected => _gone.future;

  @override
  Future<void> connect() async {
    // Connecting straight out of a scan tends to fail (133 on Android); a
    // pause and one retry clears it (PROTOCOL.md: the reference waits 600 ms).
    await Future<void>.delayed(const Duration(milliseconds: 600));
    try {
      await ub.UniversalBle.connect(_id, timeout: const Duration(seconds: 15));
    } on Object catch (e) {
      Log.d('reolink-ble', 'first connect failed, retrying: $e');
      await Future<void>.delayed(const Duration(milliseconds: 800));
      await ub.UniversalBle.connect(_id, timeout: const Duration(seconds: 15));
    }
    _link = ub.UniversalBle.connectionStream(_id).listen((connected) {
      if (!connected && !_gone.isCompleted) _gone.complete();
    });
  }

  @override
  Future<Stream<Uint8List>> open() async {
    // Discover services before touching the characteristic: on some stacks
    // the MTU callback lands before services are ready (PROTOCOL.md).
    final services = await ub.UniversalBle.discoverServices(_id);
    final service = services.firstWhere(
      (s) => _sameUuid(s.uuid, reolinkBleService),
      orElse: () =>
          throw const BleUnavailable('the camera has no setup service'),
    );
    final char = service.characteristics.firstWhere(
      (c) => _sameUuid(c.uuid, reolinkBleCharacteristic),
      orElse: () =>
          throw const BleUnavailable('the setup characteristic is missing'),
    );
    final controller = StreamController<Uint8List>();
    _notify = controller;
    ub.UniversalBle.onValueChange = (deviceId, characteristicId, value, _) {
      if (deviceId == _id &&
          _sameUuid(characteristicId, reolinkBleCharacteristic) &&
          !controller.isClosed) {
        controller.add(value);
      }
    };
    await ub.UniversalBle.subscribeNotifications(_id, service.uuid, char.uuid);
    return controller.stream;
  }

  @override
  Future<int> requestMtu(int mtu) async {
    try {
      return await ub.UniversalBle.requestMtu(_id, mtu);
    } on Object catch (e) {
      Log.d('reolink-ble', 'MTU request ignored: $e');
      return bleMinMtu;
    }
  }

  @override
  Future<void> write(Uint8List bytes) async {
    await ub.UniversalBle.write(
      _id,
      reolinkBleService,
      reolinkBleCharacteristic,
      bytes,
    );
  }

  @override
  Future<void> disconnect() async {
    ub.UniversalBle.onValueChange = null;
    await _link?.cancel();
    _link = null;
    await _notify?.close();
    _notify = null;
    try {
      await ub.UniversalBle.disconnect(_id);
    } on Object catch (_) {}
  }
}

/// The camera connected but didn't offer the setup service/characteristic.
class BleUnavailable implements Exception {
  const BleUnavailable(this.message);
  final String message;
  @override
  String toString() => 'BleUnavailable: $message';
}

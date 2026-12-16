import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/phone_hub.dart';

/// A 32-byte base64url value (fingerprints, codes, keys) for test links.
const fakeB64 = 'AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE';

/// The pairing link [FakePhoneHub] hands out.
const phoneLink =
    'camstead://pair?v=1&h=phone-hub&n=Home&a=127.0.0.1:47443'
    '&fp=$fakeB64&c=$fakeB64&k=$fakeB64';

/// The hub inside the app, without the native library.
class FakePhoneHub implements PhoneHub {
  FakePhoneHub({
    this.devices = 0,
    this.canBeHome = true,
    this.home = false,
    this.unsupported = false,
  });

  int devices;
  Error? startError;
  final calls = <String>[];

  /// A phone whose hub library doesn't load.
  @override
  bool unsupported;

  @override
  bool get available => !unsupported;

  @override
  String? hubId;

  @override
  bool canBeHome;

  @override
  bool home;

  /// Where other phones reach it in home mode.
  static const lan = ['192.168.1.20:47443'];

  PhoneHubInfo get _info => PhoneHubInfo(
    hubId: 'phone-hub',
    address: '127.0.0.1:47443',
    fingerprint: fakeB64,
    devices: devices,
    home: home,
    lan: home ? lan : const [],
  );

  final _started = StreamController<PhoneHubInfo>.broadcast();

  @override
  Stream<PhoneHubInfo> get started => _started.stream;

  /// What [revive] answers (it restarted the hub).
  bool revives = false;

  @override
  Future<bool> revive() async {
    calls.add('revive');
    return revives;
  }

  @override
  Future<void> networkChanged() async => calls.add('networkChanged');

  @override
  Future<PhoneHubInfo> start() async {
    calls.add('start');
    if (startError case final Error e) throw e;
    hubId = 'phone-hub';
    _started.add(_info);
    return _info;
  }

  @override
  Future<PhoneHubInfo> setHome({required bool home}) async {
    calls.add('home:$home');
    if (startError case final Error e) throw e;
    this.home = home;
    _started.add(_info);
    return _info;
  }

  @override
  Future<String> pairLink() async {
    calls.add('pairLink');
    return phoneLink;
  }

  @override
  Future<void> unpairAll() async {
    calls.add('unpairAll');
    devices = 0;
  }

  /// What [exportCameras] answers.
  List<AddCameraRequest> cameras = const [];

  @override
  Future<List<AddCameraRequest>> exportCameras() async {
    calls.add('export');
    return cameras;
  }

  @override
  Future<void> stop() async => calls.add('stop');

  /// Linux without a keyring (ADR 0109).
  @override
  bool needsKeyring = false;

  @override
  Future<void> erase() async {
    calls.add('erase');
    hubId = null;
  }
}

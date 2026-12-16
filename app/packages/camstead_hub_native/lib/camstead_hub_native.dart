/// The Camstead hub built into the app ("Just this phone", ADR 0012 and
/// 0018): bindings to hub/crates/camstead-embed. Every call takes and
/// answers JSON; [PhoneHubNative] turns them into Dart values.
library;

import 'dart:convert';
import 'dart:ffi';
import 'dart:typed_data';

import 'package:ffi/ffi.dart';

@Native<Pointer<Utf8> Function(Pointer<Utf8>)>(symbol: 'camstead_hub_start')
external Pointer<Utf8> _start(Pointer<Utf8> config);

@Native<Pointer<Utf8> Function()>(symbol: 'camstead_hub_pair_link')
external Pointer<Utf8> _pairLink();

@Native<Pointer<Utf8> Function()>(symbol: 'camstead_hub_unpair_all')
external Pointer<Utf8> _unpairAll();

@Native<Pointer<Utf8> Function()>(symbol: 'camstead_hub_export_cameras')
external Pointer<Utf8> _exportCameras();

@Native<Pointer<Utf8> Function()>(symbol: 'camstead_hub_stop_cloud_alerts')
external Pointer<Utf8> _stopCloudAlerts();

@Native<Pointer<Utf8> Function()>(symbol: 'camstead_hub_network_changed')
external Pointer<Utf8> _networkChanged();

@Native<Void Function()>(symbol: 'camstead_hub_stop')
external void _stop();

@Native<Void Function(Pointer<Utf8>)>(symbol: 'camstead_hub_free')
external void _free(Pointer<Utf8> s);

@Native<Pointer<Utf8> Function(Pointer<Utf8>)>(
  symbol: 'camstead_reolink_wifi_qr',
)
external Pointer<Utf8> _reolinkWifiQr(Pointer<Utf8> request);

@Native<Pointer<Utf8> Function(Pointer<Utf8>)>(
  symbol: 'camstead_reolink_ble_name',
)
external Pointer<Utf8> _reolinkBleName(Pointer<Utf8> request);

@Native<Pointer<Utf8> Function(Pointer<Utf8>)>(
  symbol: 'camstead_reolink_ble_hello',
)
external Pointer<Utf8> _reolinkBleHello(Pointer<Utf8> request);

@Native<Pointer<Utf8> Function(Pointer<Utf8>)>(
  symbol: 'camstead_reolink_ble_provision',
)
external Pointer<Utf8> _reolinkBleProvision(Pointer<Utf8> request);

@Native<Pointer<Utf8> Function(Pointer<Utf8>)>(
  symbol: 'camstead_reolink_ble_reply',
)
external Pointer<Utf8> _reolinkBleReply(Pointer<Utf8> request);

/// A failed call: the hub's own words.
class PhoneHubException implements Exception {
  const PhoneHubException(this.message);
  final String message;

  @override
  String toString() => 'PhoneHubException: $message';
}

/// Calls into the library. The calls block while the hub starts (well under
/// a second), so the app makes them from a background isolate.
abstract final class PhoneHubNative {
  /// The JSON the library starts from (`camstead-embed`'s `Config`). The
  /// Android service starts the hub from the same string at boot, without
  /// [secretKey]: it reads the key itself (ADR 0043).
  /// [secretKey]: the phone's key (base64url) that seals the hub's
  /// secrets; never logged or kept with the config.
  static String config({
    required String dataDir,
    required int apiPort,
    int udpPort = 0,
    bool home = false,
    String? cloudUrl,
    String? secretKey,
  }) => jsonEncode({
    'dataDir': dataDir,
    'apiPort': apiPort,
    'udpPort': udpPort,
    'home': home,
    'cloudUrl': ?cloudUrl,
    'secretKey': ?secretKey,
  });

  /// Starts the hub from a [config] (or answers for the one running in that
  /// mode and with that key): `hubId`, `address` (`127.0.0.1:<port>`),
  /// `fingerprint`, `devices`, `home`, `lan`, `sealed`.
  static Map<String, dynamic> start(String config) {
    final native = config.toNativeUtf8();
    try {
      return (_answer(_start(native))! as Map).cast<String, dynamic>();
    } finally {
      // It may hold the key: zeroed before it's freed.
      final bytes = native.length;
      native.cast<Uint8>().asTypedList(bytes).fillRange(0, bytes, 0);
      malloc.free(native);
    }
  }

  /// A `camstead://pair` link for the running hub (10 minutes).
  static String pairLink() => _answer(_pairLink())! as String;

  /// Removes every paired device (the next to pair becomes owner).
  static int unpairAll() => (_answer(_unpairAll())! as num).toInt();

  /// Every camera as the request that adds it to another hub, passwords
  /// included ("Move to a hub"; never logged, never kept).
  static List<Map<String, dynamic>> exportCameras() => [
    for (final c in _answer(_exportCameras())! as List)
      (c as Map).cast<String, dynamic>(),
  ];

  /// Stops alerts through Camstead cloud (the cameras stop posting, the
  /// channels close), before the hub is erased.
  static void stopCloudAlerts() => _answer(_stopCloudAlerts());

  /// The phone's network changed (ADR 0048): every camera that isn't
  /// online is tried again now. How many were down; throws when the hub
  /// isn't running.
  static int networkChanged() => (_answer(_networkChanged())! as num).toInt();

  static void stop() => _stop();

  /// Loads the library and returns, doing nothing else (`camstead_hub_free`
  /// of null). Throws when this phone can't load it: no library for its
  /// ABI in the build, or a broken one. The app asks once, before it
  /// offers the hub (`HubLibrary`).
  static void load() => _free(nullptr);

  /// A new Reolink camera's Wi-Fi QR, shown to its lens (no hub needs to
  /// run): `bytes` for the QR's byte mode and the 4-character `code` used.
  /// [code] is the sticker's last 4 characters or its whole scanned UID. A
  /// refusal throws with `wifiQr:<reason>` (`emptySsid`, `ssidTooLong`,
  /// `passwordTooLong`, `notLatin1`, `unsupported`, `badCode`).
  static ({Uint8List bytes, String code}) reolinkWifiQr({
    required String ssid,
    required String password,
    required String code,
  }) {
    final native = jsonEncode({
      'ssid': ssid,
      'password': password,
      'code': code,
    }).toNativeUtf8();
    try {
      final v = (_answer(_reolinkWifiQr(native))! as Map)
          .cast<String, dynamic>();
      return (
        bytes: Uint8List.fromList([
          for (final b in v['bytes'] as List) b as int,
        ]),
        code: v['code'] as String,
      );
    } finally {
      malloc.free(native);
    }
  }

  static Uint8List _bytesOf(Object? v) =>
      Uint8List.fromList([for (final b in v! as List) b as int]);

  /// The name a factory-reset Reolink camera with this UID advertises over
  /// Bluetooth in setup mode (ADR 0031).
  static String reolinkBleName(String uid) {
    final native = jsonEncode({'uid': uid}).toNativeUtf8();
    try {
      return (_answer(_reolinkBleName(native))! as Map)['name'] as String;
    } finally {
      malloc.free(native);
    }
  }

  /// The first client write of the BLE handshake (version + MTU).
  static Uint8List reolinkBleHello({int mtu = 512}) {
    final native = jsonEncode({'mtu': mtu}).toNativeUtf8();
    try {
      return _bytesOf((_answer(_reolinkBleHello(native))! as Map)['bytes']);
    } finally {
      malloc.free(native);
    }
  }

  /// After the camera's reassembled hello reply: the two writes to send —
  /// `clientAuth` (our random and public key), then `wifiCommand` (the
  /// encrypted Wi-Fi config). A refusal throws `ble:<reason>`.
  static ({Uint8List clientAuth, Uint8List wifiCommand, Uint8List session})
  reolinkBleProvision({
    required Uint8List serverHello,
    required String ssid,
    required String password,
    required String country,
    int id = 1,
  }) {
    final native = jsonEncode({
      'serverHello': serverHello,
      'ssid': ssid,
      'password': password,
      'country': country,
      'id': id,
    }).toNativeUtf8();
    try {
      final v = (_answer(_reolinkBleProvision(native))! as Map)
          .cast<String, dynamic>();
      return (
        clientAuth: _bytesOf(v['clientAuth']),
        wifiCommand: _bytesOf(v['wifiCommand']),
        session: _bytesOf(v['session']),
      );
    } finally {
      malloc.free(native);
    }
  }

  /// The camera's answer to the Wi-Fi command, read with the [session] that
  /// [reolinkBleProvision] gave: `ok` when it joined the network.
  static ({bool ok, int code, int result}) reolinkBleReply({
    required Uint8List session,
    required Uint8List reply,
  }) {
    final native = jsonEncode({'session': session, 'reply': reply})
        .toNativeUtf8();
    try {
      final v = (_answer(_reolinkBleReply(native))! as Map)
          .cast<String, dynamic>();
      return (
        ok: v['ok'] as bool,
        code: (v['code'] as num).toInt(),
        result: (v['result'] as num).toInt(),
      );
    } finally {
      malloc.free(native);
    }
  }

  static Object? _answer(Pointer<Utf8> p) {
    if (p == nullptr) throw const PhoneHubException('no answer');
    final Map<String, dynamic> json;
    try {
      json = (jsonDecode(p.toDartString()) as Map).cast<String, dynamic>();
    } finally {
      _free(p);
    }
    if (json['ok'] != true) {
      throw PhoneHubException(json['error'] as String? ?? 'failed');
    }
    return json['value'];
  }
}

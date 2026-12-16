import 'dart:async';

import 'package:camstead/core/logging/log.dart';
import 'package:connectivity_plus/connectivity_plus.dart';

/// What the phone is connected through, as the system says (ADR 0048).
enum PhoneNetwork {
  wifi,

  /// Ethernet (a tablet on a dock): like Wi-Fi, it can be the home's.
  wired,

  /// Mobile data only: never the home network.
  mobile,

  /// Something else (a VPN alone, Bluetooth): can't tell.
  other,

  /// Nothing.
  none;

  /// The cameras on the home network can't be reached through it.
  bool get offHomeNetwork => this == mobile || this == none;

  /// What connectivity_plus reports, in order of what matters here.
  static PhoneNetwork from(List<ConnectivityResult> results) {
    if (results.contains(ConnectivityResult.wifi)) return wifi;
    if (results.contains(ConnectivityResult.ethernet)) return wired;
    if (results.contains(ConnectivityResult.mobile)) return mobile;
    if (results.isEmpty || results.every((r) => r == ConnectivityResult.none)) {
      return none;
    }
    return other;
  }
}

/// Where the phone's network comes from: the platform, or a fake in tests.
abstract interface class NetworkSource {
  /// Each change the system reports (repeats included; the watch settles
  /// them).
  Stream<PhoneNetwork> get changes;

  /// What it is now.
  Future<PhoneNetwork> current();
}

/// The platform's (connectivity_plus: Android's default network callback,
/// iOS's NWPathMonitor).
class ConnectivityNetworkSource implements NetworkSource {
  ConnectivityNetworkSource([Connectivity? connectivity])
    : _connectivity = connectivity ?? Connectivity();

  final Connectivity _connectivity;

  @override
  Stream<PhoneNetwork> get changes => _connectivity.onConnectivityChanged
      .map(PhoneNetwork.from)
      .handleError((Object e) => Log.w('network', 'no network updates', e));

  @override
  Future<PhoneNetwork> current() async {
    try {
      return PhoneNetwork.from(await _connectivity.checkConnectivity());
    } on Object catch (e) {
      Log.w('network', 'network unknown', e);
      return PhoneNetwork.other;
    }
  }
}

/// A network that never changes: desktop builds and tests.
class StaticNetworkSource implements NetworkSource {
  const StaticNetworkSource([this.network = PhoneNetwork.wifi]);

  final PhoneNetwork network;

  @override
  Stream<PhoneNetwork> get changes => const Stream.empty();

  @override
  Future<PhoneNetwork> current() async => network;
}

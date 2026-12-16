import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/cameras/domain/phone_wifi.dart';
import 'package:network_info_plus/network_info_plus.dart';
import 'package:permission_handler/permission_handler.dart';

/// [PhoneWifi] through network_info_plus (BSD-3-Clause), the only place it's
/// used. Asks for location while in use: both OSes hide the Wi-Fi name
/// without it.
class PhoneWifiReader implements PhoneWifi {
  PhoneWifiReader([NetworkInfo? info]) : _info = info ?? NetworkInfo();
  final NetworkInfo _info;

  @override
  Future<PhoneWifiReading> current() async {
    if (!PlatformCaps.current.wifiName) {
      return const PhoneWifiReading.failed(PhoneWifiProblem.unavailable);
    }
    final status = await Permission.locationWhenInUse.request();
    if (status.isPermanentlyDenied || status.isRestricted) {
      return const PhoneWifiReading.failed(PhoneWifiProblem.blocked);
    }
    if (!status.isGranted && !status.isLimited) {
      return const PhoneWifiReading.failed(PhoneWifiProblem.denied);
    }
    try {
      final name = cleanSsid(await _info.getWifiName());
      return name == null
          ? const PhoneWifiReading.failed(PhoneWifiProblem.unknown)
          : PhoneWifiReading.found(name);
    } on Object catch (e) {
      Log.w('phone-wifi', 'could not read the Wi-Fi name', e);
      return const PhoneWifiReading.failed(PhoneWifiProblem.unknown);
    }
  }

  @override
  Future<void> openSettings() async {
    await openAppSettings();
  }
}

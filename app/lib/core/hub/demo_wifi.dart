import 'package:camstead/core/api/dto/wifi_dto.dart';

/// The demo cameras' Wi-Fi, as the hub would read it (contracts/hub-api.md
/// → "The camera's Wi-Fi"; ADR 0045). Made-up names: the living room's E1
/// Pro is on "Home" with three bars, and sees a few networks around.

CameraWifi demoWifi({String ssid = 'Home'}) => CameraWifi(
  revision: 'demo-wifi-$ssid',
  link: WifiLink.wifi,
  ssid: ssid,
  signal: ssid == 'Home'
      ? const WifiSignal(bars: 3, raw: 3, dbm: -61)
      : const WifiSignal(bars: 4, raw: 4, dbm: -48),
  band: ssid.endsWith('5G') ? WifiBand.ghz5 : WifiBand.ghz2_4,
  canTest: true,
  canScan: true,
);

/// What the living room camera sees.
const demoWifiNetworks = WifiNetworks(
  networks: [
    WifiNetwork(ssid: 'Home-5G', bars: 4, secured: true),
    WifiNetwork(ssid: 'Home', bars: 3, secured: true),
    WifiNetwork(ssid: 'Garden', bars: 2, secured: true),
    WifiNetwork(ssid: 'Cafe Guest', bars: 1, secured: false),
  ],
);

import 'dart:convert';

import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// The camera's Wi-Fi (contracts/hub-api.md → "The camera's Wi-Fi"; ADR
/// 0045): the network it's on, its signal and band, the networks it sees,
/// and a switch. The password is write-only: nothing here reads one back,
/// and [WifiChange.toString] hides it.

/// How the camera is connected now.
enum WifiLink {
  wifi,

  /// A network cable.
  lan;

  static WifiLink? parse(Object? v) =>
      WifiLink.values.where((l) => l.name == v).firstOrNull;
}

/// The band it's on, where the camera says.
enum WifiBand {
  ghz2_4('2.4GHz'),
  ghz5('5GHz');

  WifiBand(this.wire);
  final String wire;

  static WifiBand? parse(Object? v) =>
      WifiBand.values.where((b) => b.wire == v).firstOrNull;
}

/// The most bars a signal has.
const wifiBarsMax = 4;

class WifiSignal extends Equatable {
  const WifiSignal({required this.bars, required this.raw, this.dbm});

  factory WifiSignal.fromJson(Json j) => WifiSignal(
    bars: asInt(j['bars']).clamp(0, wifiBarsMax),
    raw: asInt(j['raw']),
    dbm: (j['dbm'] as num?)?.toInt(),
  );

  /// 0 (none) to [wifiBarsMax].
  final int bars;

  /// What the camera reports, as it reports it.
  final int raw;

  /// The strength in dBm, when the camera says.
  final int? dbm;

  Json toJson() => {'bars': bars, 'raw': raw, 'dbm': ?dbm};

  @override
  List<Object?> get props => [bars, raw, dbm];
}

/// A network the camera sees.
class WifiNetwork extends Equatable {
  const WifiNetwork({
    required this.ssid,
    required this.bars,
    required this.secured,
  });

  factory WifiNetwork.fromJson(Json j) => WifiNetwork(
    ssid: j['ssid'] as String? ?? '',
    bars: asInt(j['bars']).clamp(0, wifiBarsMax),
    secured: j['secured'] as bool? ?? true,
  );

  final String ssid;
  final int bars;

  /// It asks for a password.
  final bool secured;

  Json toJson() => {'ssid': ssid, 'bars': bars, 'secured': secured};

  @override
  List<Object?> get props => [ssid, bars, secured];
}

/// `GET /v1/cameras/{id}/wifi/networks`.
class WifiNetworks extends Equatable {
  const WifiNetworks({this.networks = const []});

  factory WifiNetworks.fromJson(Json j) => WifiNetworks(
    networks: asJsonList(j['networks']).map(WifiNetwork.fromJson).toList(),
  );

  final List<WifiNetwork> networks;

  Json toJson() => {'networks': networks.map((n) => n.toJson()).toList()};

  @override
  List<Object?> get props => [networks];
}

/// Where a switch to another network is.
enum WifiChangeState {
  /// The hub is looking for the camera on the new network.
  switching,

  /// On the new network.
  joined,

  /// Found, still on its old network.
  stayed,

  /// Kept for later: the camera stays on its cable.
  saved,

  /// Not found: the hub keeps it where it knew it.
  lost;

  static WifiChangeState parse(Object? v) =>
      WifiChangeState.values.where((s) => s.name == v).firstOrNull ?? lost;

  bool get going => this == switching;
}

/// The hub's last switch of a camera's network.
class WifiChangeStatus extends Equatable {
  const WifiChangeStatus({
    required this.state,
    required this.ssid,
    required this.since,
    this.address,
  });

  factory WifiChangeStatus.fromJson(Json j) => WifiChangeStatus(
    state: WifiChangeState.parse(j['state']),
    ssid: j['ssid'] as String? ?? '',
    since: parseTime(j['since']),
    address: j['address'] as String?,
  );

  final WifiChangeState state;

  /// The network asked for.
  final String ssid;

  /// When it got to this state.
  final DateTime since;

  /// Where the hub found the camera.
  final String? address;

  Json toJson() => {
    'state': state.name,
    'ssid': ssid,
    'since': formatTime(since),
    'address': ?address,
  };

  @override
  List<Object?> get props => [state, ssid, since, address];
}

/// `GET /v1/cameras/{id}/wifi`.
class CameraWifi extends Equatable {
  const CameraWifi({
    required this.revision,
    required this.ssid,
    this.link,
    this.signal,
    this.band,
    this.canTest = false,
    this.canScan = false,
    this.change,
  });

  factory CameraWifi.fromJson(Json j) => CameraWifi(
    revision: j['revision'] as String? ?? '',
    link: WifiLink.parse(j['link']),
    ssid: j['ssid'] as String? ?? '',
    signal: j['signal'] == null
        ? null
        : WifiSignal.fromJson(asJson(j['signal'])),
    band: WifiBand.parse(j['band']),
    canTest: j['canTest'] as bool? ?? false,
    canScan: j['canScan'] as bool? ?? false,
    change: j['change'] == null
        ? null
        : WifiChangeStatus.fromJson(asJson(j['change'])),
  );

  final String revision;
  final WifiLink? link;

  /// The network it joins; empty when none is set.
  final String ssid;
  final WifiSignal? signal;
  final WifiBand? band;

  /// It tests a network before it switches.
  final bool canTest;

  /// It lists the networks it sees.
  final bool canScan;

  /// The hub's last switch.
  final WifiChangeStatus? change;

  bool get wired => link == WifiLink.lan;

  CameraWifi copyWith({
    String? ssid,
    WifiLink? link,
    WifiSignal? signal,
    bool clearSignal = false,
    WifiChangeStatus? change,
    bool clearChange = false,
    String? revision,
  }) => CameraWifi(
    revision: revision ?? this.revision,
    link: link ?? this.link,
    ssid: ssid ?? this.ssid,
    signal: clearSignal ? null : signal ?? this.signal,
    band: band,
    canTest: canTest,
    canScan: canScan,
    change: clearChange ? null : change ?? this.change,
  );

  Json toJson() => {
    'revision': revision,
    'link': ?link?.name,
    'ssid': ssid,
    if (signal case final s?) 'signal': s.toJson(),
    'band': ?band?.wire,
    if (canTest) 'canTest': true,
    if (canScan) 'canScan': true,
    if (change case final c?) 'change': c.toJson(),
  };

  @override
  List<Object?> get props => [
    revision,
    link,
    ssid,
    signal,
    band,
    canTest,
    canScan,
    change,
  ];
}

/// Why a name or password can't be sent (the hub checks the same).
enum WifiProblem { name, password }

/// `PUT /v1/cameras/{id}/wifi`: the network to switch to. [password] is
/// empty for an open network.
class WifiChange extends Equatable {
  const WifiChange({
    required this.revision,
    required this.ssid,
    this.password = '',
  });

  factory WifiChange.fromJson(Json j) => WifiChange(
    revision: j['revision'] as String? ?? '',
    ssid: j['ssid'] as String? ?? '',
    password: j['password'] as String? ?? '',
  );

  final String revision;
  final String ssid;
  final String password;

  /// What Wi-Fi allows: a name of 1 to 32 bytes without control
  /// characters; no password, 8 to 63 printable ASCII characters, or 64
  /// hex digits.
  static WifiProblem? problem(String ssid, String password) {
    final name = utf8.encode(ssid);
    if (name.isEmpty ||
        name.length > 32 ||
        ssid.runes.any((r) => r < 0x20 || (r >= 0x7f && r < 0xa0))) {
      return WifiProblem.name;
    }
    final p = password.codeUnits;
    final passphrase =
        p.length >= 8 &&
        p.length <= 63 &&
        p.every((c) => c >= 0x20 && c <= 0x7e);
    final key =
        p.length == 64 && RegExp(r'^[0-9A-Fa-f]{64}$').hasMatch(password);
    if (p.isNotEmpty && !passphrase && !key) return WifiProblem.password;
    return null;
  }

  Json toJson() => {'revision': revision, 'ssid': ssid, 'password': password};

  // Neither the password nor the network's name in logs.
  @override
  String toString() => 'WifiChange($revision)';

  @override
  List<Object?> get props => [revision, ssid, password];
}

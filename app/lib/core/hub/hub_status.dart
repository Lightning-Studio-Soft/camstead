import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/network/phone_network.dart';
import 'package:equatable/equatable.dart';

/// How this phone reaches its hub now, in the words the app shows
/// (ADR 0121).
enum HubReach {
  /// On the home network.
  home,

  /// Through the owner's VPN.
  vpn,

  /// Away from home, through the helper's rendezvous (the cloud route).
  away,
  connecting,

  /// Nothing answers: the screens show this phone's saved copy.
  unreachable,

  /// The hub removed this phone (a 401).
  signedOut;

  bool get connected => this == home || this == vpn || this == away;
}

/// Why the hub can't be reached, as far as this phone can tell.
enum HubWhy {
  /// The phone has no network at all.
  phoneOffline,

  /// The hub is Home only (its saved `/v1/hub/cloud` is off) and this
  /// phone isn't on the home network.
  homeOnly,

  /// Anything else: the hub is off, or its home has no internet.
  hubOff,
}

/// One connection status the whole app reads (ADR 0121): Settings, Settings
/// → Hub and the Cameras header say the same thing.
final class HubStatus extends Equatable {
  const HubStatus(this.reach, {this.lastSeen});

  final HubReach reach;

  /// When the hub last answered; shown while it doesn't.
  final DateTime? lastSeen;

  /// The status of [hub] now. Null where there is no link to speak of: the
  /// demo, and the hub inside this app.
  static HubStatus? of(HubRepository hub) => from(
    link: hub.link,
    route: hub.route,
    demo: hub.isDemo,
    onDevice: hub.onDevice,
    lastSeen: hub.lastSeen,
  );

  static HubStatus? from({
    required HubLink link,
    required HubRoute route,
    bool demo = false,
    bool onDevice = false,
    DateTime? lastSeen,
  }) {
    if (demo || onDevice) return null;
    return switch (link) {
      HubLink.online => HubStatus(switch (route) {
        HubRoute.lan => HubReach.home,
        HubRoute.vpn => HubReach.vpn,
        HubRoute.relay => HubReach.away,
      }),
      HubLink.connecting => const HubStatus(HubReach.connecting),
      HubLink.offline => HubStatus(HubReach.unreachable, lastSeen: lastSeen),
      HubLink.unauthorized => const HubStatus(HubReach.signedOut),
    };
  }

  @override
  List<Object?> get props => [reach, lastSeen];
}

/// The likely reason the hub isn't reached: the phone's own network first,
/// then the hub's saved away setting. Null while it is, or signed out.
HubWhy? hubWhy(HubReach reach, {PhoneNetwork? network, CloudMode? cloud}) {
  if (reach != HubReach.unreachable && reach != HubReach.connecting) {
    return null;
  }
  if (network == PhoneNetwork.none) return HubWhy.phoneOffline;
  if (reach == HubReach.connecting) return null;
  if (cloud == CloudMode.off) return HubWhy.homeOnly;
  return HubWhy.hubOff;
}

import 'dart:async';

import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/logging/log.dart';

/// Gives a hub its time zone from this phone (camera time from the hub,
/// ADR 0043): cameras follow the hub's zone, and a fresh hub doesn't know
/// it yet.
///
/// - When the owner's phone opens a hub that has no zone, it sends the
///   phone's.
/// - The hub inside the app (Phone only, or Use as hub) runs in the
///   phone's zone: it gets it whenever it starts or becomes the active hub,
///   when it differs.
///
/// Failures are logged and left: the next session or start tries again.
class HubZoneSeeder {
  HubZoneSeeder({
    required HubSessions sessions,
    required PhoneHub phone,
    required LocalTimeZone zone,
  }) : _sessions = sessions,
       _phone = phone,
       _zone = zone;

  final HubSessions _sessions;
  final PhoneHub _phone;
  final LocalTimeZone _zone;
  StreamSubscription<PhoneHubInfo>? _starts;
  int? _generation;

  /// Listens from now on (before the first session is loaded).
  void start() {
    if (_starts != null) return;
    _sessions.addListener(_onSessions);
    _starts = _phone.started.listen((_) => unawaited(seed()));
  }

  void _onSessions() {
    if (_sessions.generation == _generation) return;
    unawaited(seed());
  }

  /// Sends the phone's zone to the active hub when it needs it. True when
  /// the hub took it.
  Future<bool> seed() async {
    final hub = _sessions.active;
    final id = _sessions.activeHub?.id;
    if (hub == null || _sessions.isDemo || id == null) return false;
    _generation = _sessions.generation;
    if (hub.role != HubRole.owner) return false;
    final current = await hub.hubTime();
    final time = current.valueOrNull;
    if (time == null) {
      // An older hub (unsupported) or one that didn't answer.
      Log.i('hub-zone', 'no hub time: ${current.failureOrNull}');
      return false;
    }
    final zone = await _zone.name();
    // `LocalTimeZone` answers UTC when the platform can't tell: never give
    // a hub that as its zone.
    if (zone.isEmpty || zone == 'UTC' || zone == time.timeZone) return false;
    final onPhone = isPhoneHub(_phone, id);
    if (time.timeZone != null && !onPhone) return false;
    if (_sessions.active != hub) return false;
    final r = await hub.setHubTime(HubTimePatch(timeZone: zone));
    if (r.failureOrNull case final f?) {
      Log.w('hub-zone', 'the hub did not take the zone: $f');
      return false;
    }
    Log.i('hub-zone', 'hub time zone set from this phone');
    return true;
  }

  void dispose() {
    _sessions.removeListener(_onSessions);
    unawaited(_starts?.cancel());
    _starts = null;
  }
}

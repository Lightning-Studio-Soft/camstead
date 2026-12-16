import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:get_it/get_it.dart';

/// "Phone only": the active hub runs inside this app and isn't the home's
/// always-on hub (Use as hub). The owner may have no hub at all, so the app
/// says "this phone" (or "this computer", [onThisComputer]) there, and
/// features that need a hub at home say so.
bool phoneOnlyActive() {
  final g = GetIt.I;
  if (!g.isRegistered<PhoneHub>() || !g.isRegistered<HubSessions>()) {
    return false;
  }
  final phone = g<PhoneHub>();
  return isPhoneHub(phone, g<HubSessions>().activeHub?.id) && !phone.home;
}

/// [phoneOnlyActive] on a computer (Use as hub turned off).
bool onThisComputer() => PlatformCaps.current.desktop && phoneOnlyActive();

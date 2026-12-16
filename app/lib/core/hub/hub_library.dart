import 'package:camstead/core/logging/log.dart';
import 'package:camstead_hub_native/camstead_hub_native.dart';

/// The hub library the app bundles (`camstead_hub_native`): Phone only, Use
/// as hub and a new camera's Wi-Fi setup run in it. A phone build can lack
/// it for this phone's ABI (Android 0.1.0 (12) had none for 32-bit ARM), so
/// the app asks once whether it loads rather than failing at the first
/// call.
class HubLibrary {
  /// [load] throws when the library can't load ([PhoneHubNative.load]).
  HubLibrary({void Function()? load}) : _load = load ?? PhoneHubNative.load;

  /// The app's own: the library is loaded once per process.
  static final bundled = HubLibrary();

  final void Function() _load;
  bool? _loads;

  /// It loads on this phone. Asked once (the answer can't change while the
  /// app runs); a failure is logged, never thrown.
  bool get loads => _loads ??= _check();

  bool _check() {
    try {
      _load();
      return true;
    } on Object catch (e) {
      Log.w('phone-hub', "this phone can't load the hub library", e);
      return false;
    }
  }
}

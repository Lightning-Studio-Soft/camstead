import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/hub/demo_counts.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:clock/clock.dart';
import 'package:get_it/get_it.dart';

/// When each camera was last tuned from this device, and which busy rows
/// were put away (ADR 0123 §6). Only dates, kept on the device.
class TuneLog {
  TuneLog({
    required this.hubId,
    required this.clock,
    this.prefs,
    this.demo = false,
  });

  /// [hub]'s, over the app's own prefs and clock.
  factory TuneLog.of(HubRepository hub) => TuneLog(
    hubId: hub.hubId,
    clock: GetIt.I.isRegistered<AppClock>()
        ? GetIt.I<AppClock>().clock
        : const Clock(),
    prefs: GetIt.I.isRegistered<LocalPrefs>() ? GetIt.I<LocalPrefs>() : null,
    demo: hub.isDemo,
  );

  final String hubId;
  final Clock clock;
  final LocalPrefs? prefs;
  final bool demo;

  /// How long a busy row put away stays away.
  static const busyHiddenFor = Duration(days: 30);

  DateTime? _read(String key) => switch (prefs?.getString(key)) {
    final String s => DateTime.tryParse(s)?.toUtc(),
    null => null,
  };

  Future<void> _now(String key) async =>
      await prefs?.setString(key, clock.now().toUtc().toIso8601String());

  DateTime? tunedAt(String cameraId) =>
      _read(LocalPrefs.tunedAt(hubId, cameraId)) ??
      (demo ? demoTunedAt(cameraId, clock.now()) : null);

  Future<void> tuned(String cameraId) =>
      _now(LocalPrefs.tunedAt(hubId, cameraId));

  bool busyHidden(String cameraId) {
    final at = _read(LocalPrefs.busyHidden(hubId, cameraId));
    return at != null && clock.now().difference(at) < busyHiddenFor;
  }

  Future<void> hideBusy(String cameraId) =>
      _now(LocalPrefs.busyHidden(hubId, cameraId));
}

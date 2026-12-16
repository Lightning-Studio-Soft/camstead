import 'dart:convert';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/storage/local_prefs.dart';

/// A camera's own picks (which kinds, Home and Away), kept on this device
/// while its alerts are switched off from the camera page, so that switching
/// them on again brings the person's picks back and not the hub's defaults.
/// Per hub and camera; never leaves the device.
class KeptAlerts {
  KeptAlerts(this._prefs);

  final LocalPrefs _prefs;

  static String _key(String hubId, String cameraId) =>
      'alerts.kept.$hubId.$cameraId';

  /// What was kept for [cameraId] on [hubId], or null. A snooze is never
  /// kept: it has its own end.
  CameraAlerts? read(String hubId, String cameraId) {
    final raw = _prefs.getString(_key(hubId, cameraId));
    if (raw == null) return null;
    try {
      return CameraAlerts.fromJson(asJson(jsonDecode(raw)));
    } on Object {
      return null;
    }
  }

  Future<void> keep(String hubId, String cameraId, CameraAlerts picks) =>
      _prefs.setString(
        _key(hubId, cameraId),
        jsonEncode({'home': picks.home, 'away': picks.away}),
      );

  Future<void> forget(String hubId, String cameraId) =>
      _prefs.remove(_key(hubId, cameraId));
}

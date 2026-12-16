import 'dart:convert';

import 'package:camstead/core/storage/local_prefs.dart';

/// Which cameras are in the live grid, in order, per hub (ADR 0047). Null
/// until the person picks: the grid then shows the hub's first cameras.
abstract interface class LiveGridStore {
  List<String>? read(String hubId);
  Future<void> write(String hubId, List<String> cameraIds);
}

/// On this phone, in its prefs (`liveGrid.<hubId>`).
class PrefsLiveGridStore implements LiveGridStore {
  PrefsLiveGridStore(this._prefs);
  final LocalPrefs _prefs;

  static String key(String hubId) => 'liveGrid.$hubId';

  @override
  List<String>? read(String hubId) {
    final raw = _prefs.getString(key(hubId));
    if (raw == null) return null;
    try {
      return [for (final id in jsonDecode(raw) as List) id as String];
    } on Object {
      return null; // Unreadable: the default grid.
    }
  }

  @override
  Future<void> write(String hubId, List<String> cameraIds) =>
      _prefs.setString(key(hubId), jsonEncode(cameraIds));
}

/// Tests and demo-free widget tests.
class MemoryLiveGridStore implements LiveGridStore {
  final saved = <String, List<String>>{};

  @override
  List<String>? read(String hubId) => saved[hubId];

  @override
  Future<void> write(String hubId, List<String> cameraIds) async =>
      saved[hubId] = [...cameraIds];
}

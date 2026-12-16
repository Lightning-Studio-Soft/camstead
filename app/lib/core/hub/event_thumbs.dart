import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/hub/hub_repository.dart';

/// Event snapshots, fetched once and kept in a small LRU (events list,
/// event detail, the camera view's recent strip).
class EventThumbs {
  EventThumbs({this.capacity = 80});

  final int capacity;
  final _cache = <String, Uint8List>{};
  final _pending = <String, Future<Uint8List?>>{};

  Uint8List? peek(String hubId, String eventId) => _cache['$hubId/$eventId'];

  Future<Uint8List?> load(HubRepository hub, String eventId) async {
    final key = '${hub.hubId}/$eventId';
    final hit = _cache.remove(key);
    if (hit != null) {
      _cache[key] = hit;
      return hit;
    }
    final pending = _pending[key];
    if (pending != null) return await pending;
    final fetch = _fetch(hub, eventId, key);
    _pending[key] = fetch;
    return await fetch;
  }

  Future<Uint8List?> _fetch(
    HubRepository hub,
    String eventId,
    String key,
  ) async {
    final r = await hub.eventSnapshot(eventId);
    unawaited(_pending.remove(key));
    final bytes = r.valueOrNull;
    if (bytes != null) {
      _cache[key] = bytes;
      while (_cache.length > capacity) {
        _cache.remove(_cache.keys.first);
      }
    }
    return bytes;
  }

  void clear() => _cache.clear();
}

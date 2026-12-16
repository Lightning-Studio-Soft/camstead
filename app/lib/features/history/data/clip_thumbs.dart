import 'dart:typed_data';

import 'package:camstead/core/hub/hub_repository.dart';

/// Clip thumbnails (`GET /v1/clips/{id}/thumbnail`), fetched once through
/// the pinned client and kept in a small LRU.
class ClipThumbs {
  ClipThumbs({this.capacity = 60});

  final int capacity;
  final _cache = <String, Uint8List>{};
  final _pending = <String, Future<Uint8List?>>{};

  Uint8List? peek(String hubId, String clipId) => _cache['$hubId/$clipId'];

  Future<Uint8List?> load(HubRepository hub, String clipId) async {
    final key = '${hub.hubId}/$clipId';
    final hit = _cache.remove(key);
    if (hit != null) {
      _cache[key] = hit;
      return hit;
    }
    final pending = _pending[key];
    if (pending != null) return await pending;
    final fetch = _fetch(hub, clipId, key);
    _pending[key] = fetch;
    return await fetch;
  }

  Future<Uint8List?> _fetch(
    HubRepository hub,
    String clipId,
    String key,
  ) async {
    final r = await hub.clipThumbnail(clipId);
    final _ = _pending.remove(key);
    final bytes = r.valueOrNull;
    if (bytes != null) {
      _cache[key] = bytes;
      while (_cache.length > capacity) {
        _cache.remove(_cache.keys.first);
      }
    }
    return bytes;
  }
}
